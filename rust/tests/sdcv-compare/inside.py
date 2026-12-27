"""Runs in the container: generate words, run the stages, write the results."""

import argparse
import collections
import json
import os
import shlex
import sys
import threading
import traceback
from concurrent.futures import ThreadPoolExecutor

import edge
import perf
import sdcv
import stages
import words


class Report:
    def __init__(self, out):
        self.out = out
        self.cases = collections.Counter()
        self.failures = collections.Counter()
        self.seconds = collections.Counter()
        self.notes = []
        self.lock = threading.Lock()

    def count(self, stage, number, *results):
        with self.lock:
            self.cases[stage] += number
            self.seconds[stage] += sum(result.seconds for result in results)

    def mismatch(self, stage, label, args, fields, expected, actual, names=("original", "candidate")):
        with self.lock:
            self.failures[stage] += 1
            folder = self.out / "diffs" / stage / f"{self.failures[stage]:05}-{label.replace('/', '_')}"
        folder.mkdir(parents=True)
        (folder / "args").write_bytes(
            b" ".join(shlex.quote(os.fsdecode(a)).encode("utf-8", "surrogateescape") for a in args) + b"\n")
        status = [f"differs in: {', '.join(fields)}"]
        for name, result in zip(names, (expected, actual)):
            status.append(f"{name}: {result.status}")
            (folder / f"{name}.stdout").write_bytes(result.stdout)
            (folder / f"{name}.stderr").write_bytes(result.stderr)
        (folder / "status").write_text("\n".join(status) + "\n")
        with self.lock, open(self.out / "diffs" / "index.txt", "a") as index:
            index.write(f"{folder.relative_to(self.out)}: {', '.join(fields)}\n")


def preflight(programs, report):
    """What the original does on the real, read-only dictionaries."""
    with sdcv.slot(), sdcv.fresh_home() as home:
        result = sdcv.run(programs[0], sdcv.arguments([b"a"]), home=home)
        written = sorted(str(p.relative_to(home)) for p in home.rglob("*"))
    if result.crashed or result.returncode not in (0, 2):
        raise RuntimeError(f"the original does not run: {result.status} {result.stderr!r}")
    report.notes.append(f"original on read-only dictionaries: {result.status}, "
                        f"stderr {result.stderr!r}, created in HOME: {written}")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--stages", required=True)
    parser.add_argument("--jobs", type=int, default=os.cpu_count())
    parser.add_argument("--seed", type=int, required=True)
    parser.add_argument("--scale", type=float, required=True)
    parser.add_argument("--repeats", type=int, required=True)
    options = parser.parse_args()
    chosen = options.stages.split(",")

    report = Report(sdcv.WORK / "out")
    programs = (sdcv.Program("original"), sdcv.Program("candidate"))
    preflight(programs, report)
    dictionaries = words.read_dictionaries("/dicts")
    if not dictionaries:
        raise RuntimeError("no dictionaries found in the dictionary folder")
    lists = words.generate(dictionaries, options.seed, options.scale)

    jobs = [job for name in chosen if name in stages.STAGES
            for job in stages.STAGES[name](lists, dictionaries, options.seed)]
    with ThreadPoolExecutor(options.jobs) as pool:
        pending = [pool.submit(job.run, programs, report) for job in jobs]
        if "edge" in chosen:
            pending += edge.edge_stage(pool, programs, lists, report, options.seed)
        for future in pending:
            future.result()
    if "edge" in chosen:
        edge.write_report(report)
    if "perf" in chosen:
        perf.perf_stage(programs, lists, options.repeats, report)

    lines = [f"seed {options.seed}, scale {options.scale}, run under qemu-arm (emulation)",
             "dictionaries: " + json.dumps({d.name: [len(d.headwords), len(d.synonyms)]
                                            for d in dictionaries}, ensure_ascii=False),
             *report.notes]
    for name in chosen:
        unit = {"edge": "runs", "perf": "scenarios"}.get(name, "words")
        lines.append(f"{name:7} {report.cases[name]:7} {unit:9} {report.failures[name]} failures"
                     + (f"  ({report.seconds[name]:.0f} s in sdcv)" if name in report.seconds else ""))
    failed = sum(report.failures.values())
    lines.append("FAIL" if failed else "PASS")
    summary = "\n".join(lines) + "\n"
    (report.out / "summary.txt").write_text(summary)
    print(summary, end="")
    if "perf" in chosen:
        print((report.out / "perf.txt").read_text(), end="")
    return 1 if failed else 0


if __name__ == "__main__":
    try:
        sys.exit(main())
    except Exception:
        # Exit 2 keeps a broken harness apart from a real mismatch.
        traceback.print_exc()
        sys.exit(2)
