#!/usr/bin/env python3
"""Compare a new sdcv with the original one, inside a throwaway Docker container."""

import argparse
import os
import shutil
import signal
import subprocess
import sys
import tempfile
import uuid
from pathlib import Path

HERE = Path(__file__).resolve().parent
IMAGE = "sdcv-compare-env"
# Shared by all invocations, so that parallel ones do not overload the machine.
SLOTS_VOLUME = "sdcv-compare-slots"
STAGES = ("exact", "fuzzy", "select", "batch", "edge", "perf")


def parse_arguments():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("original", type=Path, help="the sdcv KOReader ships; its libs/ folder is used")
    parser.add_argument("candidate", type=Path, help="the new sdcv")
    parser.add_argument("dicts", type=Path, help="dictionary folder (data/dict), never modified")
    parser.add_argument("out", type=Path, help="new or empty folder for the results")
    parser.add_argument("--stages", default=",".join(STAGES), help="comma separated, default: %(default)s")
    parser.add_argument("--jobs", type=int, help="parallel sdcv processes, default: the VM's CPU count")
    parser.add_argument("--seed", type=int, default=1, help="word list seed, default: %(default)s")
    parser.add_argument("--scale", type=float, default=1.0, help="multiplies the word list sizes")
    parser.add_argument("--repeats", type=int, default=7, help="perf runs per scenario, default: %(default)s")
    arguments = parser.parse_args()
    unknown = set(arguments.stages.split(",")) - set(STAGES)
    if unknown:
        parser.error(f"unknown stages: {', '.join(sorted(unknown))}")
    for path in (arguments.original, arguments.candidate):
        if not path.is_file():
            parser.error(f"not a file: {path}")
    if not arguments.dicts.is_dir():
        parser.error(f"not a folder: {arguments.dicts}")
    if arguments.out.exists() and (not arguments.out.is_dir() or any(arguments.out.iterdir())):
        parser.error(f"output folder is not empty: {arguments.out}")
    return arguments


def docker(*args, check=True, **options):
    return subprocess.run(["docker", *args], check=check, **options)


def stage_programs(arguments, work):
    """Lay both programs out like a KOReader folder: ./sdcv, ./libs and ./data/dict."""
    libs = arguments.original.resolve().parent / "libs"
    for name, binary in (("original", arguments.original), ("candidate", arguments.candidate)):
        home = work / name
        (home / "data").mkdir(parents=True)
        (home / "data" / "dict").symlink_to("/dicts")
        shutil.copyfile(binary, home / "sdcv")
        if libs.is_dir():
            shutil.copytree(libs, home / "libs", symlinks=True)
    shutil.copytree(HERE, work / "harness", ignore=shutil.ignore_patterns("__pycache__"))
    (work / "out").mkdir()
    # The container user is not the owner of the copied files.
    for folder, _, files in os.walk(work):
        os.chmod(folder, 0o755)
        for file in files:
            path = os.path.join(folder, file)
            if not os.path.islink(path):
                os.chmod(path, 0o755)
    os.chmod(work / "out", 0o777)


def main():
    arguments = parse_arguments()
    # A kill or `timeout` must still remove the container and its volume.
    signal.signal(signal.SIGTERM, lambda number, _: sys.exit(128 + number))
    run_id = f"sdcv-compare-{uuid.uuid4().hex[:8]}"
    docker("build", "--quiet", "--tag", IMAGE, str(HERE), stdout=subprocess.DEVNULL)
    try:
        docker("volume", "create", run_id, stdout=subprocess.DEVNULL)
        mounts = ["--volume", f"{run_id}:/dicts", "--volume", f"{SLOTS_VOLUME}:/slots"]
        docker("create", "--name", f"{run_id}-copy", *mounts, IMAGE, stdout=subprocess.DEVNULL)
        docker("cp", "--quiet", f"{arguments.dicts.resolve()}/.", f"{run_id}-copy:/dicts")
        docker("run", "--rm", "--network", "none", *mounts, IMAGE,
               "sh", "-c", "chmod -R a+rX /dicts && chmod 777 /slots")

        inside = ["python3", "-B", "/work/harness/inside.py",
                  "--stages", arguments.stages, "--seed", str(arguments.seed),
                  "--scale", str(arguments.scale), "--repeats", str(arguments.repeats)]
        if arguments.jobs:
            inside += ["--jobs", str(arguments.jobs)]
        docker("create", "--name", run_id, "--init", "--network", "none", "--user", "1000:1000",
               "--tmpfs", "/tmp:exec,mode=1777",
               "--volume", f"{run_id}:/dicts:ro", "--volume", f"{SLOTS_VOLUME}:/slots",
               IMAGE, *inside, stdout=subprocess.DEVNULL)
        with tempfile.TemporaryDirectory() as work:
            stage_programs(arguments, Path(work))
            docker("cp", "--quiet", f"{work}/.", f"{run_id}:/work")
        status = docker("start", "--attach", run_id, check=False).returncode
        arguments.out.mkdir(parents=True, exist_ok=True)
        docker("cp", "--quiet", f"{run_id}:/work/out/.", str(arguments.out))
        return status
    finally:
        quiet = {"check": False, "stdout": subprocess.DEVNULL, "stderr": subprocess.DEVNULL}
        docker("rm", "--force", run_id, f"{run_id}-copy", **quiet)
        docker("volume", "rm", run_id, **quiet)


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (subprocess.CalledProcessError, OSError) as error:
        print(f"harness error: {error}", file=sys.stderr)
        sys.exit(2)
