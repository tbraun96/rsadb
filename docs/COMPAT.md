# rsadb compatibility

rsadb is an independent implementation of the Android Debug Bridge (ADB)
client protocol. It is not a drop-in replacement for Google's `adb` binary,
and no external test suite is run against it. This page states what it
speaks, where it runs and what it leaves out.

## Rust and platforms

| | |
|---|---|
| Minimum Rust | 1.85 (`rust-version` in `Cargo.toml`, edition 2024) |
| CI | Linux, macOS and Windows, each on stable Rust and on 1.85 |
| USB | through [`nusb`](https://crates.io/crates/nusb): IOKit (macOS), usbfs (Linux), WinUSB (Windows) |
| Without USB | `--no-default-features` builds the library core, which has no platform code |
| Runtime | Tokio |

On Linux your user must be able to open the USB device node: the same udev
rules adb needs. Direct USB needs exclusive access to the ADB interface; if
another adb server holds it, rsadb reports `Error::ClaimFailed`, and the
`host-client` feature can go through that server instead.

## Devices

* **Protocol version.** rsadb announces `0x01000001` and a 1 MiB payload
  limit, and uses the minimum of its own and the device's values. A device
  that sends `0` as its limit is treated as a legacy 256 KiB peer. Checksums
  are used only with peers older than `0x01000001`.
* **Host key.** `~/.android/adbkey` is read or created, and its public key
  is encoded byte for byte as Google's adb encodes it, so a phone that
  already trusts that key trusts rsadb without asking again.
* **Real hardware.** The 0.1.1 fixes were found on a Samsung Galaxy S10
  running Android 12. Emulators work over TCP (`-t 127.0.0.1:5555`) or
  through the adb server.

## What is implemented

| Area | Status |
|---|---|
| `CNXN` / `AUTH` handshake, RSA signature and public-key paths | yes |
| `A_STLS` (TLS authentication, Android 11+ wireless pairing) | detected, reported as `Error::Unsupported` |
| USB and TCP transports | yes |
| `shell:` and `shell,v2:` (stdout, stderr, exit code) | yes |
| `exec:` (used for `screencap -p`) | yes |
| `sync:` `LIST`/`LIS2`, `STAT`/`STA2`, `RECV`/`RCV2`, `SEND`/`SND2` | yes, uncompressed only |
| `reboot:` | yes |
| `delayed_ack` (windowed flow control) | yes; one write in flight on devices without it |
| `abb` / `abb_exec` | advertised in the banner, not wrapped; use `shell` |
| `forward:` / `reverse:` | not implemented |
| adb server client (`host:version`, `host:devices-l`, `host:track-devices`, `host:transport:<serial>`) | yes |
| USB attach/detach tracking | `watch_usb()` (hotplug) and `poll_usb()` |
| Background server | none: each process owns its own session |

On devices that use TLS for wireless debugging, USB and `adb tcpip`
connections still use RSA and work.

## How it compares

| | rsadb | Google `adb` | `adb_client` | `mozdevice` | `forensic-adb` |
|---|---|---|---|---|---|
| Needs an adb server running | no | is one | no (USB) / yes (TCP) | yes | yes |
| Direct USB to the phone | yes (`nusb`) | yes | yes (`rusb`/libusb) | no | no |
| Pure Rust, no C linked | yes | no | no (libusb) | yes | yes |
| Async | tokio | n/a | blocking | blocking | tokio |
| RSA host-key auth | yes | yes | yes | via server | via server |
| Shell v2 (stderr + exit code) | yes | yes | not documented | no | no |
| `sync:` pull/push/list/stat | yes | yes | yes | yes | yes |
| Licence | MIT/Apache-2.0 | Apache-2.0 | MIT | MPL-2.0 | MPL-2.0 |

Rows for other crates reflect their public documentation at the time of
writing; corrections are welcome.

## CLI

`rsadb` covers `devices`, `shell`, `exec`, `pull`, `push`, `ls`,
`screencap`, `getprop`, `connect` and `keygen`, with `-s SERIAL`,
`-t HOST[:PORT]`, `--server`, `--auth-wait SECS` and `--key PATH`. Exit
codes: 0 ok, 1 failure, 2 usage, 3 no device, 4 device has not authorised
this key, 5 USB interface held by another process, 6 unsupported by the
device, 7 the device reported a failure.
