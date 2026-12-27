//! The loaded dictionaries and the kinds of search over them. A dictionary
//! found to be damaged is reported and left out; the others still answer.

use std::cell::Cell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use crate::article;
use crate::base_forms;
use crate::dictionary::Dictionary;
use crate::discover::ifo_files;
use crate::fuzzy::{Candidates, Matcher};
use crate::glob;
use crate::ifo;
use crate::index::{Budget, Cursor};
use crate::output::{Reply, stop_if_reader_gone, warn};
use crate::similar;
use crate::source::Damage;
use crate::unicode;

/// For all tables built without `.oft` files and unpacked `.idx.gz` files.
const MEMORY_BUDGET: usize = 16 << 20;
const MAX_DICTIONARIES: usize = 64;
/// Headwords one dictionary contributes to a wildcard search.
const MAX_WILDCARD_MATCHES: usize = 100;

pub struct Library {
    /// `None` once a dictionary turned out to be damaged.
    dictionaries: Vec<Option<Dictionary>>,
    /// Try similar words and, failing that, a fuzzy search.
    fuzzy: bool,
}

/// An `.idx` entry of one dictionary.
pub type Hit = (usize, u32);

/// The `.ifo` files to load, in order, given the `-u` names.
fn select(data_dir: &Path, names: Option<&[Vec<u8>]>) -> Vec<(PathBuf, ifo::Info)> {
    let mut all = Vec::new();
    for path in ifo_files(data_dir) {
        match ifo::load(&path) {
            Ok(info) => all.push((path, info)),
            Err(error) => warn(format_args!("{}: {error}", path.display())),
        }
    }
    let Some(names) = names else {
        return all;
    };
    // Of several dictionaries with one name, the last found answers to it.
    let by_name: HashMap<Vec<u8>, usize> = all
        .iter()
        .enumerate()
        .map(|(at, (_, info))| (info.name.clone(), at))
        .collect();
    let ordered: Vec<usize> = names
        .iter()
        .filter_map(|name| by_name.get(name).copied())
        .take(MAX_DICTIONARIES)
        .collect();
    let wanted: HashSet<&[u8]> = names.iter().map(Vec::as_slice).collect();
    let named: HashSet<usize> = ordered.iter().copied().collect();
    // As in the original, an earlier namesake is neither chosen nor excluded.
    let others = (0..all.len()).filter(|at| {
        let name = &all[*at].1.name;
        !named.contains(at) && (by_name[name] != *at || wanted.contains(name.as_slice()))
    });
    let order: Vec<usize> = ordered.iter().copied().chain(others).collect();
    order.into_iter().map(|at| all[at].clone()).collect()
}

/// The words of a full-text search, separated by unescaped spaces.
fn search_words(query: &[u8]) -> Vec<Vec<u8>> {
    let mut words = Vec::new();
    let mut word = Vec::new();
    let mut bytes = query.iter();
    while let Some(&byte) = bytes.next() {
        match byte {
            b'\\' => match bytes.next() {
                Some(b't') => word.push(b'\t'),
                Some(b'n') => word.push(b'\n'),
                Some(&other) => word.push(other),
                None => {}
            },
            b' ' => {
                if !word.is_empty() {
                    words.push(std::mem::take(&mut word));
                }
            }
            _ => word.push(byte),
        }
    }
    if !word.is_empty() {
        words.push(word);
    }
    words
}

/// Whether the query is a word rather than a fuzzy, wildcard or text search.
fn is_plain(query: &[u8]) -> bool {
    !query.is_empty() && !matches!(query[0], b'/' | b'|') && !unescape(query).1
}

/// Removes escapes, and tells whether an unescaped wildcard was among it.
fn unescape(query: &[u8]) -> (Vec<u8>, bool) {
    let mut out = Vec::with_capacity(query.len());
    let mut wildcard = false;
    let mut bytes = query.iter();
    while let Some(&byte) = bytes.next() {
        if byte == b'\\' {
            out.extend(bytes.next());
        } else {
            wildcard |= byte == b'*' || byte == b'?';
            out.push(byte);
        }
    }
    (out, wildcard)
}

impl Library {
    pub fn load(data_dir: &Path, names: Option<&[Vec<u8>]>, fuzzy: bool) -> Self {
        let budget: Budget = Rc::new(Cell::new(MEMORY_BUDGET));
        let mut dictionaries = Vec::new();
        for (path, info) in select(data_dir, names) {
            if dictionaries.len() == MAX_DICTIONARIES {
                warn(format_args!("too many dictionaries; the rest are ignored"));
                break;
            }
            if info.words == 0 {
                continue;
            }
            match Dictionary::open(&path, info, &budget) {
                Ok(dictionary) => dictionaries.push(Some(dictionary)),
                Err(error) => warn(format_args!("{}: {error}; skipped", path.display())),
            }
        }
        Self {
            dictionaries,
            fuzzy,
        }
    }

    /// Runs `action` on a dictionary, dropping the dictionary if it fails.
    fn with<T>(
        &mut self,
        at: usize,
        action: impl FnOnce(&mut Dictionary) -> Result<T, Damage>,
    ) -> Option<T> {
        stop_if_reader_gone();
        let dictionary = self.dictionaries[at].as_mut()?;
        match action(dictionary) {
            Ok(value) => Some(value),
            Err(error) => {
                let name = String::from_utf8_lossy(&dictionary.name);
                warn(format_args!("{name}: {error}; skipping this dictionary"));
                self.dictionaries[at] = None;
                None
            }
        }
    }

