#!/usr/bin/env python3
"""Black-box benchmark of ADB command-line clients against one Android device or emulator.

Each sample is one process: the wall time of a complete command, as a user or a script sees it.
Clients compared:
  rsadb-tcp          rsadb -t HOST:PORT          straight to adbd over TCP, a new session per command
  rsadb-server       rsadb --server              through a running Google adb server
  adb-warm           adb -s SERIAL               Google's adb, its server already running and connected
  adb-cold           adb -s SERIAL wait-for-device  Google's adb with no server running (started by the command)
  adb_client-tcp     adb_cli tcp HOST:PORT       the adb_client crate's CLI, straight to adbd over TCP
Operations: shell (echo), push and pull of one file of --size-mib random bytes, ls of a directory.
Every sample's output is checked (echo text, pushed and pulled bytes' SHA-256, entry count), so a
fast failure is never recorded as a fast success: a failed sample is written with "ok": false and its
error, and no time. Order of clients is shuffled each round; warm-up rounds are
dropped. One JSON object per sample goes to --out.

Usage: bench/run.py --rsadb target/release/rsadb --adb PATH/adb --adb-cli PATH/adb_cli \
         --tcp 127.0.0.1:5555 --serial emulator-5554 --runs 15 --size-mib 32 --out FILE
"""
import argparse
import hashlib
import json
import os
import platform
import random
import re
import subprocess
import sys
import tempfile
import time

REMOTE_DIR = "/data/local/tmp"
LS_DIR = "/system/bin"


def public(text):
    """Text safe to publish: no host paths (home, temporary files, tool locations)."""
    for local in sorted({os.path.expanduser("~"), tempfile.gettempdir(), os.path.realpath(tempfile.gettempdir())}, key=len, reverse=True):
        text = text.replace(local, "<local>")
    return re.sub(r"(?<![\w/.-])(/private)?/(var/folders|tmp|Users|home)/\S*", "<local>", text)


def shown(cmd):
    """The command as recorded: tools by name, local files by name, device paths in full."""
    return " ".join(os.path.basename(c) if os.path.exists(c) else c for c in cmd)


def run(cmd, timeout=300):
    start = time.perf_counter()
    proc = subprocess.run(cmd, capture_output=True, timeout=timeout)
    elapsed = (time.perf_counter() - start) * 1000.0
    if proc.returncode != 0:
        err = [l.strip() for l in proc.stderr.decode(errors="replace").splitlines() if l.strip()]
        raise RuntimeError(public(f"{shown(cmd)} exited {proc.returncode}: {' / '.join(err[:2])[:240]}"))
    return elapsed, proc.stdout, proc.stderr


def clients(a):
    adb_s = [a.adb, "-s", a.serial]
    return {
        "rsadb-tcp": {"base": [a.rsadb, "-t", a.tcp], "kind": "rsadb"},
        "rsadb-server": {"base": [a.rsadb, "--server", "-s", a.serial], "kind": "rsadb"},
        "adb-warm": {"base": adb_s, "kind": "adb"},
        "adb-cold": {"base": adb_s + ["wait-for-device"], "kind": "adb", "cold": True},
        "adb_client-tcp": {"base": [a.adb_cli, "tcp", a.tcp], "kind": "adb_cli"},
    }


def command(client, op, local, remote):
    base, kind = client["base"], client["kind"]
    if op == "shell":
        return base + ["shell", "echo", "rsadb-bench"]
    if op == "ls":
        if kind == "adb_cli":
            return base + ["list", LS_DIR]
        if kind == "rsadb":
            return base + ["ls", LS_DIR]
        return base + ["shell", "ls", "-a", LS_DIR]
    if op == "push":
        return base + ["push", local, remote]
    if op == "pull":
        return base + ["pull", remote, local]
    raise ValueError(op)


def count_entries(out):
    names = [l.split()[-1] for l in out.decode(errors="replace").splitlines() if l.strip()]
    return len([n for n in names if n not in (".", "..")])


def prepare(client, a):
    if client.get("cold"):
        subprocess.run([a.adb, "kill-server"], capture_output=True, timeout=30)
        time.sleep(0.5)


def settle(a):
    """Bring the adb server back and connected after a cold sample, so warm samples stay warm."""
    run([a.adb, "-s", a.serial, "wait-for-device"], timeout=120)
    run([a.adb, "-s", a.serial, "shell", "true"], timeout=120)


