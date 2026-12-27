//! Folds text for searching: invalid bytes become `?`, then NFKC_Casefold as utf8proc does it (or
//! NFC when case matters), then the Bengali and Arabic/Urdu letter variants become one.

use std::iter;

use unicode_normalization::UnicodeNormalization;

use crate::fold_table::{DROPPED, MAPPED};

/// Longer input is refused. Together with the streaming normaliser, whose buffer only grows
/// with a run of combining marks, this bounds the memory used.
pub const MAX_INPUT: usize = 16 * 1024;

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    InputTooLong,
    OutputFull,
}

/// Writes the folded form of `input` to `output` and returns its length. It is always valid UTF-8.
pub fn fold(input: &[u8], case_sensitive: bool, output: &mut [u8]) -> Result<usize, Error> {
    if input.len() > MAX_INPUT {
        return Err(Error::InputTooLong);
    }
    let mut writer = Writer { output, length: 0 };
    if input.is_ascii() {
        for &byte in input {
            let byte = if case_sensitive {
                byte
            } else {
                byte.to_ascii_lowercase()
            };
            writer.push(char::from(byte))?;
        }
        return Ok(writer.length);
    }

    // One `?` for each invalid byte, and nothing after a NUL.
    let repaired = input
        .utf8_chunks()
        .flat_map(|chunk| {
            let invalid = iter::repeat_n('?', chunk.invalid().len());
            chunk.valid().chars().chain(invalid)
        })
        .take_while(|&c| c != '\0');
    if case_sensitive {
        repaired.nfc().try_for_each(|c| writer.push_variant(c))?;
    } else {
        repaired
            .flat_map(case_folded)
            .nfkc()
            .try_for_each(|c| writer.push_variant(c))?;
    }
    Ok(writer.length)
}

/// What `c` contributes to NFKC_Casefold before composition.
fn case_folded(c: char) -> impl Iterator<Item = char> {
    let next = DROPPED.partition_point(|&(_, last)| last < c);
    let dropped = DROPPED.get(next).is_some_and(|&(first, _)| first <= c);
    let (itself, mapped) = match MAPPED.binary_search_by_key(&c, |&(from, _)| from) {
        _ if dropped => (None, ""),
        Ok(index) => (None, MAPPED[index].1),
        Err(_) => (Some(c), ""),
    };
    itself.into_iter().chain(mapped.chars())
}

struct Writer<'a> {
    output: &'a mut [u8],
    length: usize,
}

impl Writer<'_> {
    fn push(&mut self, c: char) -> Result<(), Error> {
        let end = self.length + c.len_utf8();
        let slot = self.output.get_mut(self.length..end);
        c.encode_utf8(slot.ok_or(Error::OutputFull)?);
        self.length = end;
        Ok(())
    }

    /// Writes `c`, replacing the letter variants that search treats as one.
    fn push_variant(&mut self, c: char) -> Result<(), Error> {
        match c {
            '\u{9DF}' => self.push('\u{9AF}').and_then(|()| self.push('\u{9BC}')),
            '\u{9DC}' => self.push('\u{9A1}').and_then(|()| self.push('\u{9BC}')),
            '\u{9DD}' => self.push('\u{9A2}').and_then(|()| self.push('\u{9BC}')),
            '\u{6CC}' | '\u{649}' => self.push('\u{64A}'),
            '\u{6A9}' => self.push('\u{643}'),
            '\u{6C1}' => self.push('\u{647}'),
            _ => self.push(c),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folded(input: &[u8], case_sensitive: bool) -> String {
        let mut output = [0; 256];
        let length = fold(input, case_sensitive, &mut output).unwrap();
        String::from_utf8(output[..length].to_vec()).unwrap()
    }

    #[test]
    fn unicode_versions_agree() {
        assert_eq!(unicode_normalization::UNICODE_VERSION, (17, 0, 0));
    }

    #[test]
    fn ascii_keeps_control_characters() {
        assert_eq!(folded(b"", false), "");
        assert_eq!(folded(b"A\tB\0C\x1b", false), "a\tb\0c\x1b");
        assert_eq!(folded(b"AbC", true), "AbC");
    }

    #[test]
    fn variants_and_normal_forms_meet() {
        for case_sensitive in [false, true] {
            let decomposed = folded("\u{9AF}\u{9BC}".as_bytes(), case_sensitive);
            assert_eq!(folded("\u{9DF}".as_bytes(), case_sensitive), decomposed);
            assert_eq!(
                folded("\u{6CC}\u{6A9}\u{6C1}".as_bytes(), case_sensitive),
                "\u{64A}\u{643}\u{647}"
            );
        }
        assert_eq!(folded("Cafe\u{301}".as_bytes(), false), "caf\u{E9}");
        assert_eq!(folded("Stra\u{DF}e".as_bytes(), false), "strasse");
    }

    #[test]
    fn invalid_bytes_joiners_tatweel_and_nul() {
        assert_eq!(folded(b"a\xe2\x82 b\xff", false), "a?? b?");
        assert_eq!(folded("a\u{200D}\u{640}b".as_bytes(), false), "a\u{640}b");
        assert_eq!(folded("a\u{200D}b".as_bytes(), true), "a\u{200D}b");
        assert_eq!(folded("\u{E9}\0x".as_bytes(), false), "\u{E9}");
    }

    #[test]
    fn limits_are_errors() {
        let mut output = [0; 4];
        assert_eq!(fold(b"abcde", false, &mut output), Err(Error::OutputFull));
        let long = vec![b'a'; MAX_INPUT + 1];
        assert_eq!(fold(&long, false, &mut output), Err(Error::InputTooLong));
    }

    #[test]
    fn worst_cases_stay_within_bounds() {
        let mut output = vec![0; 256 * 1024];
        // One run of combining marks, and the character that expands the most.
        for unit in ["\u{301}", "\u{FDFA}"] {
            let input = unit.repeat(MAX_INPUT / unit.len());
            assert!(fold(input.as_bytes(), false, &mut output).is_ok());
        }
    }
}
