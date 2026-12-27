"""Measure recompiling and linking all Cargo integration tests with an already built application.

Run from the workspace to benchmark. Only test entry point mtimes change.
Keep one target directory per checkout. No cleaning or source edits are needed.
"""

import argparse
import json
import os
from pathlib import Path
import statistics
import subprocess
import time


def build(jobs):
    start = time.perf_counter()
    result = subprocess.run(
        [
            "cargo", "test", "--locked", "--offline", "--no-run", "-j", str(jobs),
            "--test", "*", "--timings", "--message-format=json",
        ],
        capture_output=True,
        encoding="utf-8",
        errors="replace",
    )
    seconds = time.perf_counter() - start
    tests = {}
    other = []
    for line in result.stdout.splitlines():
        event = json.loads(line)
        if event["reason"] == "compiler-message" and result.returncode:
            print(event["message"]["rendered"])
        if event["reason"] != "compiler-artifact":
            continue
        target = event["target"]
        if "test" in target["kind"] and event["executable"]:
            tests[target["name"]] = event
        elif not event["fresh"]:
            other.append(target["name"])
    if result.returncode:
        raise SystemExit(result.stderr)
    if "Blocking waiting for file lock" in result.stderr:
        raise SystemExit("Another Cargo process held a lock. Retry on an idle workspace.")
    if not tests:
        raise SystemExit("No integration binaries found")
    return tests, seconds, other


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("-j", "--jobs", type=int, default=4)
    parser.add_argument("--runs", type=int, default=3)
    args = parser.parse_args()
    if min(args.runs, args.jobs) < 1:
        parser.error("runs and jobs must be positive")
    subprocess.run(["rustc", "-Vv"], check=True)
    subprocess.run(["cargo", "-V"], check=True)
    initial, _, _ = build(args.jobs)
    roots = [Path(t["target"]["src_path"]) for t in initial.values()]
    if not all(p.is_file() and p.resolve().is_relative_to(Path("tests").resolve()) for p in roots):
        raise SystemExit("Run in the project root. Every test entry must be under tests/.")
    times = []
    for _ in range(args.runs):
        for root in roots:
            os.utime(root, None)
        tests, seconds, other = build(args.jobs)
        fresh = [name for name, t in tests.items() if t["fresh"]]
        if tests.keys() != initial.keys() or fresh or other:
            raise SystemExit(f"Unexpected build set. Fresh tests {fresh}, other builds {other}")
        size = sum(Path(t["executable"]).stat().st_size for t in tests.values())
        times.append(seconds)
        print(f"{len(tests)} targets, {size / 2**20:.2f} MiB, {seconds:.3f} s", flush=True)
    print(f"Median {statistics.median(times):.3f} s (-j {args.jobs})")


if __name__ == "__main__":
    main()
