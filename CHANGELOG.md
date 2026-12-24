# Changelog

All notable changes to this project are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project
adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Changed

- Pushing is several times faster over a direct connection: a 32 MiB push to an Android 15
  emulator over TCP took a median 305 ms and now takes 87 ms (Google's adb, its server running:
  108 ms; docs/BENCHMARKS.md). rsadb now announces `delayed_ack`;
  when the device speaks it too (adbd has for years), `OPEN` offers a 32 MiB receive window,
  writes leave while the device's grant has credit instead of waiting for an `OKAY` each, and
  every `OKAY` carries its byte count. A device without the feature still gets one write at a
  time. A push also leaves in 1 MiB writes (sixteen 64 KiB `DATA` records) rather than one
  message per 64 KiB chunk, and a message's header and payload leave in one vectored write.
- The CLI runs on a single-threaded Tokio runtime: one process, one session, no worker pool to
  start.

### Fixed

- The CLI panicked with "failed printing to stdout: Broken pipe" when its output went to a reader
  that stopped early, such as `rsadb ls /system/bin | head`. It now stops quietly and exits with
  status 141 (128 + SIGPIPE), as a tool the signal killed would.

- `shell` (shell protocol v2) could fail with "stream closed" after the command had already run.
  A command that does not read stdin, such as `echo`, can exit before adbd acknowledges our
  close-stdin frame, and adbd then closes the stream without that acknowledgement. The output and
  exit code were already queued; they are now returned. Seen on an Android 15 emulator over TCP in
  about one `rsadb shell echo` in seven.

## [0.1.1] - 2026-09-12

### Fixed

- USB transfers inside a Tokio runtime panicked with "Awaiting blocking syscall without an async
  runtime": `nusb`'s `tokio` feature is now enabled. Nothing that opened a device over USB from an
  async context worked before this; the TCP path was unaffected, which is why the emulator never
  showed it.
- A fresh handshake could fail with "unexpected CLSE during handshake" or report the host key as
  unauthorised, intermittently. A device still tearing down a previous session's streams leaves
  those frames in the bulk endpoint, and they arrive before the banner. Stream frames are now
  skipped during the handshake, up to a bound, instead of being treated as protocol errors.

Both were found on the first real phone (a Samsung Galaxy S10, Android 12) and neither is
reachable over TCP.

## [0.1.0] - 2026-09-11

### Added

- `wire`: 24-byte ADB message headers, command words, checksum, bounds
  checking before payload allocation.
- `auth`: RSA host keys (`~/.android/adbkey`, PKCS#8 or PKCS#1 PEM),
  generation with 0600 permissions, Android `adbkey.pub` encoding
  (`n0inv`, `R² mod n`) byte-compatible with Google's adb, token signing
  (PKCS#1 v1.5 + SHA-1 DigestInfo).
- `transport`: `Transport` trait; USB over `nusb` (interface
  0xFF/0x42/0x01, bulk endpoints, zero-length packet handling,
  `ClaimFailed` when another adb holds the interface); TCP; a framed
  transport over any `AsyncRead + AsyncWrite`.
- `session`: `CNXN`/`AUTH` handshake with signature and public-key
  paths, `Unauthorized` after a caller-chosen wait, `A_STLS` reported as
  `Unsupported`, version and payload negotiation, multiplexed streams with
  `OKAY` flow control and consumer-driven acknowledgement.
- `services`: `shell:`, `shell,v2:` (framed stdin/stdout/stderr/exit),
  `exec:`, `sync:` (`LIST`/`LIS2`, `STAT`/`STA2`, `RECV`/`RCV2`,
  `SEND`/`SND2`, 64 KiB `DATA` chunks), `reboot:`, `getprop` parsing,
  `content query` row parsing with a row-count cross-check.
- `Device`: typed helpers (`getprop`, `getprops`, `shell`, `exec`,
  `screencap`, `list_dir`, `stat`, `pull`, `pull_to_file`, `push_file`,
  `push_bytes`, `content_query`, `reboot`).
- `host`: client for a running Google adb server (`host:version`,
  `host:devices-l`, `host:track-devices`, `host:transport:<serial>`).
- `track`: USB attach/detach streams via hotplug or polling.
- CLI `rsadb`: `devices`, `shell`, `exec`, `pull`, `push`, `ls`,
  `screencap`, `getprop`, `connect`, `keygen`.
- Tests: in-process device emulator, property tests for the codec,
  ignored hardware tests behind the `hardware` feature.

### Known limitations

- TLS authentication (`A_STLS`), `abb`, `forward:`/`reverse:` and sync
  compression are not implemented.

[Unreleased]: https://github.com/tbraun96/rsadb/compare/v0.1.0...HEAD
[0.1.0]: https://github.com/tbraun96/rsadb/releases/tag/v0.1.0
