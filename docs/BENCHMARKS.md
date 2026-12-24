# rsadb benchmarks

How long a complete command takes, as a person or a script sees it: one process per command, timed
from start to exit, against an Android emulator on the same machine. rsadb is compared with Google's
`adb` (platform-tools) and with the CLI of the `adb_client` crate, the other Rust ADB client.

## Results

<!-- BEGIN bench/summary.py -->
| Client | `shell echo` | `ls /system/bin` | push 32 MiB | pull 32 MiB |
|---|---:|---:|---:|---:|
| rsadb, direct TCP | 13.0 | 13.2 | 305.4 | 180.4 |
| rsadb `--server` | 12.6 | 12.6 | 89.8 | 291.7 |
| adb, server running | 22.9 | 25.5 | 105.3 | 231.6 |
| adb, no server yet | 244.4 | 247.8 | 321.5 | 457.2 |
| adb_client CLI, direct TCP | 13.7 | fails (21 of 21) | fails (21 of 21) | 327.4 |

Median wall time per command in milliseconds, 21 runs each, lower is better. rsadb 0.1.1 at `620296ef8fe7`, Google adb 37.0.1-15733141, adb_cli 4.0.1; Android 15 (sdk_gphone64_arm64, arm64-v8a) emulator on Apple M3 Max, macOS 27.2.
<!-- END bench/summary.py -->

## What the numbers say

* **Short commands.** A `shell` or `ls` through rsadb takes about half the time of the same command
  through Google's `adb` with its server already running: rsadb opens one connection straight to
  `adbd`, where `adb` asks its server, which relays to the device. With no server running yet, the
  first `adb` command also starts the server and waits for the device (`wait-for-device`, which a
  script needs; without it the command fails with "device offline").
* **Pulling a file** takes less time with rsadb over a direct connection than with `adb`.
* **Pushing a file is slower with rsadb over a direct connection**: about three times the time of
  `adb`. rsadb sends one message at a time and waits for the device's acknowledgement before the
  next, ADB's basic flow control. Through a running adb server (`--server`), where the server
  does the writing, rsadb pushes as fast as `adb` itself, so the gap is in rsadb's own write path.
* **`adb_client` 4.0.1** matches rsadb on `shell`, is slower on `pull`, and fails the other two
  operations on this emulator: every `push` stops with "Wrong command received OKAY", and `list`
  returns 345 of the 451 entries in `/system/bin`. Failed runs are counted as failures, never as
  times.

## Method

`bench/run.py` (Python standard library only) runs each client as a separate process and records
one JSON object per run in `bench/published/`. For every run it checks the result: the echoed text,
the SHA-256 of the pushed file on the device and of the pulled file on the host, and the number of
directory entries against the shell's `ls -a`. The order of the clients is shuffled in every round
and two warm-up rounds are dropped. `bench/summary.py` writes the table above from that file, and CI
checks that the two agree.

Clients:

| Name | Command |
|---|---|
| rsadb, direct TCP | `rsadb -t 127.0.0.1:5555 …`: a new session (CNXN and RSA authentication) per command |
| rsadb `--server` | `rsadb --server -s emulator-5554 …`: through Google's adb server |
| adb, server running | `adb -s emulator-5554 …`, the server already connected to the emulator |
| adb, no server yet | `adb kill-server`, then `adb -s emulator-5554 wait-for-device …` |
| adb_client CLI, direct TCP | `adb_cli tcp 127.0.0.1:5555 …` (adb_cli 4.0.1) |

To run it:

```sh
cargo build --release
python3 bench/run.py --rsadb target/release/rsadb --adb "$ANDROID_HOME/platform-tools/adb" \
  --adb-cli "$(command -v adb_cli)" --tcp 127.0.0.1:5555 --serial emulator-5554 \
  --runs 21 --warmup 2 --size-mib 32 --out bench/published/results.jsonl
python3 bench/summary.py bench/published/results.jsonl docs/BENCHMARKS.md
```

## Limits

* **One machine, one emulator.** The emulator runs on the same host, so there is no USB and no
  network in the path; on a phone over USB the transfer times are set by the cable and the device
  as much as by the client.
* **Not a library benchmark.** Each command is a new process with a new session. A program that
  keeps one rsadb `Session` open pays the connection cost once.
* **The host was busy.** The machine was running other work during the run; the table reports
  medians, and the per-run times are in the results file.
