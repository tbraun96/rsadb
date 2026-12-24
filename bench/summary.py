#!/usr/bin/env python3
"""Writes the results table of docs/BENCHMARKS.md from the JSON Lines bench/run.py recorded.

Usage: bench/summary.py RESULTS.jsonl docs/BENCHMARKS.md          (rewrite the table)
       bench/summary.py RESULTS.jsonl docs/BENCHMARKS.md --check  (exit 1 if it differs)
The table sits between the BEGIN and END markers; nothing else in the file is touched.
"""
import json
import statistics
import sys

BEGIN = "<!-- BEGIN bench/summary.py -->"
END = "<!-- END bench/summary.py -->"
OPS = [("shell", "`shell echo`"), ("ls", "`ls /system/bin`"), ("push", "push 32 MiB"), ("pull", "pull 32 MiB")]
IMPLS = [
    ("rsadb-tcp", "rsadb, direct TCP"),
    ("rsadb-server", "rsadb `--server`"),
    ("adb-warm", "adb, server running"),
    ("adb-cold", "adb, no server yet"),
    ("adb_client-tcp", "adb_client CLI, direct TCP"),
]


def table(records):
    cell = {}
    for op, _ in OPS:
        for impl, _ in IMPLS:
            rows = [r for r in records if r["op"] == op and r["impl"] == impl]
            ok = [r["ms"] for r in rows if r["ok"]]
            if not rows:
                cell[op, impl] = "not run"
            elif len(ok) < len(rows):
                cell[op, impl] = f"fails ({len(rows) - len(ok)} of {len(rows)})"
            else:
                cell[op, impl] = f"{statistics.median(ok):.1f}"
    head = "| Client | " + " | ".join(label for _, label in OPS) + " |"
    rule = "|---|" + "---:|" * len(OPS)
    body = ["| " + label + " | " + " | ".join(cell[op, impl] for op, _ in OPS) + " |" for impl, label in IMPLS]
    r = records[0]
    runs = len([x for x in records if x["op"] == "shell" and x["impl"] == "rsadb-tcp"])
    notes = (
        f"Median wall time per command in milliseconds, {runs} runs each, lower is better. "
        f"{r['rsadbVersion']} at `{r['rsadbCommit']}`, Google adb {r['adbVersion'].removeprefix('Version ')}, "
        f"{r['adbClientVersion']}; {r['device']} emulator on {r['host']}."
    )
    return "\n".join([head, rule, *body, "", notes])


def main():
    if len(sys.argv) not in (3, 4) or (len(sys.argv) == 4 and sys.argv[3] != "--check"):
        raise SystemExit(__doc__)
    results, doc = sys.argv[1], sys.argv[2]
    with open(results) as f:
        records = [json.loads(line) for line in f if line.strip()]
    with open(doc) as f:
        text = f.read()
    start, end = text.index(BEGIN) + len(BEGIN), text.index(END)
    new = text[:start] + "\n" + table(records) + "\n" + text[end:]
    if len(sys.argv) == 4:
        if new != text:
            raise SystemExit(f"{doc}: the table differs from {results}; run bench/summary.py {results} {doc}")
        return
    with open(doc, "w") as f:
        f.write(new)


if __name__ == "__main__":
    main()
