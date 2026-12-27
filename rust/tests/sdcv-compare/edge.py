"""Kindle edge cases: record what the original does; the new program must not crash or hang.

Differences are listed for a person to judge and do not fail the run."""

import json
import os
import random
import shutil
import struct
import subprocess
import tempfile
import time
from dataclasses import dataclass
from pathlib import Path

import sdcv

EDGE = Path("/tmp/edge")
MODES = (("exact", False), ("fuzzy", True))
# StarDict's Cache header: text, then a magic number in the CPU's byte order.
OFT_HEADER = b"StarDict's Cache, Version: 0.2" + struct.pack("<I", 0x51A4D1C1)
BANGLA_BOOK, URDU_BOOK = "\u09ac\u0987", "\u06a9\u062a\u0627\u0628"
PROBES = [word.encode() for word in
          ("apple", "apples", "Apple", "word000", "word057", "word119", "appel", "zzzqx",
           BANGLA_BOOK, URDU_BOOK)]


# Synthetic dictionaries

def stardict_order(word):
    return word.lower(), word


def write_dictionary(folder, base, bookname, entries, synonyms):
    folder.mkdir(parents=True, exist_ok=True)
    words = sorted((word.encode() for word in entries), key=stardict_order)
    index, body = b"", b""
    for word in words:
        definition = f"<p>{entries[word.decode()]}</p>".encode()
        index += word + b"\0" + struct.pack(">II", len(body), len(definition))
        body += definition
    aliases = sorted(((alias.encode(), words.index(target.encode())) for alias, target in synonyms.items()),
                     key=lambda pair: stardict_order(pair[0]))
    (folder / f"{base}.idx").write_bytes(index)
    (folder / f"{base}.dict").write_bytes(body)
    (folder / f"{base}.syn").write_bytes(b"".join(a + b"\0" + struct.pack(">I", n) for a, n in aliases))
    (folder / f"{base}.ifo").write_text(
        f"StarDict's dict ifo file\nversion=3.0.0\nbookname={bookname}\nwordcount={len(words)}\n"
        f"synwordcount={len(aliases)}\nidxfilesize={len(index)}\nsametypesequence=h\n", "utf-8")


def plain_dictionaries(root, order=("one", "two")):
    entries = {f"word{n:03}": f"number {n}" for n in range(120)}
    entries |= {"apple": "a fruit", "book": "pages", BANGLA_BOOK: "book", URDU_BOOK: "book"}
    content = {
        "one": ("Synthetic One", entries, {"apples": "apple", "books": "book", "tome": "book"}),
        "two": ("Synthetic Two", {"apple": "a tree", "zebra": "an animal"}, {"apples": "apple"}),
    }
    for base in order:
        write_dictionary(root / base, base, *content[base])