def sample(name, client, op, a, src, digest, expected_ls):
    with tempfile.TemporaryDirectory() as tmp:
        remote = f"{REMOTE_DIR}/rsadb-bench-{name}.bin"
        local = src if op == "push" else os.path.join(tmp, "pulled.bin")
        if op == "pull":
            run([a.adb, "-s", a.serial, "push", src, remote])
        prepare(client, a)
        ms, out, err = run(command(client, op, local, remote))
        if client["kind"] == "adb_cli":
            out += err  # adb_cli prints listings as log lines on stderr
        if op == "shell" and out.decode(errors="replace").strip() != "rsadb-bench":
            raise RuntimeError(f"{name} shell printed {out[:80]!r}")
        if op == "push":
            _, rd, _ = run([a.adb, "-s", a.serial, "shell", "sha256sum", remote])
            if rd.decode().split()[0] != digest:
                raise RuntimeError(f"{name} push: remote digest differs")
        if op == "pull":
            with open(local, "rb") as f:
                if hashlib.sha256(f.read()).hexdigest() != digest:
                    raise RuntimeError(f"{name} pull: local digest differs")
        if op == "ls" and abs(count_entries(out) - expected_ls) > 2:
            raise RuntimeError(f"{name} ls listed {count_entries(out)} entries, expected about {expected_ls}")
        if client.get("cold"):
            settle(a)
        return ms


def git_commit():
    """The commit the rsadb binary is built from: the last one to change src/ or the manifest.

    Refused if those files have local changes, so a recorded commit always names the code measured.
    """
    root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
    code = ["src", "Cargo.toml", "Cargo.lock"]
    git = lambda *args: subprocess.run(["git", "-C", root, *args], capture_output=True, text=True, check=True).stdout.strip()
    if git("status", "--porcelain", "--", *code):
        raise SystemExit("rsadb's src/ or manifest has uncommitted changes; benchmark a commit")
    return git("log", "-1", "--format=%h", "--abbrev=12", "--", *code)


def describe(a):
    getprop = lambda p: run([a.adb, "-s", a.serial, "shell", "getprop", p])[1].decode().strip()
    host = platform.platform()
    if sys.platform == "darwin":
        host = subprocess.run(["sysctl", "-n", "machdep.cpu.brand_string"], capture_output=True, text=True).stdout.strip() + ", macOS " + platform.mac_ver()[0]
    version = lambda cmd: subprocess.run(cmd, capture_output=True, text=True).stdout.splitlines()[0].strip()
    return {
        "host": host,
        "device": f"Android {getprop('ro.build.version.release')} ({getprop('ro.product.model')}, {getprop('ro.product.cpu.abi')})",
        "rsadbVersion": version([a.rsadb, "--version"]),
        "rsadbCommit": git_commit(),
        "adbVersion": [l for l in subprocess.run([a.adb, "version"], capture_output=True, text=True).stdout.splitlines() if l.startswith("Version")][0],
        "adbClientVersion": version([a.adb_cli, "--version"]),
    }


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    for flag in ("--rsadb", "--adb", "--adb-cli", "--tcp", "--serial", "--out"):
        p.add_argument(flag, required=True)
    p.add_argument("--runs", type=int, required=True)
    p.add_argument("--warmup", type=int, required=True)
    p.add_argument("--size-mib", type=int, required=True)
    p.add_argument("--ops", default="shell,ls,push,pull")
    a = p.parse_args()
    settle(a)
    meta = describe(a)
    expected_ls = count_entries(run([a.adb, "-s", a.serial, "shell", "ls", "-a", LS_DIR])[1])
    with tempfile.TemporaryDirectory() as tmp:
        src = os.path.join(tmp, "payload.bin")
        payload = os.urandom(a.size_mib * 1024 * 1024)
        with open(src, "wb") as f:
            f.write(payload)
        digest = hashlib.sha256(payload).hexdigest()
        cs = clients(a)
        with open(a.out, "w") as out:
            for op in a.ops.split(","):
                for rnd in range(a.warmup + a.runs):
                    order = list(cs.items())
                    random.shuffle(order)
                    for name, client in order:
                        try:
                            ms, error = sample(name, client, op, a, src, digest, expected_ls), None
                        except (RuntimeError, subprocess.TimeoutExpired) as e:
                            ms, error = None, public(str(e))[:400]
                            if client.get("cold"):
                                settle(a)
                        if rnd < a.warmup:
                            continue
                        rec = {"table": "cli", "op": op, "impl": name, "run": rnd - a.warmup + 1, **meta}
                        if error is not None:
                            out.write(json.dumps({**rec, "ok": False, "error": error}) + "\n")
                            continue
                        rec.update(ok=True, ms=round(ms, 2))
                        if op in ("push", "pull"):
                            rec["sizeMiB"] = a.size_mib
                            rec["mibPerS"] = round(a.size_mib / (ms / 1000.0), 1)
                        out.write(json.dumps(rec) + "\n")
                        out.flush()
                    print(f"{op} round {rnd + 1}/{a.warmup + a.runs}", file=sys.stderr)


if __name__ == "__main__":
    main()
