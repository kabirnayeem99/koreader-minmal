//! A replacement for `sdcv` 0.5.5 as KOReader runs it, matching its output
//! while keeping memory use small and fixed.

mod article;
mod base_forms;
mod cli;
mod dictionary;
mod dictzip;
mod discover;
mod fuzzy;
mod glob;
mod ifo;
mod index;
mod library;
mod output;
mod similar;
mod source;
mod unicode;
mod unicode_tables;

use std::io::{BufWriter, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use crate::library::Library;
use crate::output::{Reply, warn};

/// Set to "1" to try Urdu base forms after a miss. `--version` then says that
/// this program can, which the original ignores.
const BASE_FORMS_VARIABLE: &str = "SDCV_URDU_BASE_FORMS";
const BASE_FORMS_SUPPORTED: &str = "urdu-base-forms: supported";
const DEFAULT_DATA_DIR: &str = "/usr/share/stardict/dic";
const FAILURE: u8 = 1;
const NO_RESULT: u8 = 2;

/// Prints a line on stdout; a closed pipe is not an error worth reporting.
fn say(line: &str) -> ExitCode {
    let _ = writeln!(std::io::stdout(), "{line}");
    ExitCode::SUCCESS
}

fn fail(message: &str) -> ExitCode {
    warn(format_args!("{message}"));
    ExitCode::from(FAILURE)
}

fn main() -> ExitCode {
    let options = match cli::parse(std::env::args_os().skip(1)) {
        Ok(options) => options,
        Err(error) => return fail(&format!("Invalid command line arguments: {error}")),
    };
    if options.help {
        return say(cli::HELP);
    }
    let base_forms = std::env::var_os(BASE_FORMS_VARIABLE).is_some_and(|value| value == "1");
    if options.version {
        if base_forms {
            return say(&format!("{}\n{BASE_FORMS_SUPPORTED}", cli::VERSION));
        }
        return say(cli::VERSION);
    }
    if !options.json || !options.non_interactive {
        return fail("only --json-output with --non-interactive is supported");
    }
    if options.words.is_empty() {
        warn(format_args!("There are no words/phrases to translate."));
        return ExitCode::SUCCESS;
    }
    let data_dir = options
        .data_dir
        .or_else(|| std::env::var_os("STARDICT_DATA_DIR").map(PathBuf::from))
        .unwrap_or_else(|| DEFAULT_DATA_DIR.into());
    let mut library = Library::load(&data_dir, options.use_dicts.as_deref(), !options.exact);

    // Whether anything was found is only known after searching every word.
    let mut searched = if base_forms {
        library.search_with_base_forms(&options.words)
    } else {
        Vec::new()
    }
    .into_iter();

    let mut out = BufWriter::new(std::io::stdout().lock());
    let mut status = 0;
    for word in &options.words {
        let hits = searched.next().flatten();
        let word_status = if !options.utf8_input && std::str::from_utf8(word).is_err() {
            warn(format_args!("Can not convert a word to utf8."));
            FAILURE
        } else if word.is_empty() {
            // The original prints nothing at all for an empty word.
            0
        } else {
            let mut reply = Reply::new(&mut out);
            match hits {
                Some(hits) => library.show(hits, &mut reply),
                None => library.answer(word, &mut reply),
            }
            if reply.finish() { 0 } else { NO_RESULT }
        };
        // The first failure decides the exit status.
        if status == 0 {
            status = word_status;
        }
    }
    ExitCode::from(status)
}
