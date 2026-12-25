<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/mark-ondark.svg">
  <img src="assets/mark.svg" alt="rsadb" height="72">
</picture>

# rsadb

**The Android Debug Bridge, in pure Rust.**

Straight to `adbd` over USB or TCP. No `adb` binary, no server on port 5037,
no libusb, no C toolchain.

[![crates.io](https://img.shields.io/crates/v/rsadb.svg?style=flat-square&color=a8186f)](https://crates.io/crates/rsadb)
[![docs.rs](https://img.shields.io/docsrs/rsadb?style=flat-square)](https://docs.rs/rsadb)
[![CI](https://img.shields.io/github/actions/workflow/status/tbraun96/rsadb/ci.yml?style=flat-square&label=CI)](https://github.com/tbraun96/rsadb/actions/workflows/ci.yml)
[![license](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg?style=flat-square)](#license)
[![suite](https://img.shields.io/badge/Android%2015%20emulator-suite%20passing-a8186f.svg?style=flat-square)](https://github.com/tbraun96/rsadb/actions/workflows/emulator.yml)
[![speed](https://img.shields.io/badge/shell%201.8%C3%97%20faster%20than-adb-a8186f.svg?style=flat-square)](#benchmarks)
[![unsafe](https://img.shields.io/badge/unsafe-forbidden-a8186f.svg?style=flat-square)](docs/DESIGN.md#why-pure-rust)
[![MSRV](https://img.shields.io/badge/MSRV-1.85-6E6880.svg?style=flat-square)](#compatibility)

[Docs](https://docs.rs/rsadb) &nbsp;·&nbsp;
[Quick start](#quick-start) &nbsp;·&nbsp;
[Compatibility](#compatibility) &nbsp;·&nbsp;
[Questions](#questions-people-ask) &nbsp;·&nbsp;
[Avarok](https://avarok.net) &nbsp;·&nbsp; Website: [rsadb.avarok.net](https://rsadb.avarok.net)

</div>

---

rsadb is a pure-Rust implementation of the Android Debug Bridge (ADB) client
protocol, as a library and a CLI. It talks to `adbd` on the phone directly
over USB or TCP: no `adb` binary, no adb server, no libusb, no C toolchain.
When another program already holds the USB interface, the same `Device` API
can drive a running Google adb server instead.

**Status.** Version 0.1.1, [on crates.io](https://crates.io/crates/rsadb),
MIT OR Apache-2.0, MSRV 1.85. The crate is `#![forbid(unsafe_code)]`, async
on Tokio, and its USB goes through [`nusb`](https://crates.io/crates/nusb).

## Quick start

### Library

```toml
[dependencies]
rsadb = "0.1"
tokio = { version = "1", features = ["rt-multi-thread", "macros"] }
```

```rust,no_run
use rsadb::{auth, transport::usb, Device, Session};
use std::time::Duration;

#[tokio::main]
async fn main() -> rsadb::Result<()> {
    // Reuse ~/.android/adbkey if Google's adb already made one, else create it.
    let key = auth::load_or_generate(&auth::default_key_paths()?, "me@laptop")?;

    // First (or only) ADB device on the bus; pass Some(serial) to choose.
    let info = usb::find(None).await?;
    let transport = usb::open(&info).await?;

    // CNXN + AUTH; waits up to 60 s for the "Allow USB debugging?" tap.
    let session = Session::connect(transport, &key, Duration::from_secs(60)).await?;
    let device = Device::new(session);

    println!("{}", device.getprop("ro.product.model").await?);
    let out = device.shell("ls -l /sdcard").await?;
    print!("{}", out.stdout_text());
    std::fs::write("screen.png", device.screencap().await?)?;
    Ok(())
}
```

Over TCP (`adb tcpip 5555` on the phone, or an emulator):

```rust,no_run
# async fn demo(key: rsadb::HostKey) -> rsadb::Result<()> {
let transport = rsadb::transport::tcp::connect(("192.168.1.20", 5555)).await?;
let session = rsadb::Session::connect(transport, &key, std::time::Duration::from_secs(60)).await?;
# Ok(()) }
```

Through a running Google adb server (when something else owns the USB
interface):

```rust,no_run
# async fn demo() -> rsadb::Result<()> {
let server = rsadb::host::HostClient::local();
let device = rsadb::Device::new(server.only_device().await?);
println!("{:?}", device.list_dir("/sdcard").await?);
# Ok(()) }
```

Shelling out to `adb` becomes a typed call:
```diff
- let out = Command::new("adb").args(["shell", "getprop", "ro.product.model"]).output()?;
+ let model = device.getprop("ro.product.model").await?;
```

### CLI

```sh
cargo install rsadb
rsadb devices
rsadb shell getprop ro.build.version.release
rsadb pull /sdcard/DCIM/Camera/IMG_0001.jpg .
rsadb push ./app-debug.apk /data/local/tmp/
rsadb screencap screen.png
rsadb -t 192.168.1.20 shell id       # TCP
rsadb --server devices               # via Google's adb server
rsadb keygen                         # print ~/.android/adbkey.pub, creating it if needed
```

Exit codes: 0 ok, 1 failure, 2 usage, 3 no device, 4 device has not
authorised this key, 5 USB interface held by another process, 6 unsupported
by the device, 7 the device reported a failure.

## Benchmarks

One command per process against an Android 15 emulator, 21 runs each, compared
with Google's `adb` and the `adb_client` CLI ([docs/BENCHMARKS.md](docs/BENCHMARKS.md)
has the table, the method and the raw results). With adb's server already
running, rsadb's `shell` and `ls` take about half the time, a 32 MiB pull
takes two thirds and a 32 MiB push four fifths. Pushes and pulls are bound by
the emulator, which moves bytes at the same rate for both clients; rsadb's
advantage there is the shorter fixed cost of a command.

## What this does not prove

* **CI reaches an emulator, not a phone.** Most tests drive an in-process
  fake device (`tests/common/fake`); `tests/emulator.rs` runs against a real
  `adbd` in an Android 15 emulator. Real-device tests are ignored unless run
  with `--features hardware`, so CI does not exercise a phone or USB.
* **USB is the least covered path.** Both 0.1.1 fixes were found on the
  first real phone (a Samsung Galaxy S10, Android 12), and neither was
  reachable over TCP, which is the path the emulator uses.
* **The comparison table is not a test.** Rows for other crates in
  [docs/COMPAT.md](docs/COMPAT.md#how-it-compares) reflect their public
  documentation, not runs of them.
* **Not a drop-in for the `adb` binary.** No external suite checks the CLI against Google's `adb`.

## Limitations

* **`A_STLS` / TLS authentication** (Android 11+ wireless debugging with
  pairing) is detected and reported as `Error::Unsupported`. USB and
  `adb tcpip` connections on those devices use RSA and work.
* **`abb` / `abb_exec`** (binder-level `cmd` transport) is advertised in the
  banner but not wrapped; use `shell`.
* **Port forwarding / reverse** (`forward:`, `reverse:`) are not implemented.
* **Hotplug on Windows** goes through `nusb::watch_devices`; `poll_usb` is
  the fallback everywhere.
* **No background server.** `rsadb connect` verifies a TCP device and
  exits; each process owns its own session.
* Compression flags on `RCV2`/`SND2` are always zero (uncompressed).

## Compatibility

* **Rust:** 1.85 or newer; CI runs Linux, macOS and Windows on stable and
  on 1.85.
* **USB:** IOKit, usbfs and WinUSB through `nusb`; on Linux, the same udev
  rules adb needs. Without default features the library core builds with
  no platform code.
* **Devices:** protocol version `0x01000001` with 1 MiB payloads, and
  legacy peers (checksums, 256 KiB). An existing `~/.android/adbkey` is
  reused and encoded exactly as adb encodes it.
* **Emulators:** over TCP or through the adb server.

Platforms, implemented services and a comparison with Google's `adb`,
`adb_client`, `mozdevice` and `forensic-adb` are in
[docs/COMPAT.md](docs/COMPAT.md).

## How it works

A stack of small layers, each testable without the one below it: `wire`
(24-byte headers) and `auth` (RSA keys, `adbkey.pub`) at the bottom; a
`Transport` (USB, TCP, or any byte stream); a `Session` that does the
`CNXN`/`AUTH` handshake and multiplexes streams with `OKAY` flow control;
services (`shell`, `shell,v2`, `exec`, `sync:`, `reboot:`) written once
against the `Channel`/`Connection` traits; and `Device`, the typed helpers.
`HostClient` implements the same traits over a running adb server.

[docs/DESIGN.md](docs/DESIGN.md) has the API tour,
[docs/architecture.md](docs/architecture.md) the session internals and
[docs/protocol.md](docs/protocol.md) the wire protocol as rsadb speaks it.

## Security notes

* **Host key.** `~/.android/adbkey` is a 2048-bit RSA private key; rsadb
  creates it with mode 0600 and never transmits it. Anyone holding it can
  act as your computer towards every phone that trusted it, so treat it
  like an SSH key. Pass `auth::KeyPaths` to use a different location.
* **The prompt.** A phone that does not know the key shows "Allow USB
  debugging?" with the key's fingerprint. rsadb sends the key and waits for
  the time you give it; `Error::Unauthorized` means nobody tapped Allow.
  Only accept prompts you expected.
* **Command lines.** `Device::shell` runs whatever string you pass through
  `/system/bin/sh` on the phone. Property names are validated, and
  `content_query` quotes its arguments, but for your own commands use
  `services::shell::quote` on untrusted pieces.
* **Bounds.** Payload lengths are checked against the negotiated limit
  before allocation; sync `DATA` chunks are capped at 64 KiB.
* **Timing side channel in `rsa`.** [RUSTSEC-2023-0071](https://rustsec.org/advisories/RUSTSEC-2023-0071)
  affects the `rsa` crate. rsadb performs one signature per connection with
  a local key and exposes no repeated-timing oracle; see `deny.toml` and
  `SECURITY.md`.

## Questions people ask

**Is rsadb a replacement for the adb binary?** It is an ADB host in your
own program, plus a CLI with `devices`, `shell`, `exec`, `pull`, `push`,
`ls`, `screencap`, `getprop`, `connect` and `keygen`. It does not implement
port forwarding, `abb` or TLS pairing ([Limitations](#limitations)).

**Do I need to stop Google's adb server?** For direct USB, yes: only one
process can claim the interface (`Error::ClaimFailed` tells you). Or keep
it running and use `--server` / `HostClient` instead.

**Do I need udev rules on Linux?** The same ones adb needs: your user must
be able to open the USB device node.

**Will my phone ask again?** Not if you reuse `~/.android/adbkey`; that is
the default and the encoding matches adb's exactly.

**Can I use it in a commercial or closed-source project?** Yes, under the
terms of either licence: MIT or Apache-2.0.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). Tests need no hardware: an
in-process device emulator speaks the phone side of the protocol. Real-device
tests run with `cargo test --features hardware --test hardware -- --ignored`.
Report vulnerabilities privately, as [SECURITY.md](SECURITY.md) describes.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or
[MIT license](LICENSE-MIT) at your option. Unless you explicitly state
otherwise, any contribution intentionally submitted for inclusion in the
work by you shall be dual licensed as above, without any additional terms
or conditions.

---
<!-- more-software:begin -->Enjoy superior, free, open-source, non-GPL licensed software? Consider following Thomas Braun
([GitHub](https://github.com/tbraun96) ◆ [thomaspbraun.com](https://thomaspbraun.com) ◆ [LinkedIn](https://linkedin.com/in/tpbraun) ◆ [Medium Blog](https://blog.thomaspbraun.com/)).
Here's a list of more software: [leafmark](https://leafmark.avarok.net) (PDF to Markdown) ◆ [scribal](https://scribal.avarok.net) (HTML to Markdown) ◆ [perennial](https://perennial.avarok.net) (persistent collections) ◆ [tinto](https://tinto.avarok.net) (terminal colours) ◆ [heic-rs](https://heic-rs.avarok.net) (HEIC codec) ◆ [heapdex](https://heapdex.avarok.net) (indexed priority queue) ◆ [glance](https://glance.avarok.net/) (accessibility checker) ◆ [swath](https://swath.avarok.net) (image processing) ◆ [contourist](https://contourist.avarok.net) (bitmap to SVG tracing) ◆ [figtrim](https://figtrim.avarok.net) (short float formatting) ◆ [hueline](https://hueline.avarok.net) (ANSI to HTML) ◆ [spanwise](https://spanwise.avarok.net) (intervals for Python) ◆ [vtgrid](https://vtgrid.avarok.net) (terminal screen for Python) ◆ [geocrumb](https://geocrumb.avarok.net) (geohashes for Python) ◆ [atlas](https://atlasinference.io) (LLM inference engine) ◆ [dgx-vllm](https://github.com/Avarok-Cybersecurity/dgx-vllm) (vLLM for DGX) ◆ [llmnet](https://github.com/Avarok-Cybersecurity/llmnet) (composable AI topologies) ◆ [Citadel Workspace](https://work.avarok.net) (post-quantum workspace) ◆ [Citadel Protocol SDK](https://avarok.net) (post-quantum encryption SDK) ◆ [vortex](https://vortex.avarok.net) (worker pool) ◆ [zstd-rs](https://zstd-rs.avarok.net) (Zstandard codec) ◆ [lattice-db](https://avarok-cybersecurity.github.io/lattice-db/) (graph and vector database) ◆ [rillz](https://github.com/Avarok-Cybersecurity/rillz) (small-frame lossless codec) ◆ [gpu-async-reactor](https://github.com/Avarok-Cybersecurity/gpu-async-reactor) (async GPU completion) ◆ [geoharness](https://geo.avarok.net) (site build and deploy) ◆ [ccox](https://github.com/Avarok-Cybersecurity/ccox) (code compliance checks) ◆ [atsgate](https://ats.express) (resume scorer)<!-- more-software:end -->
