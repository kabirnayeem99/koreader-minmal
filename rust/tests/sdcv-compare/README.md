# sdcv-compare

Checks that a new `sdcv` behaves exactly like the ARM `sdcv` KOReader ships on a Kindle: same
stdout byte for byte, same exit code, same stderr, for the arguments and environment KOReader uses.

Needs Python 3 and a running Docker (`colima start`). Both programs run under `qemu-arm` in a
Debian arm64 container, so timings are only meaningful relative to each other.

## Commands

The original must have its `libs/` folder beside it. `OUT` must be new or empty. The dictionaries
are copied to a Docker volume and mounted read-only.

```sh
# Everything
./compare.py path/to/koreader/sdcv path/to/new/sdcv path/to/koreader/data/dict OUT

# Single stages (comma separated): exact, fuzzy, select, batch, edge, perf
./compare.py ORIGINAL NEW DICTS OUT --stages exact,select

# Quicker, smaller word lists; other words
./compare.py ORIGINAL NEW DICTS OUT --scale 0.1 --seed 7

# Prove the harness: passes on itself, fails on deliberately wrong programs
./selftest.sh ORIGINAL DICTS OUT
```

A full run took under 11 minutes on an Apple M4 with a 2 CPU VM, mostly fuzzy scans; `exact` alone
compares some 18,000 words in a couple of minutes including setup.

Exit status: 0 everything matches, 1 a mismatch in a normal case or a crash or hang of the new
program, 2 the harness itself could not run.

Several invocations may run at once: they share CPU slots, and `perf` waits for the whole machine.

## Results in OUT

- `summary.txt`: counts per stage, and what the original did on the read-only dictionaries
- `diffs/index.txt`, `diffs/<stage>/*`: arguments, both outputs and exit statuses of each mismatch.
  A batch mismatch is also narrowed to single words (25 per word list)
- `edge.md`, `edge/`: what the original does with damaged folders, strange selections and a closed
  stdout. Differences there are for a person to judge and do not fail the run
- `perf.txt`: median wall time and peak memory (including qemu) of new processes

## Stages

| Stage  | Compares |
|--------|----------|
| exact  | `--exact-search` over headwords, synonyms, index page boundaries, case, inflections, misses |
| fuzzy  | without `--exact-search`, plus misspellings and query syntax (`*`, `?`, `/`, `\|`) |
| select | `-u` none, one, every order, unknown, repeated |
| batch  | many words per process against one process per word, for each program |
| edge   | Kindle situations; see `edge.py` |
| perf   | time and memory |

Word lists are generated from the dictionaries at run time. Do not commit them or any output: both
contain dictionary text.

The order of dictionaries without `-u` is the file system's listing order. The dictionaries here sit
on ext4, not the Kindle's FAT; the `listing-order` edge cases cover creation order on tmpfs.

## Cleaning up

```sh
docker image rm sdcv-compare-env debian:bookworm-slim
docker volume rm sdcv-compare-slots
# only after a run was killed with SIGKILL:
docker ps -a --filter name=sdcv-compare- ; docker volume ls --filter name=sdcv-compare-
```
