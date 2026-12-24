//! Tests against a real `adbd`: an Android emulator reached over TCP.
//!
//! Run with: `RSADB_EMULATOR=127.0.0.1:5555 cargo test --features emulator --test emulator -- --ignored --test-threads=1`
//! CI boots an emulator for this (`.github/workflows/emulator.yml`). The host key is the default
//! one (`~/.android/adbkey`), which the emulator trusts when Google's adb created it before boot.

#![cfg(feature = "emulator")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use rsadb::auth;
use rsadb::transport::tcp;
use rsadb::{Device, Session};
use std::time::Duration;

async fn connect() -> Device<Session> {
    let spec = std::env::var("RSADB_EMULATOR")
        .expect("RSADB_EMULATOR=HOST:PORT names the emulator's adbd");
    let (host, port) = tcp::parse_endpoint(&spec).unwrap();
    let key =
        auth::load_or_generate(&auth::default_key_paths().unwrap(), "rsadb-test@emulator").unwrap();
    let transport = tcp::connect((host.as_str(), port)).await.unwrap();
    let session = Session::connect(transport, &key, Duration::from_secs(30))
        .await
        .unwrap();
    Device::new(session)
}

fn pseudo_random(len: usize) -> Vec<u8> {
    let mut x: u32 = 0x9e37_79b9;
    (0..len)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            x.to_le_bytes()[0]
        })
        .collect()
}

#[tokio::test]
#[ignore = "needs an Android emulator (RSADB_EMULATOR)"]
async fn reports_properties_and_features() {
    let device = connect().await;
    let sdk: u32 = device
        .getprop("ro.build.version.sdk")
        .await
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert!(sdk >= 21, "sdk {sdk}");
    assert!(device.has_feature("shell_v2").await.unwrap());
}

#[tokio::test]
#[ignore = "needs an Android emulator (RSADB_EMULATOR)"]
async fn shell_separates_streams_and_returns_exit_codes() {
    let device = connect().await;
    let out = device
        .shell("echo out; echo err >&2; exit 3")
        .await
        .unwrap();
    assert_eq!(out.stdout_text(), "out\n");
    assert_eq!(out.stderr, b"err\n");
    assert_eq!(out.exit_code, Some(3));
    let piped = device
        .shell_with_stdin("cat", b"piped input")
        .await
        .unwrap();
    assert_eq!(piped.stdout, b"piped input");
}

#[tokio::test]
#[ignore = "needs an Android emulator (RSADB_EMULATOR)"]
async fn shell_survives_commands_that_exit_before_reading_stdin() {
    let device = connect().await;
    for i in 0..50 {
        let out = device.shell(&format!("echo {i}")).await.unwrap();
        assert_eq!(out.stdout_text(), format!("{i}\n"));
        assert_eq!(out.exit_code, Some(0));
    }
}

#[tokio::test]
#[ignore = "needs an Android emulator (RSADB_EMULATOR)"]
async fn push_and_pull_round_trip_bytes() {
    let device = connect().await;
    let data = pseudo_random(8 * 1024 * 1024 + 7);
    let remote = "/data/local/tmp/rsadb-emulator-test.bin";
    device.push_bytes(&data, remote, 0o644, 0).await.unwrap();
    assert_eq!(device.stat(remote).await.unwrap().size, data.len() as u64);
    assert_eq!(device.pull_bytes(remote).await.unwrap(), data);
    device.shell(&format!("rm {remote}")).await.unwrap();
}

#[tokio::test]
#[ignore = "needs an Android emulator (RSADB_EMULATOR)"]
async fn lists_a_directory_like_the_shell_does() {
    let device = connect().await;
    let listed = device.list_dir("/system/bin").await.unwrap();
    let shell = device.shell("ls -a /system/bin").await.unwrap();
    let expected = shell
        .stdout_text()
        .lines()
        .filter(|l| !l.is_empty())
        .count();
    assert_eq!(listed.len(), expected);
    assert!(listed.iter().any(|e| e.name == "sh"));
}

#[tokio::test]
#[ignore = "needs an Android emulator (RSADB_EMULATOR)"]
async fn screencap_is_a_png() {
    let device = connect().await;
    let png = device.screencap().await.unwrap();
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
}
