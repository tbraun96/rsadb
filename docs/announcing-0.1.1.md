# Announcing rsadb 0.1.1: the Android Debug Bridge in pure Rust, 1.76× faster than adb for a shell command

rsadb 0.1.1 is a pure-Rust Android Debug Bridge (ADB) client, as a library and a CLI, that talks to `adbd` on the phone directly over USB or TCP; a complete `rsadb shell echo` takes 13.0 ms against 22.9 ms for Google's `adb` with its server already running (1.76× faster; median of 21 runs, Android 15 emulator on an Apple M3 Max).

By [Thomas Braun](https://thomaspbraun.com), founder of Avarok Cybersecurity and creator of the Citadel Protocol. Published 2026-12-24.

rsadb needs no `adb` binary, no adb server on port 5037, no libusb and no C toolchain: your program
is the ADB host. When another program already holds the USB interface, the same `Device` API can
drive a running Google adb server instead. Add it with `rsadb = "0.1"` or install the CLI with
`cargo install rsadb` ([crates.io](https://crates.io/crates/rsadb), [docs.rs](https://docs.rs/rsadb)).
It needs Rust 1.85 or newer, is async on Tokio, forbids `unsafe` code, reaches USB through the
[`nusb`](https://crates.io/crates/nusb) crate, and is licensed MIT OR Apache-2.0.

## What is rsadb?

ADB is how a computer runs shell commands on an Android device, copies files to and from it and
reads its properties. Google's `adb`, part of the Android Open Source Project, does this through a
background server that relays every command to the device. rsadb is an independent implementation
of the ADB client protocol: it does the `CNXN`/`AUTH` handshake with the device itself, multiplexes
streams with `OKAY` flow control, and speaks the `shell`, `shell,v2`, `exec`, `sync` and `reboot`
services. It reads or creates `~/.android/adbkey` and encodes the public key byte for byte as
Google's adb does, so a phone that already trusts your computer trusts rsadb without asking again.

```rust
use rsadb::{auth, transport::usb, Device, Session};
use std::time::Duration;

#[tokio::main]
async fn main() -> rsadb::Result<()> {
    // Reuse ~/.android/adbkey if Google's adb already made one, else create it.
    let key = auth::load_or_generate(&auth::default_key_paths()?, "my-laptop")?;

    // First ADB device on the bus; pass Some(serial) to choose.
    let transport = usb::open(&usb::find(None).await?).await?;

    // CNXN + AUTH; waits up to 60 s for the "Allow USB debugging?" tap.
    let session = Session::connect(transport, &key, Duration::from_secs(60)).await?;
    let device = Device::new(session);

    println!("{}", device.getprop("ro.product.model").await?);
    print!("{}", device.shell("ls -l /sdcard").await?.stdout_text());
    std::fs::write("screen.png", device.screencap().await?)?;
    Ok(())
}
```

Over TCP (`adb tcpip 5555` on the phone, or an emulator), the transport is
`rsadb::transport::tcp::connect(("192.168.1.20", 5555))`. Through a running Google adb server, it
is `rsadb::host::HostClient::local()`.

The CLI covers `devices`, `shell`, `exec`, `pull`, `push`, `ls`, `screencap`, `getprop`, `connect`
and `keygen`:

```sh
cargo install rsadb
rsadb devices
rsadb shell getprop ro.build.version.release
rsadb pull /sdcard/DCIM/Camera/IMG_0001.jpg .
rsadb -t 192.168.1.20 shell id       # TCP
rsadb --server devices               # through Google's adb server
```

Its exit codes tell a script what went wrong: 3 no device, 4 the device has not authorised this
key, 5 the USB interface is held by another process, 6 unsupported by the device.

## How do I replace shelling out to adb?

A program that spawns `adb` and parses its output gets a typed call instead:

```diff
- let out = Command::new("adb").args(["shell", "getprop", "ro.product.model"]).output()?;
+ let model = device.getprop("ro.product.model").await?;
```

`Device` also has `getprops`, `shell` (stdout, stderr and exit code through shell protocol v2),
`exec`, `screencap`, `list_dir`, `stat`, `pull`, `pull_to_file`, `push_file`, `push_bytes`,
`content_query` and `reboot`. Direct USB needs the ADB interface to itself, so if Android Studio or
Google's adb server holds it, rsadb reports `Error::ClaimFailed`; keep that server running and use
`HostClient` (`--server` on the CLI) instead. On Linux it needs the same udev rules as adb. The
[compatibility notes](https://rsadb.avarok.net/docs/compat/) list every implemented service and
platform.

## How much faster is rsadb than adb?

For short commands, rsadb takes a little over half of `adb`'s time: 1.76× faster for `shell echo`
and 1.93× faster for `ls /system/bin`, against `adb` with its server already running, the fair
baseline for a script that runs many commands. A 32 MiB pull is 1.28× faster. A 32 MiB push is the
exception in 0.1.1: over a direct connection it is 2.90× slower than `adb` (see below).

| Client | `shell echo` | `ls /system/bin` | push 32 MiB | pull 32 MiB |
|---|---:|---:|---:|---:|
| rsadb 0.1.1, direct TCP | 13.0 | 13.2 | 305.4 | 180.4 |
| rsadb 0.1.1 `--server` | 12.6 | 12.6 | 89.8 | 291.7 |
| adb, server running | 22.9 | 25.5 | 105.3 | 231.6 |
| adb, no server yet | 244.4 | 247.8 | 321.5 | 457.2 |
| adb_client CLI 4.0.1, direct TCP | 13.7 | failed 21 of 21 | failed 21 of 21 | 327.4 |

Median wall time per command in milliseconds, 21 runs each, lower is better. Google adb
37.0.1-15733141; Android 15 emulator (sdk_gphone64_arm64, arm64-v8a) on an Apple M3 Max, macOS 27.2.

The direct-TCP rows include a new connection, with the `CNXN` handshake and RSA authentication, in
every command. The first `adb` command on a machine with no server running yet also starts the
server and waits for the device, which is the 244.4 ms row. `adb_client` is the other Rust ADB
client; on this emulator its `push` and `list` failed every run, and failed runs are counted as
failures, never as times.

## Why is it faster?

rsadb opens one connection straight to `adbd`. `adb` asks its server, which relays the command to
the device, so every `adb` command pays for a second hop. On a short command, that fixed cost
is the difference. A 32 MiB transfer is bound by the emulator, which
moves bytes at the same rate for every client, so on pulls the ratio stays far from the 2× of the
short commands. The [design notes](https://rsadb.avarok.net/docs/design/), the
[session internals](https://rsadb.avarok.net/docs/architecture/) and
[the wire protocol as rsadb speaks it](https://rsadb.avarok.net/docs/protocol/) explain the layers.

## How was it measured?

`bench/run.py`, which uses only the Python standard library, runs each client as a separate process
per command and records one JSON object per run. For every run it checks the result: the echoed
text, the SHA-256 of the pushed file on the device and of the pulled file on the host, and the
number of directory entries against the shell's `ls -a`. The order of the clients is shuffled in
every round and two warm-up rounds are dropped. `bench/summary.py` turns the file into a table,
and CI checks that the published table and the file agree.

The numbers above are the run of rsadb 0.1.1's code at commit `620296e`, which differs from the
0.1.1 release only by a fix to how `shell` handles a stream that closes early, a `base64`
update, packaging and test changes. The raw data is
[`bench/published/0.1.1-620296ef8fe7.jsonl`](https://github.com/tbraun96/rsadb/blob/HEAD/bench/published/0.1.1-620296ef8fe7.jsonl),
and the method and the command to reproduce it are in
[the benchmark notes](https://rsadb.avarok.net/docs/benchmarks/).

## How is it tested?

Tests need no hardware: an in-process fake device speaks the phone side of the protocol over an
in-memory pipe or a loopback TCP socket, and the wire codec has property tests. The repository's CI
runs on Linux, macOS and Windows, on stable Rust and on 1.85, and it now also runs a test suite
against a real `adbd` in an Android 15 emulator. Tests against a real phone sit behind the
`hardware` feature. Both fixes in 0.1.1 were found on the first real phone, a Samsung Galaxy S10 on
Android 12: USB transfers inside a Tokio runtime panicked, and a fresh handshake could trip over
frames left from a previous session. Neither was reachable over TCP.

## What do these numbers not prove?

- **Pushes are slower in 0.1.1.** A direct-TCP push of 32 MiB took 305.4 ms against 105.3 ms for
  `adb`, because 0.1.1 sends one 64 KiB message at a time and waits for the device to acknowledge
  each. Through the adb server (`--server`) the same push took 89.8 ms. The main branch now speaks
  adbd's windowed flow control and has measured 87.0 ms for the direct push; that change is not in
  a release yet.
- **One machine, one emulator, no phone.** The emulator runs on the same host, so there is no USB
  and no network in the path. On a phone over USB, the cable and the device set transfer times as
  much as the client does.
- **Not a library benchmark.** Each command is a new process with a new session. A program that
  keeps one `Session` open pays the connection cost once.
- **USB is the least covered path.** CI reaches an emulator over TCP, not a phone over USB.
- **Not a drop-in for the `adb` binary.** No external suite checks the CLI against Google's `adb`,
  and rsadb does not implement port forwarding (`forward:`, `reverse:`), `abb`, or TLS pairing for
  Android 11+ wireless debugging, which it reports as `Error::Unsupported`. USB and `adb tcpip`
  connections on those devices use RSA and work.

## Who builds rsadb?

[rsadb](https://rsadb.avarok.net) is an open-source project written by Thomas Braun and published
by [Avarok Cybersecurity](https://avarok.net). Avarok's main product is
[Citadel Workspace](https://work.avarok.net), a post-quantum, peer-to-peer collaborative workspace
built on the Citadel Protocol. rsadb implements the client side of the protocol that Google's `adb`
and `adbd`, from the Android Open Source Project, define.

The source, issues and changelog are on [GitHub](https://github.com/tbraun96/rsadb). Release notes
and benchmark updates are posted on [X at @tbraun96](https://x.com/tbraun96).