@dataclass
class Fixtures:
    """Builds damaged dictionary folders; .oft files come from the original itself."""

    original: sdcv.Program
    real_smallest: Path

    def indexed(self, root):
        plain_dictionaries(root)
        with sdcv.slot():
            sdcv.run(self.original, sdcv.arguments([b"apple"], data_dir=str(root)))
        if not (root / "one" / "one.idx.oft").is_file():
            raise RuntimeError("the original did not write an .oft file")

    def cases(self):
        """name -> function(empty root) that fills it and returns the --data-dir."""
        yield "clean", self.make(lambda root: None)
        yield "no-oft", self.plain
        yield "apple-double", self.make(add_apple_double)
        yield "extra-res", self.make(add_res_folders)
        yield "oft-stale", self.make(lambda root: rewrite_oft(root, shifted_offsets, age=-1000))
        yield "oft-wrong-offsets", self.make(lambda root: rewrite_oft(root, shifted_offsets))
        yield "oft-truncated", self.make(lambda root: rewrite_oft(root, half))
        yield "oft-empty", self.make(lambda root: rewrite_oft(root, lambda data: b""))
        yield "oft-garbage", self.make(lambda root: rewrite_oft(root, garbage))
        yield "syn-oft-garbage", self.make(
            lambda root: (root / "one" / "one.syn.oft").write_bytes(garbage(bytes(64))))
        for suffix in ("idx", "dict", "ifo", "syn"):
            for damage, change in (("zeroed", zeroed), ("truncated", half)):
                yield f"{suffix}-{damage}", self.make(damage_file(suffix, change))
            yield f"{suffix}-missing", self.make(lambda root, s=suffix: (root / "one" / f"one.{s}").unlink())
        for damage, change in (("zeroed", zeroed), ("truncated", half)):
            yield f"idx-{damage}-no-oft", self.without_oft(damage_file("idx", change))
        for name, factor in (("too-high", 10), ("too-low", 0.5)):
            yield f"ifo-wordcount-{name}", self.make(lambda root, f=factor: scale_wordcount(root, f))
        yield "empty-folder", lambda root: str(root)
        yield "missing-folder", lambda root: str(root / "absent")
        yield "readonly", self.make(make_readonly)
        yield "readonly-no-oft", self.without_oft(make_readonly)
        yield "non-utf8-file-names", self.non_utf8_names
        yield "non-ascii-data-dir", self.non_ascii_dir
        # tmpfs lists files by creation order, as the Kindle's FAT partition roughly does.
        yield "listing-order-one-two", self.ordered(("one", "two"))
        yield "listing-order-two-one", self.ordered(("two", "one"))
        yield "real-copy-oft-truncated", self.real_copy

    def make(self, damage):
        def build(root):
            self.indexed(root)
            damage(root)
            return str(root)
        return build

    def plain(self, root):
        plain_dictionaries(root)
        return str(root)

    def without_oft(self, damage):
        def build(root):
            plain_dictionaries(root)
            damage(root)
            return str(root)
        return build

    def ordered(self, order):
        def build(root):
            plain_dictionaries(root, order)
            return str(root)
        return build

    def non_utf8_names(self, root):
        plain_dictionaries(root)
        for path in (root / "one").iterdir():
            os.rename(path, os.fsencode(root / "one") + b"/n\xff" + os.fsencode(path.suffix))
        os.rename(root / "one", os.fsencode(root) + b"/bad\xfe")
        return str(root)

    def non_ascii_dir(self, root):
        plain_dictionaries(root / BANGLA_BOOK)
        return str(root / BANGLA_BOOK)

    def real_copy(self, root):
        shutil.copytree(self.real_smallest, root / "real")
        for oft in root.rglob("*.idx.oft"):
            oft.chmod(0o644)
            oft.write_bytes(half(oft.read_bytes()))
        return str(root)


def add_apple_double(root):
    """The metadata macOS leaves on a FAT volume."""
    header = b"\x00\x05\x16\x07\x00\x02\x00\x00Mac OS X        " + bytes(58)
    for folder in (root, root / "one", root / "two"):
        for name in ("one.ifo", "one.idx", "one.idx.oft", "one.dict", "one.syn", "res"):
            (folder / f"._{name}").write_bytes(header)
        (folder / ".DS_Store").write_bytes(b"\x00\x00\x00\x01Bud1" + bytes(100))


def add_res_folders(root):
    for folder in (root / "res", root / "one" / "res", root / "one" / "res" / "res"):
        folder.mkdir()
        (folder / "style.css").write_text("p { margin: 0 }\n")
        (folder / "image.gif").write_bytes(b"GIF89a" + bytes(20))


