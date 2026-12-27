"""Run one of the two sdcv programs the way KOReader does on a Kindle."""

import contextlib
import fcntl
import os
import resource
import signal
import subprocess
import tempfile
import time
from dataclasses import dataclass
from pathlib import Path

WORK = Path("/work")
SLOTS = Path("/slots")
DATA_DIR = "data/dict"  # what koreader.sh exports as STARDICT_DATA_DIR
# A Rust panic exits 101; a shell wrapper reports SIGABRT and SIGSEGV as 134 and 139.
CRASH_CODES = (101, 134, 139)

# Core dumps of a crashing program would only fill the disk.
resource.setrlimit(resource.RLIMIT_CORE, (0, 0))


class Program:
    def __init__(self, name):
        self.name = name
        self.folder = WORK / name
        with open(self.folder / "sdcv", "rb") as file:
            header = file.read(20)
        # 40 is EM_ARM; anything else (a script, a native build) is started directly.
        is_arm = header[:4] == b"\x7fELF" and header[18:20] == b"\x28\x00"
        self.command = ["qemu-arm", "-0", "./sdcv", "./sdcv"] if is_arm else ["./sdcv"]


@dataclass
class Result:
    stdout: bytes
    stderr: bytes
    returncode: int
    seconds: float
    timed_out: bool = False

    @property
    def status(self):
        if self.timed_out:
            return "hang"
        if self.returncode < 0:
            return f"killed by {signal.Signals(-self.returncode).name}"
        return f"exit {self.returncode}"

    @property
    def crashed(self):
        killed = self.returncode < 0 and self.returncode != -signal.SIGPIPE
        return (self.timed_out or killed or self.returncode in CRASH_CODES
                or b"panicked at" in self.stderr)


def arguments(words, fuzzy=False, dicts=None, data_dir=DATA_DIR):
    """The argument list of ReaderDictionary:rawSdcv, in its order."""
    args = ["--utf8-input", "--utf8-output", "--json-output", "--non-interactive",
            "--data-dir", data_dir]
    if not fuzzy:
        args.append("--exact-search")
    for name in dicts or ():
        args += ["-u", name]
    return args + ["--", *words]


def environment(home):
    return {"PATH": "/usr/bin:/bin", "HOME": str(home),
            "LC_ALL": "en_US.UTF-8", "STARDICT_DATA_DIR": DATA_DIR}


@contextlib.contextmanager
def fresh_home():
    """An empty HOME per process, so nothing sdcv caches survives into the next run."""
    with tempfile.TemporaryDirectory(prefix="home-") as home:
        os.makedirs(os.path.join(home, ".local", "share"))
        yield Path(home)


def kill_group(process):
    with contextlib.suppress(ProcessLookupError):
        os.killpg(process.pid, signal.SIGKILL)


def run(program, args, timeout=900, home=None, prefix=()):
    with contextlib.nullcontext(home) if home else fresh_home() as home:
        start = time.perf_counter()
        process = subprocess.Popen(
            [*prefix, *program.command, *args], cwd=program.folder, env=environment(home),
            stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
            start_new_session=True)
        try:
            stdout, stderr = process.communicate(timeout=timeout)
            timed_out = False
        except subprocess.TimeoutExpired:
            kill_group(process)
            stdout, stderr = process.communicate()
            timed_out = True
        return Result(stdout, stderr, process.returncode, time.perf_counter() - start, timed_out)


def candidate_timeout(original_result):
    """Generous against emulation jitter, short enough to notice a hang."""
    return max(60, 10 * original_result.seconds)


@contextlib.contextmanager
def locked(path):
    with open(path, "a") as file:
        fcntl.flock(file, fcntl.LOCK_EX)
        yield file


def try_lock(path):
    file = open(path, "a")
    try:
        fcntl.flock(file, fcntl.LOCK_EX | fcntl.LOCK_NB)
    except BlockingIOError:
        file.close()
        return None
    return file


@contextlib.contextmanager
def slot():
    """One of the machine-wide CPU slots, shared with other harness containers."""
    held = None
    with locked(SLOTS / "gate"):
        while not held:
            for number in range(os.cpu_count()):
                held = try_lock(SLOTS / f"slot-{number}")
                if held:
                    break
            else:
                time.sleep(0.05)
    with held:
        yield


@contextlib.contextmanager
def whole_machine():
    """All slots at once, so that timings are not disturbed."""
    with locked(SLOTS / "gate"):
        files = [open(SLOTS / f"slot-{number}", "a") for number in range(os.cpu_count())]
        for file in files:
            fcntl.flock(file, fcntl.LOCK_EX)
    try:
        yield
    finally:
        for file in files:
            file.close()
