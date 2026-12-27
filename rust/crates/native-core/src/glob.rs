//! Unanchored matching of plain text with `*` and `?`, in one pass over the text.
//!
//! Bit `i` of the state says that the first `i` characters of the pattern (not counting `*`) end
//! here, so the work per text character does not depend on how the pattern backtracks.

/// Characters other than `*` that fit in the state; longer patterns are refused.
pub const MAX_ATOMS: usize = 127;

pub struct Glob {
    ascii: [u128; 128],
    others: [(char, u128); MAX_ATOMS],
    other_count: usize,
    any: u128,
    star: u128,
    atoms: usize,
}

impl Glob {
    /// `None` if the pattern is too long.
    pub fn new(pattern: &str) -> Option<Self> {
        let mut glob = Self {
            ascii: [0; 128],
            others: [('\0', 0); MAX_ATOMS],
            other_count: 0,
            any: 0,
            star: 0,
            atoms: 0,
        };
        for c in pattern.chars() {
            if c == '*' {
                glob.star |= 1 << glob.atoms;
                continue;
            }
            if glob.atoms == MAX_ATOMS {
                return None;
            }
            let bit = 1 << glob.atoms;
            if c == '?' {
                glob.any |= bit;
            } else if c.is_ascii() {
                glob.ascii[c as usize] |= bit;
            } else {
                let used = &mut glob.others[..glob.other_count];
                match used.iter_mut().find(|(other, _)| *other == c) {
                    Some((_, mask)) => *mask |= bit,
                    None => {
                        glob.others[glob.other_count] = (c, bit);
                        glob.other_count += 1;
                    }
                }
            }
            glob.atoms += 1;
        }
        Some(glob)
    }

    /// Whether the pattern occurs in `text`. Empty text never matches.
    pub fn matches(&self, text: &str) -> bool {
        if self.atoms == 0 {
            return !text.is_empty();
        }
        let done = 1 << self.atoms;
        let mut state = 1_u128;
        for c in text.chars() {
            let mut mask = if c.is_ascii() {
                self.ascii[c as usize]
            } else {
                let used = &self.others[..self.other_count];
                used.iter()
                    .find(|(other, _)| *other == c)
                    .map_or(0, |&(_, mask)| mask)
            };
            // `?` stands for any character but NUL.
            if c != '\0' {
                mask |= self.any;
            }
            state = ((state & mask) << 1) | (state & self.star) | 1;
            if state & done != 0 {
                return true;
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matches(pattern: &str, text: &str) -> bool {
        Glob::new(pattern).unwrap().matches(text)
    }

    #[test]
    fn wildcards() {
        assert!(matches("", "a"));
        assert!(!matches("", ""));
        assert!(matches("*", "a") && matches("***", "a") && !matches("*", ""));
        assert!(matches("?", "\u{9AF}") && !matches("??", "\u{9AF}") && !matches("?", "\0"));
        assert!(matches("b?d", "abcde") && matches("a*e", "abcde") && !matches("e*a", "abcde"));
        assert!(matches("a.[%-(", "xa.[%-(x") && !matches("a.", "ab"));
        assert!(matches("\u{9AF}*\u{9BC}", "\u{9AF}x\u{9BC}"));
    }

    #[test]
    fn length_limit_counts_no_stars() {
        assert!(Glob::new(&"a*".repeat(MAX_ATOMS)).is_some());
        assert!(Glob::new(&"a".repeat(MAX_ATOMS + 1)).is_none());
        assert!(matches(&"?".repeat(MAX_ATOMS), &"a".repeat(MAX_ATOMS)));
    }

    #[test]
    fn pathological_patterns_are_fast() {
        let text = "a".repeat(1 << 20);
        assert!(!matches(&("*a".repeat(60) + "*b"), &text));
    }
}
