# rsadb benchmarks

How long a complete command takes, as a person or a script sees it: one process per command, timed
from start to exit, against an Android emulator on the same machine. rsadb is compared with Google's
`adb` (platform-tools) and with the CLI of the `adb_client` crate, the other Rust ADB client.

## Results

<!-- BEGIN bench/summary.py -->
| Client | `shell echo` | `ls /system/bin` | push 32 MiB | pull 32 MiB |
|---|---:|---:|---:|---:|
| rsadb, direct TCP | 13.0 | 13.0 | 87.0 | 113.5 |
| rsadb `--server` | 12.6 | 12.4 | 92.9 | 165.5 |
| adb, server running | 22.6 | 28.2 | 108.4 | 178.3 |
| adb, no server yet | 246.0 | 259.8 | 328.1 | 396.4 |
| adb_client CLI, direct TCP | 14.0 | fails (42 of 42) | fails (42 of 42) | 279.4 |

Median wall time per command in milliseconds, 42 runs each, lower is better. rsadb 0.1.1 at `a8e2bbf1e5d8`, Google adb 37.0.1-15733141, adb_cli 4.0.1; Android 15 (sdk_gphone64_arm64, arm64-v8a) emulator on Apple M3 Max, macOS 27.2.
<!-- END bench/summary.py -->

## What the numbers say

Against Google's `adb` with its server already running, the fair baseline for a script that runs
many commands, rsadb over a direct connection takes 0.58 of the time for `shell`, 0.46 for `ls`,
0.80 for a 32 MiB push and 0.64 for a 32 MiB pull (medians above).

* **Short commands.** rsadb opens one connection straight to `adbd`, where `adb` asks its server,
  which relays to the device. With no server running yet, the first `adb` command also starts the
  server and waits for the device (`wait-for-device`, which a script needs; without it the command
  fails with "device offline").
* **Pushing a file** took 305 ms at `620296ef8fe7`, about three times `adb`'s time, because rsadb
  sent one 64 KiB message at a time and waited for the device's acknowledgement of each. It now
  speaks `delayed_ack`, adbd's windowed flow control (32 MiB in flight instead of one message),
  and sends 1 MiB messages: 87 ms here, less than `adb`.
* **Push and pull are bound by the emulator, not the client.** Marginal cost per byte is the same
  for both clients: in a spot check outside the results file (15 interleaved runs, same host),
  going from 32 MiB to 128 MiB added 159 ms to an rsadb push and 172 ms to an `adb` push, about
  600 MB/s each, and pushing to `/dev/null` on the device took as long as pushing to a file. On a
  pull adbd chooses the message sizes, mostly 29 KiB and 36 KiB pieces of its 64 KiB chunks, and
  delivered about 400 MB/s to rsadb and 310 MB/s to `adb`. During those transfers rsadb's own
  CPU time was a fifth of the wall time. What is left between the two clients is the fixed cost
  of a command, about 10 ms for rsadb and 20 ms for `adb`, so on a 32 MiB transfer the ratio
  cannot approach the 2x of the short commands.
* **`adb_client` 4.0.1** matches rsadb on `shell`, is slower on `pull`, and fails the other two
  operations on this emulator: every `push` stops with "Wrong command received OKAY", and `list`
  returns 345 of the 449 entries in `/system/bin`. Failed runs are counted as failures, never as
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

The published file holds two such runs of the same build, made a quarter of an hour apart and
concatenated (42 runs per cell), because the host's load changed between them and neither run
alone is the fairer one. The results at `620296ef8fe7`, before the push change, are kept beside it
in `bench/published/`.

## Limits

* **One machine, one emulator.** The emulator runs on the same host, so there is no USB and no
  network in the path; on a phone over USB the transfer times are set by the cable and the device
  as much as by the client.
* **Not a library benchmark.** Each command is a new process with a new session. A program that
  keeps one rsadb `Session` open pays the connection cost once.
* **The host was busy.** The machine was running other work during both runs (load average
  between 12 and 50 on 16 cores); the table reports medians, and the per-run times are in the
  results file.
