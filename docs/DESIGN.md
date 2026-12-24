# rsadb design

rsadb is an independent implementation of the Android Debug Bridge (ADB)
client protocol in Rust. Your program becomes the ADB host: it talks to
`adbd` on the phone directly over USB or TCP, with no `adb` binary, no adb
server, no libusb and no C toolchain. When another program already owns the
USB interface, the same API can drive a running Google adb server instead.

| Document | Contents |
|---|---|
| [architecture.md](architecture.md) | the layers, the two traits that join them, session internals, error policy, I/O boundaries |
| [protocol.md](protocol.md) | the wire format, handshake, `adbkey.pub` layout, streams, shell v2, `sync:`, the adb-server protocol |
| [COMPAT.md](COMPAT.md) | platforms, Rust versions, devices, which services are implemented, how rsadb compares |

## Why pure Rust

* **No `adb` binary or daemon.** Your program is the ADB host. Nothing to
  install, nothing on port 5037 to fight over, no version skew between your
  code and platform-tools.
* **No libusb, no C.** USB goes through [`nusb`](https://crates.io/crates/nusb),
  which speaks IOKit, usbfs and WinUSB in Rust. The crate is
  `#![forbid(unsafe_code)]` and every dependency is Rust under MIT/Apache/BSD
  licences.
* **Async, typed, small.** Tokio throughout; `Result`s everywhere; the
  library core has no platform code and compiles for targets without USB.
* **Still cooperative.** If Android Studio or Google's adb server already
  holds the USB interface, the `host-client` feature talks to that server
  with the same `Device` API.

## API tour

| Type / module | What it does |
|---|---|
| `wire` | `Message`, `Header`, `Command`, header encode/decode, checksum |
| `auth::HostKey` | generate / load PEM, sign tokens, `adbkey.pub` line |
| `auth::pubkey` | Android's `RSAPublicKey` layout (`n0inv`, `rr`) encode/decode |
| `transport::usb` | `list()`, `find(serial)`, `open()` → `UsbTransport` |
| `transport::tcp` | `connect(addr)` → `TcpTransport`; `parse_endpoint("host[:port]")` |
| `transport::StreamTransport` | frame any `AsyncRead + AsyncWrite` (used by the tests) |
| `Session` | handshake, `open_stream(service)`, banner, negotiated limits |
| `Stream` | one multiplexed ADB stream implementing `Channel` |
| `Channel`, `Connection` | the traits services are written against |
| `services::shell` | `shell_v1`, `shell_v2`, `exec`, `quote` |
| `services::sync::SyncClient` | `list`, `stat`, `pull` (stream of chunks), `push`, `quit` |
| `services::content` | `content query` command building and row parsing |
| `Device<C>` | `shell`, `exec`, `getprop(s)`, `screencap`, `list_dir`, `stat`, `pull*`, `push*`, `content_query`, `reboot` |
| `host::HostClient` | `version`, `devices`, `track_devices`, `device(serial)` → `Connection` |
| `track` | `watch_usb()` (hotplug) and `poll_usb(interval)` attach/detach streams |

Feature flags: `usb`, `tcp`, `host-client`, `cli` (all default), `hardware`
(enables the ignored real-device tests).

## Protocol highlights

The full write-up is [protocol.md](protocol.md). In short:

* Version `0x01000001`, 1 MiB payloads, checksums only for legacy peers.
* Windowed writes when both sides speak `delayed_ack` (the device grants a
  byte window, each `OKAY` returns credit), one `WRTE` in flight per stream
  otherwise; incoming payloads are acknowledged after the caller consumes
  them, so back-pressure reaches the phone.
* A push leaves in 1 MiB `WRTE`s: sixteen `DATA` records of exactly 64 KiB
  each, so they also divide evenly into a legacy device's 256 KiB payload.
* The public key is encoded exactly as `android_pubkey.c` does; the tests
  recompute `n0inv` and `R² mod n` with `num-bigint`, and the encoding of an
  existing Google-generated `adbkey` matches `adbkey.pub` byte for byte.

## How it is tested

Tests need no hardware: an in-process device emulator (`tests/common/fake`)
speaks the phone side of the protocol over an in-memory duplex pipe or a
loopback TCP socket. The codec has property tests (`tests/wire_props.rs`).
Real-device tests sit behind the `hardware` feature and are ignored by
default:

```sh
cargo test --features hardware --test hardware -- --ignored
```

## Rules for every file

No `unsafe` (`#![forbid(unsafe_code)]`); `unwrap`, `expect` and `panic` are
denied by clippy, so library code never panics on input; parsing and
encoding are pure functions, with I/O only in the transports, the key file
and `Device`'s file helpers; every source file stays at or under 250 lines,
which CI enforces.
