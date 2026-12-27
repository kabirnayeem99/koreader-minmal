//! The command line, parsed the way GLib parses it for the original.

use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;
use std::path::PathBuf;

pub const VERSION: &str = "Console version of Stardict, version 0.5.5";

pub const HELP: &str = "\
Usage: sdcv --json-output --non-interactive [options] [--] word...

  -h, --help               show this help and exit
  -v, --version            show the version and exit
  -j, --json-output        print the results as JSON (required)
  -n, --non-interactive    never prompt (required)
  -e, --exact-search       no similar words and no fuzzy search
  -u, --use-dict NAME      use only the dictionaries named, in this order
  -2, --data-dir DIR       dictionary folder (else $STARDICT_DATA_DIR)
  -x, --only-data-dir      accepted; this program reads no other folder
  -0, --utf8-output        output is always UTF-8
  -1, --utf8-input         do not reject words that are not UTF-8

With SDCV_URDU_BASE_FORMS=1, an Urdu word without a result is looked up by
its likely base forms.";

#[derive(Default)]
pub struct Options {
    pub help: bool,
    pub version: bool,
    pub json: bool,
    pub non_interactive: bool,
    pub exact: bool,
    pub utf8_input: bool,
    pub data_dir: Option<PathBuf>,
    pub use_dicts: Option<Vec<Vec<u8>>>,
    pub words: Vec<Vec<u8>>,
}

#[derive(Clone, Copy)]
enum Name {
    Help,
    Version,
    Json,
    NonInteractive,
    Exact,
    OnlyDataDir,
    Utf8Output,
    Utf8Input,
    DataDir,
    UseDict,
}

const OPTIONS: &[(&str, u8, Name)] = &[
    ("help", b'h', Name::Help),
    ("help", b'?', Name::Help),
    ("version", b'v', Name::Version),
    ("json-output", b'j', Name::Json),
    ("json", b'j', Name::Json),
    ("non-interactive", b'n', Name::NonInteractive),
    ("exact-search", b'e', Name::Exact),
    ("only-data-dir", b'x', Name::OnlyDataDir),
    ("utf8-output", b'0', Name::Utf8Output),
    ("utf8-input", b'1', Name::Utf8Input),
    ("data-dir", b'2', Name::DataDir),
    ("use-dict", b'u', Name::UseDict),
];

impl Options {
    fn set(&mut self, name: Name, value: Vec<u8>) {
        match name {
            Name::Help => self.help = true,
            Name::Version => self.version = true,
            Name::Json => self.json = true,
            Name::NonInteractive => self.non_interactive = true,
            Name::Exact => self.exact = true,
            Name::OnlyDataDir | Name::Utf8Output => {}
            Name::Utf8Input => self.utf8_input = true,
            Name::DataDir => self.data_dir = Some(OsString::from_vec(value).into()),
            Name::UseDict => self.use_dicts.get_or_insert_default().push(value),
        }
    }
}

fn takes_value(name: Name) -> bool {
    matches!(name, Name::DataDir | Name::UseDict)
}

pub fn parse(arguments: impl IntoIterator<Item = OsString>) -> Result<Options, String> {
    let mut options = Options::default();
    let mut arguments = arguments.into_iter().map(OsString::into_vec);
    let mut words_only = false;
    let shown = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    while let Some(argument) = arguments.next() {
        match argument.as_slice() {
            b"--" if !words_only => words_only = true,
            [b'-', b'-', long @ ..] if !words_only => {
                let (long, attached) = match long.iter().position(|&byte| byte == b'=') {
                    Some(at) => (&long[..at], Some(long[at + 1..].to_vec())),
                    None => (long, None),
                };
                let found = OPTIONS.iter().find(|option| option.0.as_bytes() == long);
                let name = match found {
                    Some(&(_, _, name)) if takes_value(name) || attached.is_none() => name,
                    _ => return Err(format!("Unknown option {}", shown(&argument))),
                };
                let value = if takes_value(name) {
                    attached
                        .or_else(|| arguments.next())
                        .ok_or_else(|| format!("Missing argument for --{}", shown(long)))?
                } else {
                    Vec::new()
                };
                options.set(name, value);
            }
            [b'-', cluster @ ..] if !words_only && !cluster.is_empty() => {
                let mut value_taken = false;
                for &letter in cluster {
                    let Some(&(_, _, name)) = OPTIONS.iter().find(|option| option.1 == letter)
                    else {
                        return Err(format!("Unknown option {}", shown(&argument)));
                    };
                    let mut value = Vec::new();
                    if takes_value(name) {
                        let letter = char::from(letter);
                        if value_taken {
                            return Err(format!("Error parsing option -{letter}"));
                        }
                        value_taken = true;
                        value = arguments
                            .next()
                            .ok_or_else(|| format!("Missing argument for -{letter}"))?;
                    }
                    options.set(name, value);
                }
            }
            _ => options.words.push(argument),
        }
    }
    Ok(options)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(arguments: &[&str]) -> Result<Options, String> {
        parse(arguments.iter().map(OsString::from))
    }

    #[test]
    fn koreader_command_line() {
        let options = run(&[
            "--utf8-input",
            "--utf8-output",
            "--json-output",
            "--non-interactive",
            "--data-dir",
            "d",
            "--exact-search",
            "-u",
            "B",
            "-u",
            "-A",
            "--",
            "-x",
            "--",
            "w",
        ])
        .unwrap();
        assert!(options.json && options.non_interactive && options.exact && options.utf8_input);
        assert_eq!(options.data_dir, Some(PathBuf::from("d")));
        assert_eq!(options.use_dicts, Some(vec![b"B".to_vec(), b"-A".to_vec()]));
        assert_eq!(options.words, [&b"-x"[..], b"--", b"w"]);
    }

    #[test]
    fn short_and_attached_forms() {
        let options = run(&["-jn2", "d", "--data-dir=e", "-", ""]).unwrap();
        assert!(options.json && options.non_interactive);
        assert_eq!(options.data_dir, Some(PathBuf::from("e")));
        assert_eq!(options.words, [&b"-"[..], b""]);
    }

    #[test]
    fn errors() {
        for bad in [
            &["--color"][..],
            &["-word"],
            &["--json=1"],
            &["-u"],
            &["-u2", "a", "b"],
        ] {
            assert!(run(bad).is_err(), "{bad:?}");
        }
    }
}