def half(data):
    return data[:len(data) // 2]


def zeroed(data):
    return bytes(len(data))


def garbage(data):
    return random.Random(1).randbytes(max(len(data), 16))


def shifted_offsets(data):
    offsets = data[len(OFT_HEADER):]
    moved = [value + 3 for (value,) in struct.iter_unpack("<I", offsets)]
    return OFT_HEADER + struct.pack(f"<{len(moved)}I", *moved)


def rewrite_oft(root, change, age=10):
    """sdcv trusts an .oft only if it is not older than its .idx."""
    path = root / "one" / "one.idx.oft"
    path.write_bytes(change(path.read_bytes()))
    stamp = (root / "one" / "one.idx").stat().st_mtime + age
    os.utime(path, (stamp, stamp))


def damage_file(suffix, change):
    def damage(root):
        path = root / "one" / f"one.{suffix}"
        path.write_bytes(change(path.read_bytes()))
    return damage


def scale_wordcount(root, factor):
    path = root / "one" / "one.ifo"
    lines = [f"wordcount={int(int(line.split('=')[1]) * factor)}" if line.startswith("wordcount=") else line
             for line in path.read_text("utf-8").splitlines()]
    path.write_text("\n".join(lines) + "\n", "utf-8")


def make_readonly(root):
    for folder, _, _ in os.walk(root):
        os.chmod(folder, 0o555)


def make_writable(root):
    for folder, _, _ in os.walk(root):
        os.chmod(folder, 0o755)


def remove_tree(root):
    if root.exists():
        make_writable(root)
        shutil.rmtree(root)


def files_in(folder):
    return {os.fsencode(os.path.relpath(os.path.join(parent, name), folder)).decode("utf-8", "backslashreplace")
            for parent, _, names in os.walk(folder) for name in names}


# Outcomes

@dataclass
class Outcome:
    result: sdcv.Result
    written: list

    def describe(self):
        text = self.result.status
        if self.result.stdout:
            text += f"; {describe_stdout(self.result.stdout)}"
        if self.result.stderr:
            lines = self.result.stderr.decode("utf-8", "backslashreplace").splitlines()
            unique = list(dict.fromkeys(lines))
            text += "; stderr: " + " / ".join(line[:100] for line in unique[:3])
            if len(unique) > 3:
                text += f" (+{len(unique) - 3} more)"
        if self.written:
            text += "; wrote " + ", ".join(self.written)
        return text


def describe_stdout(stdout):
    counts = []
    for line in stdout.split(b"\n")[:-1]:
        try:
            counts.append(len(json.loads(line)))
        except ValueError:
            return f"stdout {len(stdout)} bytes, not the expected JSON lines"
    return "results per word " + ",".join(map(str, counts))


class Case:
    """One situation; subclasses say how to run a program in it."""

    def __init__(self, name, mode):
        self.name, self.mode = name, mode

    def run(self, programs, report):
        original = self.outcome(programs[0], None)
        candidate = self.outcome(programs[1], original)
        report.count("edge", 1, original.result, candidate.result)
        differs = [field for field, same in (
            ("exit", original.result.status == candidate.result.status),
            ("stdout", original.result.stdout == candidate.result.stdout),
            ("stderr", original.result.stderr == candidate.result.stderr),
            ("written files", original.written == candidate.written)) if not same]
        problem = self.problem(original, candidate)
        if problem:
            report.mismatch("edge", f"{self.name}-{self.mode}", self.args, [problem],
                            original.result, candidate.result)
        elif differs:
            folder = report.out / "edge" / f"{self.name}-{self.mode}"
            folder.mkdir(parents=True)
            for name, outcome in (("original", original), ("candidate", candidate)):
                (folder / f"{name}.stdout").write_bytes(outcome.result.stdout)
                (folder / f"{name}.stderr").write_bytes(outcome.result.stderr)
        report.edge.append((self.name, self.mode, original, candidate, differs, problem))

    def problem(self, original, candidate):
        if candidate.result.crashed:
            return f"the new program: {candidate.result.status}"
        return None


class FolderCase(Case):
    def __init__(self, name, mode, fuzzy, build, readonly_home=False):
        super().__init__(name, mode)
        self.fuzzy, self.build, self.readonly_home = fuzzy, build, readonly_home

    def outcome(self, program, reference):
        # Both programs get the same path, so that messages naming it can match.
        root = EDGE / f"{self.name}-{self.mode}"
        remove_tree(root)
        root.mkdir(parents=True)
        data_dir = self.build(root)
        before = files_in(root)
        self.args = sdcv.arguments(PROBES, self.fuzzy, data_dir=data_dir)
        with sdcv.slot(), sdcv.fresh_home() as home:
            if self.readonly_home:
                make_readonly(home)
            timeout = sdcv.candidate_timeout(reference.result) if reference else 120
            result = sdcv.run(program, self.args, timeout, home)
            written = sorted(files_in(root) - before) + sorted(f"HOME/{f}" for f in files_in(home))
            make_writable(home)
        remove_tree(root)
        return Outcome(result, written)


class ArgumentCase(Case):
    """Unusual selections and names against the real dictionaries."""

    def __init__(self, name, mode, fuzzy, words, dicts=None):
        super().__init__(name, mode)
        self.args = sdcv.arguments(words, fuzzy, dicts)

    def outcome(self, program, reference):
        with sdcv.slot():
            timeout = sdcv.candidate_timeout(reference.result) if reference else 300
            return Outcome(sdcv.run(program, self.args, timeout), [])


class ClosedOutputCase(Case):
    """KOReader closes the pipe when a lookup is cancelled: end promptly and quietly."""

    def __init__(self, name, mode, fuzzy, words, read, ignore_sigpipe):
        super().__init__(name, mode)
        self.args = sdcv.arguments(words, fuzzy)
        self.read, self.ignore_sigpipe = read, ignore_sigpipe

    def outcome(self, program, reference):
        with sdcv.slot(), sdcv.fresh_home() as home, tempfile.TemporaryFile() as errors:
            timeout = max(30, 5 * reference.result.seconds) if reference else 300
            start = time.perf_counter()
            process = subprocess.Popen(
                [*program.command, *self.args], cwd=program.folder, env=sdcv.environment(home),
                stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=errors,
                start_new_session=True,
                # Python ignores SIGPIPE; restoring it gives the child the default.
                restore_signals=not self.ignore_sigpipe)
            process.stdout.read(self.read)
            process.stdout.close()
            timed_out = False
            try:
                process.wait(timeout)
            except subprocess.TimeoutExpired:
                sdcv.kill_group(process)
                process.wait()
                timed_out = True
            errors.seek(0)
            result = sdcv.Result(b"", errors.read(), process.returncode,
                                 time.perf_counter() - start, timed_out)
        return Outcome(result, [])

    def problem(self, original, candidate):
        noisy = candidate.result.stderr and not original.result.stderr
        return super().problem(original, candidate) or (noisy and "the new program is not quiet") or None


def argument_cases(lists, seed):
    rng = random.Random(seed)
    bangla = BANGLA_BOOK.encode()
    words = {
        "empty-word": [b""],
        "empty-word-in-batch": [b"house", b"", b"water"],
        "leading-dash": [b"-a", b"--help", b"-u"],
        "very-long-latin": [b"a" * 100_000],
        "very-long-bengali": [bangla * 10_000],
        "very-long-sentence": [b"the quick brown fox " * 2_000],
        "invalid-utf8-lone-bytes": [b"\xff\xfe"],
        "invalid-utf8-cut-off": [b"hous\xc3", bangla[:-1]],
        "invalid-utf8-overlong": [b"\xc0\xafa"],
        "invalid-utf8-surrogate": [b"\xed\xa0\x80"],
        "zero-width-only": ["\u200d\u200c".encode()],
        "combining-only": ["\u0301\u09cd".encode()],
        "newline-and-controls": [b"a\nb\tc\r\x01\x1b"],
        "punctuation": [b"*", b"?", b"/", b"|", b"\\"],
    }
    for name, selection in words.items():
        for mode, fuzzy in MODES:
            yield ArgumentCase(name, mode, fuzzy, selection)
    for name, dicts in (("dict-name-non-ascii", [BANGLA_BOOK]), ("dict-name-invalid-utf8", [b"\xff"])):
        yield ArgumentCase(name, "exact", False, [b"house"], dicts)

    many = rng.sample(lists["headwords-en"], min(600, len(lists["headwords-en"])))
    closed = (("exact", False, many, 0), ("exact-after-100-bytes", False, many, 100),
              ("fuzzy", True, lists["misspelled-en"][:5], 0))
    for label, fuzzy, selection, read in closed:
        for ignore in (False, True):
            sigpipe = "ignored" if ignore else "default"
            yield ClosedOutputCase(f"stdout-closed-sigpipe-{sigpipe}", label, fuzzy, selection, read, ignore)


def smallest_real_folder():
    folders = {ifo.parent for ifo in Path("/dicts").rglob("*.ifo") if not ifo.name.startswith("._")}
    return min(folders, key=lambda folder: sum(p.stat().st_size for p in folder.rglob("*") if p.is_file()))


def edge_stage(pool, programs, lists, report, seed):
    report.edge = []
    fixtures = Fixtures(programs[0], smallest_real_folder())
    cases = [FolderCase(name, mode, fuzzy, build)
             for name, build in fixtures.cases() for mode, fuzzy in MODES]
    # Nowhere at all to write the .oft.
    cases += [FolderCase("readonly-no-oft-readonly-home", mode, fuzzy, fixtures.without_oft(make_readonly),
                         readonly_home=True) for mode, fuzzy in MODES]
    cases += argument_cases(lists, seed)
    return [pool.submit(case.run, programs, report) for case in cases]


def write_report(report):
    lines = ["# Edge cases", "",
             "A difference here is for a person to judge. A crash or hang of the new program fails the run.", ""]
    for name, mode, original, candidate, differs, problem in sorted(report.edge, key=lambda e: e[:2]):
        lines.append(f"## {name} ({mode})")
        lines.append(f"- original: {original.describe()}")
        if problem:
            lines.append(f"- new: {candidate.describe()}")
            lines.append(f"- **FAIL**: {problem}")
        elif differs:
            crashes = " (the original itself crashes)" if original.result.crashed else ""
            lines.append(f"- new: {candidate.describe()}")
            lines.append(f"- **differs** in {', '.join(differs)}{crashes}")
        else:
            lines.append("- new: same")
        lines.append("")
    (report.out / "edge.md").write_text("\n".join(lines), "utf-8", "backslashreplace")
    different = sum(1 for entry in report.edge if entry[4] and not entry[5])
    report.notes.append(f"edge cases that differ and need a person's judgement: {different} (edge.md)")
