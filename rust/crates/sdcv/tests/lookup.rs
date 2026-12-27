//! What a lookup prints.

mod common;

use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;

use common::{Dictionary, Folder, dictzip, gzip, line, run};

fn english(folder: &Folder) {
    Dictionary::new(
        "English",
        &["Apple", "apple", "bus", "stop", "tie", "ties", "zebra"],
    )
    .synonym("apples", "apple")
    .synonym("halt", "stop")
    .write(folder, "en/english");
}

#[test]
fn headwords_synonyms_and_one_line_per_word() {
    let folder = Folder::new();
    english(&folder);
    let run = run(&folder, &["-e", "stop", "halt", "nothing", "stop"]);
    let stop = line(&[("English", "stop", "about stop")]);
    assert_eq!(run.out, format!("{stop}{stop}[]\n{stop}"));
    assert_eq!(run.status, 2);
    assert_eq!(run.err, "");
}

#[test]
fn similar_words_only_without_exact_search() {
    let folder = Folder::new();
    english(&folder);
    assert_eq!(run(&folder, &["-e", "stopped"]).out, "[]\n");
    let stop = line(&[("English", "stop", "about stop")]);
    assert_eq!(run(&folder, &["stopped", "STOPS"]).out, stop.repeat(2));
    // A synonym and the headwords that differ in case are all found.
    assert_eq!(run(&folder, &["-e", "apples"]).out, {
        line(&[("English", "apple", "about apple")])
    });
}

#[test]
fn fuzzy_search_after_a_miss() {
    let folder = Folder::new();
    english(&folder);
    let zebra = line(&[("English", "zebra", "about zebra")]);
    assert_eq!(run(&folder, &["zebar"]).out, zebra);
    assert_eq!(run(&folder, &["-e", "zebar"]).out, "[]\n");
    assert_eq!(run(&folder, &["-e", "/zebar"]).out, zebra);
    assert_eq!(run(&folder, &["/"]).out, "[]\n");
}

#[test]
fn wildcards_and_full_text() {
    let folder = Folder::new();
    english(&folder);
    assert_eq!(
        run(&folder, &["-e", "t?e*"]).out,
        line(&[
            ("English", "tie", "about tie"),
            ("English", "ties", "about ties")
        ])
    );
    // Wildcards and exact lookups are case-sensitive.
    assert_eq!(
        run(&folder, &["-e", "a*e"]).out,
        line(&[("English", "apple", "about apple")])
    );
    // Full-text search skips HTML articles, as the original does.
    assert_eq!(run(&folder, &["|about"]).out, "[]\n");
    let mut plain = Dictionary::new("Plain", &["one", "two"]);
    plain.sequence = "m";
    plain.write(&folder, "plain/p");
    assert_eq!(
        run(&folder, &["-e", "|two about"]).out,
        line(&[("Plain", "two", "about two")])
    );
}

#[test]
fn use_dict_selects_and_orders() {
    let folder = Folder::new();
    Dictionary::new("A", &["word"]).write(&folder, "a");
    Dictionary::new("B", &["word"]).write(&folder, "b");
    let [a, b] = [("A", "word", "about word"), ("B", "word", "about word")];
    let ordered = run(&folder, &["-u", "B", "-u", "A", "word"]);
    assert_eq!(ordered.out, line(&[b, a]));
    assert_eq!(run(&folder, &["-u", "A", "word"]).out, line(&[a]));
    assert_eq!(
        run(&folder, &["-u", "B", "-u", "B", "word"]).out,
        line(&[b, b])
    );
    let unknown = run(&folder, &["-u", "C", "word"]);
    assert_eq!((unknown.out.as_str(), unknown.status), ("[]\n", 2));
    assert_eq!(unknown.err, "");
}

#[test]
fn urdu_and_bengali() {
    let folder = Folder::new();
    Dictionary::new("U", &["کتاب", "کتب", "বই"])
        .synonym("کتابیں", "کتاب")
        .write(&folder, "u");
    let book = line(&[("U", "کتاب", "about کتاب")]);
    assert_eq!(run(&folder, &["-e", "کتابیں"]).out, book);
    assert_eq!(run(&folder, &["کتابب"]).out.matches("\"word\"").count(), 2);
    assert_eq!(
        run(&folder, &["-e", "বই"]).out,
        line(&[("U", "বই", "about বই")])
    );
    // A zero-width joiner makes it another word, found only by fuzzy search.
    assert_eq!(run(&folder, &["-e", "کتا\u{200d}ب"]).out, "[]\n");
    assert_eq!(run(&folder, &["کتا\u{200d}ب"]).out, {
        line(&[("U", "کتاب", "about کتاب"), ("U", "کتب", "about کتب")])
    });
}

#[test]
fn odd_input() {
    let folder = Folder::new();
    english(&folder);
    let empty = run(&folder, &[""]);
    assert_eq!((empty.out.as_str(), empty.status), ("", 0));
    let dashed = run(&folder, &["--", "-stop"]);
    assert_eq!(dashed.out, line(&[("English", "stop", "about stop")]));
    let paragraph = "A very long selection of words. ".repeat(3000);
    let controls = "a\u{1}\n\t\u{7f}";
    let odd = run(&folder, &[paragraph.as_str(), controls, "e\u{301}", "\\"]);
    assert_eq!(odd.out, "[]\n".repeat(4));
    // A sentence with a question mark is a wildcard pattern to sdcv.
    let question = "Where is it now, ".repeat(3000) + "?";
    assert_eq!(run(&folder, &[question.as_str()]).out, "[]\n");
    let invalid = OsString::from_vec(vec![0xff, 0xc3, b'a', 0xe0]);
    assert_eq!(run(&folder, std::slice::from_ref(&invalid)).out, "[]\n");
}