    fn find(&mut self, word: &[u8]) -> Vec<Hit> {
        let mut hits = Vec::new();
        let fuzzy = self.fuzzy;
        for at in 0..self.dictionaries.len() {
            let numbers = self.with(at, |dictionary| {
                let mut numbers = BTreeSet::new();
                if !dictionary.lookup(word, &mut numbers)? && fuzzy {
                    similar::search(word, &mut |form| dictionary.lookup(form, &mut numbers))?;
                }
                Ok(numbers)
            });
            hits.extend(numbers.into_iter().flatten().map(|number| (at, number)));
        }
        hits
    }

    pub fn show(&mut self, hits: Vec<Hit>, reply: &mut Reply<'_>) {
        for (at, number) in hits {
            let result = self.with(at, |dictionary| {
                let (word, definition) = dictionary.result(number)?;
                Ok((dictionary.name.clone(), word, definition))
            });
            if let Some((name, word, definition)) = result {
                reply.add(&name, &word, &definition);
            }
        }
    }

    /// The results of a plain word: exact and similar forms in each
    /// dictionary, else the closest headwords.
    fn search(&mut self, word: &[u8]) -> Vec<Hit> {
        let hits = self.find(word);
        if hits.is_empty() && self.fuzzy {
            self.close_words(word)
        } else {
            hits
        }
    }

    /// Searches every plain word, `None` standing for the other queries. If
    /// none has a result, as KOReader counts a miss when it passes several
    /// forms, each Urdu word gets the results of its first base form found.
    pub fn search_with_base_forms(&mut self, words: &[Vec<u8>]) -> Vec<Option<Vec<Hit>>> {
        let mut results: Vec<Option<Vec<Hit>>> = words
            .iter()
            .map(|word| is_plain(word).then(|| self.search(word)))
            .collect();
        if results.iter().flatten().any(|hits| !hits.is_empty()) {
            return results;
        }
        for (word, result) in words.iter().zip(&mut results) {
            if let Some(hits) = result
                && base_forms::has_arabic(word)
            {
                let found = base_forms::guesses(word)
                    .into_iter()
                    .map(|guess| self.search(&guess))
                    .find(|found| !found.is_empty());
                hits.extend(found.into_iter().flatten());
            }
        }
        results
    }

    /// Answers one word of the command line.
    pub fn answer(&mut self, query: &[u8], reply: &mut Reply<'_>) {
        let hits = match query {
            [b'/', rest @ ..] => self.close_words(rest),
            [b'|', rest @ ..] => return self.full_text(rest, reply),
            _ => match unescape(query) {
                (pattern, true) => return self.wildcard(&pattern, reply),
                _ => self.search(query),
            },
        };
        self.show(hits, reply);
    }

    /// The fuzzy search: looks up the headwords closest to the query.
    fn close_words(&mut self, query: &[u8]) -> Vec<Hit> {
        let mut matcher = Matcher::new(query);
        if !matcher.can_match() {
            return Vec::new();
        }
        let mut list = Candidates::new();
        for at in 0..self.dictionaries.len() {
            let before = list.clone();
            let scanned = self.with(at, |dictionary| {
                let mut cursor = Cursor::new();
                while let Some(entry) = cursor.next(&dictionary.idx)? {
                    matcher.offer(entry.word, &mut list);
                }
                Ok(())
            });
            if scanned.is_none() {
                list = before;
            }
        }
        list.into_words()
            .iter()
            .flat_map(|word| self.find(word))
            .collect()
    }

    fn look_up(&mut self, word: &[u8], reply: &mut Reply<'_>) {
        let hits = self.find(word);
        self.show(hits, reply);
    }

    fn wildcard(&mut self, pattern: &[u8], reply: &mut Reply<'_>) {
        let pattern: Vec<u32> = unicode::chars(pattern).collect();
        // A selected sentence ending in "?" is a pattern too: rule out short
        // headwords before matching.
        let shortest = pattern.iter().filter(|&&c| c != u32::from('*')).count();
        let mut words = Vec::new();
        for at in 0..self.dictionaries.len() {
            let found = self.with(at, |dictionary| {
                let mut found = Vec::new();
                let mut cursor = Cursor::new();
                let mut text = Vec::new();
                while found.len() < MAX_WILDCARD_MATCHES
                    && let Some(entry) = cursor.next(&dictionary.idx)?
                {
                    text.clear();
                    text.extend(unicode::chars(entry.word));
                    if text.len() >= shortest && glob::matches(&pattern, &text) {
                        found.push(entry.word.to_vec());
                    }
                }
                Ok(found)
            });
            words.extend(found.into_iter().flatten());
        }
        words.sort_by(|a, b| unicode::stardict_cmp(a, b));
        words.dedup();
        for word in words {
            self.look_up(&word, reply);
        }
    }

    /// Looks up every headword whose article contains all the words.
    fn full_text(&mut self, query: &[u8], reply: &mut Reply<'_>) {
        let words = search_words(query);
        if words.is_empty() {
            return;
        }
        for at in 0..self.dictionaries.len() {
            let mut cursor = Cursor::new();
            loop {
                let next = self.with(at, |dictionary| {
                    if !article::searchable(&dictionary.sequence) {
                        return Ok(None);
                    }
                    while let Some(entry) = cursor.next(&dictionary.idx)? {
                        let word = entry.word.to_vec();
                        let trailer = entry.trailer.to_vec();
                        let data = dictionary.read(&trailer)?;
                        if article::has_words(&data, &dictionary.sequence, &words) {
                            return Ok(Some(word));
                        }
                    }
                    Ok(None)
                });
                let Some(word) = next.flatten() else {
                    break;
                };
                self.look_up(&word, reply);
            }
        }
    }
}
