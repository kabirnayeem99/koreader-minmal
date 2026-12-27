"""Wall time and peak memory, one process at a time, medians of repeated cold starts."""

import statistics
import tempfile

import sdcv


def scenarios(lists):
    def first(label, count=1):
        return lists[label][:count]

    result = [("start only (--version)", ["--version"])]
    for name, label in (("en", "headwords-en"), ("bn", "headwords-bn"), ("ur", "headwords-ur")):
        result.append((f"exact, one {name} word", sdcv.arguments(first(label))))
    result.append(("exact, 200 words", sdcv.arguments(first("synonyms-en", 200))))
    result.append(("fuzzy, one found word", sdcv.arguments(first("headwords-en"), fuzzy=True)))
    for code in ("en", "bn", "ur"):
        words = first(f"misspelled-{code}")
        result.append((f"fuzzy, one misspelled {code} word", sdcv.arguments(words, fuzzy=True)))
    result.append(("fuzzy, 10 misspelled words", sdcv.arguments(first("misspelled-en", 10), fuzzy=True)))
    return result


def measure(program, args):
    """Peak memory comes from GNU time: a child of Python would inherit Python's own peak."""
    with tempfile.NamedTemporaryFile("r") as peak:
        result = sdcv.run(program, args, prefix=("/usr/bin/time", "-f", "%M", "-o", peak.name))
        lines = peak.read().split()
    return result.seconds, int(lines[-1]) / 1024


def perf_stage(programs, lists, repeats, report):
    lines = [f"medians of {repeats} runs under qemu-arm: compare the two, not with a Kindle",
             "each run is a new process; the file cache stays warm", "",
             f"{'scenario':36}" + "".join(f"{p.name + ' s':>13}{p.name + ' MB':>13}" for p in programs)]
    with sdcv.whole_machine():
        for name, args in scenarios(lists):
            samples = {program.name: [] for program in programs}
            for number in range(repeats):
                # Alternate who goes first, so that drift affects both alike.
                for program in programs if number % 2 == 0 else programs[::-1]:
                    samples[program.name].append(measure(program, args))
            line = f"{name:36}"
            for program in programs:
                seconds, peaks = zip(*samples[program.name])
                line += f"{statistics.median(seconds):13.3f}{statistics.median(peaks):13.1f}"
            lines.append(line)
            report.count("perf", 1)
    (report.out / "perf.txt").write_text("\n".join(lines) + "\n")