#[test]
fn no_dictionaries_and_bad_command_lines() {
    let folder = Folder::new();
    let none = run(&folder, &["word"]);
    assert_eq!((none.out.as_str(), none.status), ("[]\n", 2));
    for bad in ["--color", "--list-dicts", "-word"] {
        let refused = run(&folder, &[bad]);
        assert_eq!((refused.out.as_str(), refused.status), ("", 1));
        assert!(refused.err.contains(bad), "{}", refused.err);
    }
    assert!(run(&folder, &["--help"]).out.starts_with("Usage:"));
    assert_eq!(
        run(&folder, &["-v"]).out,
        "Console version of Stardict, version 0.5.5\n"
    );
    assert_eq!(run::<&str>(&folder, &[]).status, 0);
}

#[test]
fn compressed_and_64_bit_variants() {
    let expected = |folder: &Folder| {
        let words: Vec<String> = (0..300).map(|n| format!("word{n:03}")).collect();
        let found = run(folder, &["-e", "word000", "word157", "word299"]);
        let one = |n: usize| line(&[("D", words[n].as_str(), &format!("about {}", words[n]))]);
        assert_eq!(found.out, one(0) + &one(157) + &one(299), "{}", found.err);
    };
    let words: Vec<String> = (0..300).map(|n| format!("word{n:03}")).collect();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();

    let folder = Folder::new();
    let mut wide = Dictionary::new("D", &words);
    wide.wide = true;
    wide.write(&folder, "d");
    expected(&folder);

    // Articles cross the boundaries of these small chunks.
    let data = folder.read("d.dict");
    folder.write("d.dict.dz", dictzip(&data, 37));
    std::fs::remove_file(folder.path("d.dict")).unwrap();
    expected(&folder);

    let idx = folder.read("d.idx");
    folder.write("d.idx.gz", gzip(&idx));
    std::fs::remove_file(folder.path("d.idx")).unwrap();
    expected(&folder);

    // Plain gzip cannot be read at random positions.
    folder.write("d.dict.dz", gzip(&data));
    let refused = run(&folder, &["word000"]);
    assert_eq!(refused.out, "[]\n");
    assert!(refused.err.contains("dictzip"), "{}", refused.err);
}

#[test]
fn without_sametypesequence_and_with_escapes() {
    let folder = Folder::new();
    let mut typed = Dictionary::new("Q \"\\", &[]);
    typed.sequence = "";
    typed.words = vec![("w".into(), b"tsound\0xa &lt; <tr>b</tr>\x01\0".to_vec())];
    typed.write(&folder, "t");
    assert_eq!(
        run(&folder, &["w"]).out,
        "[{\"dict\": \"Q \\\"\\\\\",\"word\":\"w\",\"definition\":\"\\n[sound]\\na < [b]\\u0001\"}]\n"
    );
}

#[test]
fn urdu_base_forms_only_when_asked() {
    let folder = Folder::new();
    Dictionary::new("U", &["تکنا", "مرحلہ", "جواب", "word"]).write(&folder, "u");
    let with = |arguments: &[&str]| {
        let mut command = common::command(&folder.0);
        command.env("SDCV_URDU_BASE_FORMS", "1").args(arguments);
        common::finish(command.output().unwrap())
    };
    let base = |word: &str| line(&[("U", word, &format!("about {word}"))]);

    let plain = run(&folder, &["-e", "تکتے"]);
    assert_eq!((plain.out.as_str(), plain.status), ("[]\n", 2));
    let found = with(&["-e", "تکتے"]);
    assert_eq!((found.out, found.status), (base("تکنا"), 0));
    // Vowel marks and the prefix; a word without a base form stays a miss.
    assert_eq!(with(&["-e", "مَرحَلے"]).out, base("مرحلہ"));
    assert_eq!(with(&["-e", "بےجواب"]).out, base("جواب"));
    assert_eq!(with(&["-e", "xyz", "ڈڈڈے"]).out, "[]\n[]\n");
    // Several forms of one selection: a miss only if all of them miss.
    assert_eq!(
        with(&["-e", "تکتے", "جواب"]).out,
        format!("[]\n{}", base("جواب"))
    );
    assert_eq!(
        with(&["-e", "تکتے", "مرحلے"]).out,
        base("تکنا") + &base("مرحلہ")
    );
    // With fuzzy search on, a close headword is a result: no guessing.
    assert_eq!(with(&["جوابب"]).out, base("جواب"));
    // Other queries and other scripts are left alone.
    assert_eq!(
        with(&["-e", "wor?", "", "words"]).out,
        base("word") + "[]\n"
    );

    let version = "Console version of Stardict, version 0.5.5\n";
    assert_eq!(run(&folder, &["-v"]).out, version);
    assert_eq!(
        with(&["-v"]).out,
        format!("{version}urdu-base-forms: supported\n")
    );
}
