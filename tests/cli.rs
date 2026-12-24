//! The `rsadb` binary against the fake device over loopback TCP.

#![cfg(all(
    feature = "usb",
    feature = "tcp",
    feature = "host-client",
    feature = "cli"
))]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::fake::{self, FakeConfig, Shared};
use common::host_key;
use rsadb::auth::{KeyPaths, write_key};
use rsadb::transport::StreamTransport;
use std::io::{BufRead as _, BufReader, Read as _};
use std::process::{Command, Stdio};
use tokio::net::TcpListener;

/// Exit status of a command whose output pipe closed: 128 + SIGPIPE, as a shell reports it.
const BROKEN_PIPE_STATUS: i32 = 141;

#[tokio::test(flavor = "multi_thread")]
async fn output_into_a_closed_pipe_exits_quietly() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let shared = Shared::new(FakeConfig::trusting(host_key()));
    {
        // Far more listing than any pipe buffers, so the binary is still writing when the
        // reader goes away.
        let mut fs = shared.fs.lock().unwrap();
        fs.mkdir("/many", 0o755, 1);
        for i in 0..20_000 {
            fs.add_file(&format!("/many/file-{i:05}"), 0o644, 1, b"x");
        }
    }
    tokio::spawn(async move {
        let (socket, _) = listener.accept().await.unwrap();
        // Without this, Nagle holds each small frame for the peer's delayed ACK: 40 ms a message
        // on Linux, minutes for this listing.
        socket.set_nodelay(true).unwrap();
        fake::spawn_on(shared, StreamTransport::new(socket))
            .task
            .await
    });
    let dir = tempfile::tempdir().unwrap();
    let paths = KeyPaths::in_dir(dir.path());
    write_key(&paths, host_key()).unwrap();

    let status = tokio::task::spawn_blocking(move || {
        let mut child = Command::new(env!("CARGO_BIN_EXE_rsadb"))
            .arg("-t")
            .arg(addr.to_string())
            .arg("--key")
            .arg(&paths.private)
            .args(["ls", "/many"])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        // Read one line, as `head -1` would, then close the pipe.
        let mut first = String::new();
        BufReader::new(child.stdout.take().unwrap())
            .read_line(&mut first)
            .unwrap();
        assert!(first.contains("file-"), "first line {first:?}");
        let mut stderr = String::new();
        child
            .stderr
            .take()
            .unwrap()
            .read_to_string(&mut stderr)
            .unwrap();
        (child.wait().unwrap(), stderr)
    })
    .await
    .unwrap();
    let (status, stderr) = status;
    assert_eq!(stderr, "", "the binary complained: {stderr}");
    assert_eq!(status.code(), Some(BROKEN_PIPE_STATUS), "{status}");
}
