"""The normal cases, where the new program must match the original byte for byte."""

import itertools
import random

import sdcv
from words import LANGUAGES

EXACT_BATCH = 250
FUZZY_BATCH = 20
# Enough single-word reproductions to understand a bug without rerunning everything.
MAX_PINPOINTED = 25


def mixed_sample(lists, seed, count):
    rng = random.Random(seed)
    pool = list(dict.fromkeys(word for words in lists.values() for word in words))
    return rng.sample(pool, min(count, len(pool)))


def differences(original, candidate):
    fields = [name for name in ("stdout", "stderr") if getattr(original, name) != getattr(candidate, name)]
    if original.status != candidate.status:
        fields.append("exit")
    return fields


def run_both(programs, args):
    with sdcv.slot():
        original = sdcv.run(programs[0], args)
        candidate = sdcv.run(programs[1], args, timeout=sdcv.candidate_timeout(original))
    return original, candidate


class Comparison:
    """One word list with one set of options; knows how to narrow a mismatch to words."""

    def __init__(self, stage, label, words, fuzzy=False, dicts=None):
        self.stage, self.label, self.words = stage, label, words
        self.fuzzy, self.dicts = fuzzy, dicts

    def chunks(self):
        size = FUZZY_BATCH if self.fuzzy else EXACT_BATCH
        return [self.words[at:at + size] for at in range(0, len(self.words), size)]

    def run(self, programs, report):
        pinpointed = 0
        for words in self.chunks():
            args = sdcv.arguments(words, self.fuzzy, self.dicts)
            original, candidate = run_both(programs, args)
            report.count(self.stage, len(words), original, candidate)
            fields = differences(original, candidate)
            if not fields:
                continue
            found = 0
            if not candidate.timed_out:
                for word in words:
                    if pinpointed >= MAX_PINPOINTED:
                        break
                    single_args = sdcv.arguments([word], self.fuzzy, self.dicts)
                    single = run_both(programs, single_args)
                    single_fields = differences(*single)
                    if single_fields:
                        report.mismatch(self.stage, self.label, single_args, single_fields, *single)
                        pinpointed += 1
                        found += 1
            # The whole batch is kept too: it is the complete difference.
            report.mismatch(self.stage, self.label if found else f"{self.label}-batch",
                            args, fields, original, candidate)


def exact_stage(lists, dictionaries, seed):
    return [Comparison("exact", label, words) for label, words in lists.items()]


def fuzzy_stage(lists, dictionaries, seed):
    """Found words are cheap; every unfound one scans all indexes, so those are fewer."""
    rng = random.Random(seed)

    def some(label, count):
        return rng.sample(lists[label], min(count, len(lists[label])))

    jobs = [Comparison("fuzzy", label, some(label, 500), fuzzy=True)
            for label in lists if label.startswith(("headwords", "synonyms"))]
    jobs += [Comparison("fuzzy", label, some(label, count), fuzzy=True)
             for label, count in (("case", 100), ("inflected", 150), ("ends", 40), ("pages", 200),
                                  ("shared", 200), ("unusual", 80), ("missing", 24))]
    jobs += [Comparison("fuzzy", f"misspelled-{code}", some(f"misspelled-{code}", 30), fuzzy=True)
             for code in LANGUAGES]
    # Query syntax: glob over every index, forced fuzzy, and full text in one small dictionary.
    jobs.append(Comparison("fuzzy", "syntax", [b"hou?e", b"*ology", b"a*b?c", b"/house", b"/", b"\\*",
                                               b"what?", b"a\\", b"*", b"?"], fuzzy=True))
    jobs.append(Comparison("fuzzy", "full-text", [b"|house", b"|water book", b"|", b"|zzqx"], fuzzy=True,
                           dicts=[smallest(dictionaries).name]))
    # Misspellings within one dictionary, where the ten best matches differ from the global ten.
    for dictionary in dictionaries:
        words = [word for code in LANGUAGES for word in some(f"misspelled-{code}", 8)]
        jobs.append(Comparison("fuzzy", "misspelled-one-dictionary", words, fuzzy=True,
                               dicts=[dictionary.name]))
    return jobs


def smallest(dictionaries):
    return min(dictionaries, key=lambda d: len(d.headwords) + len(d.synonyms))


def selections(names):
    """-u lists: none, each alone, every order, unknown and repeated names."""
    orders = [list(order) for size in range(1, len(names) + 1)
              for order in itertools.permutations(names, size)]
    if len(names) > 3:
        orders = [[name] for name in names] + [names, names[::-1], names[1:] + names[:1]]
    unknown = "No Such Dictionary"
    return [None, *orders, [unknown], [names[0], unknown], [unknown, names[-1]],
            [names[0], names[0]], [""], [names[0].lower()]]


def select_stage(lists, dictionaries, seed):
    words = mixed_sample(lists, seed, 300) + lists["shared"][:100]
    scanned = mixed_sample({"misses": lists["missing"] + lists["misspelled-en"]}, seed, 3)
    jobs = []
    for dicts in selections([d.name for d in dictionaries]):
        label = "none" if dicts is None else "+".join(name.split()[0] if name else "empty" for name in dicts)
        jobs.append(Comparison("select", label, words, dicts=dicts))
        jobs.append(Comparison("select", label, words[:20] + scanned, fuzzy=True, dicts=dicts))
    return jobs


class Batching:
    """Many words per process must print what one process per word prints."""

    def __init__(self, words, fuzzy):
        self.words, self.fuzzy, self.label = words, fuzzy, "fuzzy" if fuzzy else "exact"

    def run(self, programs, report):
        for program in programs:
            args = sdcv.arguments(self.words, self.fuzzy)
            with sdcv.slot():
                batch = sdcv.run(program, args)
            singles = []
            for word in self.words:
                with sdcv.slot():
                    singles.append(sdcv.run(program, sdcv.arguments([word], self.fuzzy)))
            # Start-up messages come once per process, so only stdout and the exit status are joined.
            joined = sdcv.Result(
                b"".join(s.stdout for s in singles), batch.stderr,
                next((s.returncode for s in singles if s.returncode), 0), 0)
            report.count("batch", len(self.words), batch, *singles)
            fields = differences(joined, batch)
            if fields:
                report.mismatch("batch", f"{program.name}-{self.label}", args, fields, joined, batch,
                                names=("singles", "batched"))


def batch_stage(lists, dictionaries, seed):
    misses = lists["missing"][:5] + lists["misspelled-en"][:5] + lists["misspelled-ur"][:5]
    return [Batching(mixed_sample(lists, seed + 1, 300), fuzzy=False),
            Batching(mixed_sample(lists, seed + 2, 60) + misses, fuzzy=True)]


STAGES = {"exact": exact_stage, "fuzzy": fuzzy_stage, "select": select_stage, "batch": batch_stage}
