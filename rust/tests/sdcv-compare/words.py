"""Word lists drawn from the dictionaries' own indexes, reproducible from a seed."""

import random
import re
from dataclasses import dataclass
from pathlib import Path

PAGE = 32  # entries per page of sdcv's .oft index
LANGUAGES = ("en", "bn", "ur")
# Characters sdcv reads as query syntax: fuzzy, full text, glob and escape.
SYNTAX = re.compile(rb"^[/|]|[*?\\]")
# UTF-8 byte patterns: millions of words are classified, too many to decode each.
BENGALI = re.compile(rb"\xe0[\xa6\xa7]")  # U+0980-U+09FF
ARABIC = re.compile(rb"[\xd8-\xdb][\x80-\xbf]")  # U+0600-U+06FF
LATIN = re.compile(rb"[A-Za-z]")

@dataclass
class Dictionary:
    name: str
    headwords: list
    synonyms: list


def read_index(path, tail):
    """Words of an .idx (tail 8: offset, size) or .syn (tail 4: entry number)."""
    if not path.is_file():
        return []
    data = path.read_bytes()
    words, position = [], 0
    while True:
        end = data.find(b"\0", position)
        if end < 0:
            return words
        words.append(data[position:end])
        position = end + 1 + tail


def read_dictionaries(folder):
    dictionaries = []
    for ifo in sorted(Path(folder).rglob("*.ifo")):
        headwords = read_index(ifo.with_suffix(".idx"), 8)
        if ifo.name.startswith("._") or not headwords:
            continue
        fields = dict(line.split("=", 1) for line in ifo.read_text("utf-8-sig").splitlines() if "=" in line)
        dictionaries.append(Dictionary(fields["bookname"], headwords, read_index(ifo.with_suffix(".syn"), 4)))
    return dictionaries


def language(word):
    if BENGALI.search(word):
        return "bn"
    if ARABIC.search(word):
        return "ur"
    if LATIN.search(word):
        return "en"
    return None


def is_plain(word):
    return bool(word) and not SYNTAX.search(word)


def sample(rng, words, count):
    words = list(dict.fromkeys(filter(is_plain, words)))
    return rng.sample(words, min(count, len(words)))


def inflections(word):
    """English endings that sdcv strips again in its non-exact lookup."""
    stem = word[:-1]
    forms = [word + ending for ending in ("s", "es", "ed", "ing", "ly", "er", "est", "d")]
    forms += [word + word[-1] + ending for ending in ("ed", "ing", "ly")]
    if word.endswith("y"):
        forms += [stem + "ies", stem + "ied"]
    if word.endswith("e"):
        forms.append(stem + "ing")
    return forms


def misspell(rng, text):
    alphabet = sorted(set(text)) + list("aeio")
    for _ in range(rng.choice((1, 1, 1, 2, 3))):
        at = rng.randrange(len(text) + 1)
        edit = rng.choice(("insert", "delete", "replace", "swap"))
        if edit == "insert" or len(text) < 2:
            text = text[:at] + rng.choice(alphabet) + text[at:]
        elif edit == "delete":
            at = min(at, len(text) - 1)
            text = text[:at] + text[at + 1:]
        elif edit == "replace":
            at = min(at, len(text) - 1)
            text = text[:at] + rng.choice(alphabet) + text[at + 1:]
        else:
            at = min(at, len(text) - 2)
            text = text[:at] + text[at + 1] + text[at] + text[at + 2:]
    return text


def unusual(rng, by_language):
    """Selections a reader can really make, which the original handles without trouble."""
    words = [b"-a", b"--help", b"-u", b"-", b"--", b" house", b"house ", b"two words", b"a\nb",
             b"'quoted'", b'say "it"', b"$HOME", b"123", b"3.14", b"...", b"a" * 300]
    for code, marks in (("en", "\u0301\u200d\u00ad"), ("bn", "\u200d\u200c\u09cd\u09bc"),
                        ("ur", "\u200c\u200d\u064e\u0650\u0651")):
        for word in sample(rng, by_language[code], 20):
            text = word.decode("utf-8", "ignore")
            at = rng.randrange(1, len(text) + 1)
            words.append((text[:at] + rng.choice(marks) + text[at:]).encode())
    words += [b" ".join(sample(rng, by_language["en"], 40))]
    return [word for word in words if is_plain(word)]


def generate(dictionaries, seed, scale=1.0):
    rng = random.Random(seed)

    def size(count):
        return max(5, int(count * scale))

    by_language = {code: [] for code in LANGUAGES}
    lists = {}
    for kind in ("headwords", "synonyms"):
        in_kind = {code: [] for code in (*LANGUAGES, None)}
        for dictionary in dictionaries:
            for word in getattr(dictionary, kind):
                in_kind[language(word)].append(word)
        for code in LANGUAGES:
            found = in_kind[code]
            by_language[code] += found
            lists[f"{kind}-{code}"] = sample(rng, found, size(2000))

    ends, pages = [], []
    for dictionary in dictionaries:
        for words in (dictionary.headwords, dictionary.synonyms):
            ends += words[:3] + words[-3:]
            starts = range(0, len(words), PAGE)
            for start in rng.sample(starts, min(size(150), len(starts))):
                pages += words[max(0, start - 1):start + 1]
    lists["ends"] = [word for word in dict.fromkeys(ends) if is_plain(word)]
    lists["pages"] = [word for word in dict.fromkeys(pages) if is_plain(word)]

    cased = []
    for word in sample(rng, by_language["en"], size(300)):
        text = word.decode("utf-8", "ignore")
        cased += [form.encode() for form in (text.upper(), text.lower(), text.title(), text.swapcase())
                  if form.encode() != word]
    lists["case"] = sample(rng, cased, size(1000))

    stems = [word.decode() for word in by_language["en"]
             if word.isascii() and word.isalpha() and word.islower() and 3 <= len(word) <= 10]
    forms = []
    for stem in rng.sample(stems, min(size(200), len(stems))):
        forms += inflections(stem)
        forms += [form.upper() for form in inflections(stem)[:4]]
        forms.append(stem.title() + "s")
    lists["inflected"] = sample(rng, [form.encode() for form in forms], size(2000))

    owners = {}
    for number, dictionary in enumerate(dictionaries):
        for word in (*dictionary.headwords, *dictionary.synonyms):
            owners[word] = owners.get(word, 0) | 1 << number
    shared = sorted(word for word, mask in owners.items() if mask & (mask - 1))
    lists["shared"] = sample(rng, shared, size(500))

    missing = []
    for alphabet in ("qxzjkvwybp", "\u0995\u0996\u0998\u099d\u09a2\u09bf\u09c1", "\u062b\u0698\u0636\u0638\u063a\u067e\u0686"):
        for _ in range(size(100)):
            word = "".join(rng.choices(alphabet, k=rng.randint(2, 14))).encode()
            if word not in owners:
                missing.append(word)
    lists["missing"] = sample(rng, missing, len(missing))

    for code in LANGUAGES:
        misspelled = [misspell(rng, word.decode("utf-8", "ignore") or "a").encode()
                      for word in sample(rng, by_language[code], size(300))]
        lists[f"misspelled-{code}"] = [word for word in misspelled if is_plain(word) and word not in owners]

    lists["unusual"] = unusual(rng, by_language)
    return lists
