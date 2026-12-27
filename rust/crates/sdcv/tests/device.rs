//! What goes wrong on a real Kindle: stale caches, damaged and stray files,
//! and a reader that stops listening.

mod common;

use std::fs;
use std::io::Read;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::process::Stdio;
use std::time::{Duration, Instant, SystemTime};

use common::{Dictionary, Folder, cache, command, dictzip, finish, gzip, line, run};

fn many(prefix: &str) -> Vec<String> {
    (0..200).map(|n| format!("{prefix}{n:03}")).collect()
}

/// 200 words and as many synonyms, with the original's cache files.
fn large(folder: &Folder, name: &str, stem: &str) {
    let words = many("word");
    let mut dictionary = Dictionary::new(name, &[]);
    dictionary.words = words
        .iter()
        .map(|word| (word.clone(), format!("about {word}").into_bytes()))
        .collect();
    for (synonym, word) in many("syn").iter().zip(&words) {
        dictionary = dictionary.synonym(synonym, word);
    }
    dictionary.write(folder, stem);
    cache(folder, &format!("{stem}.idx"), 8, 32);
    cache(folder, &format!("{stem}.syn"), 4, 1);
}

const QUERY: [&str; 4] = ["-e", "word000", "syn133", "word199"];

fn answers(name: &str) -> String {
    ["word000", "word133", "word199"]
        .map(|word| line(&[(name, word, &format!("about {word}"))]))
        .concat()
}

#[test]
fn cache_files_are_used_but_never_trusted() {
    let folder = Folder::new();
    large(&folder, "D", "d");
    let good_idx = folder.read("d.idx.oft");
    let good_syn = folder.read("d.syn.oft");
    let check = |what: &str| {
        let found = run(&folder, &QUERY);
        assert_eq!(found.out, answers("D"), "{what}: {}", found.err);
        assert_eq!(found.err, "", "{what}");
    };
    check("valid");

    let damaged = |good: &[u8]| {
        let mut half_written = good.to_vec();
        half_written[38..].fill(0);
        half_written[good.len() - 4..].copy_from_slice(&good[good.len() - 4..]);
        let mut shifted = good.to_vec();
        for offset in shifted[38..good.len() - 4].as_chunks_mut::<4>().0 {
            let value = u32::from_le_bytes(*offset);
            *offset = value.wrapping_add(3).to_le_bytes();
        }
        let mut wild = good.to_vec();
        wild[38..good.len() - 4].fill(0xff);
        [
            good[..good.len() / 2].to_vec(),
            half_written,
            shifted,
            wild,
            vec![0; good.len()],
            Vec::new(),
        ]
    };
    for (idx, syn) in damaged(&good_idx).iter().zip(&damaged(&good_syn)) {
        folder.write("d.idx.oft", idx);
        folder.write("d.syn.oft", syn);
        check("damaged");
    }

    // Older than the file it describes: not even opened.
    folder.write("d.idx.oft", &good_idx);
    let old = SystemTime::now() - Duration::from_secs(3600);
    let file = fs::File::options()
        .write(true)
        .open(folder.path("d.idx.oft"));
    file.unwrap().set_modified(old).unwrap();
    check("stale");
    assert_eq!(folder.read("d.idx.oft"), good_idx, "nothing is written");

    for name in ["d.idx.oft", "d.syn.oft"] {
        fs::remove_file(folder.path(name)).unwrap();
    }
    check("absent");
    assert!(!folder.path("d.idx.oft").exists());
}

/// Damage to one dictionary, which must leave the other one answering.
fn survives(what: &str, damage: impl Fn(&Folder), cached: bool) {
    let folder = Folder::new();
    large(&folder, "Bad", "bad/d");
    large(&folder, "Good", "good/d");
    if !cached {
        for name in ["bad/d.idx.oft", "bad/d.syn.oft"] {
            fs::remove_file(folder.path(name)).unwrap();
        }
    }
    damage(&folder);
    let found = run(&folder, &["-u", "Bad", "-u", "Good", "-e", "word133"]);
    let good = line(&[("Good", "word133", "about word133")]);
    assert_eq!(found.out, good, "{what}: {}", found.err);
    assert_eq!(found.status, 0, "{what}");
    assert!(
        found.err.contains("bad/d") || found.err.contains("Bad"),
        "{what}"
    );
    // Fuzzy and similar-word searches must cope as well.
    let fuzzy = run(&folder, &["word13x", "WORD133S"]);
    assert_eq!(fuzzy.status, 0, "{what}: {}", fuzzy.err);
}

fn overwrite(folder: &Folder, name: &str, from: usize, to: usize, byte: u8) {
    let mut bytes = folder.read(name);
    let to = to.min(bytes.len());
    bytes[from..to].fill(byte);
    folder.write(name, bytes);
}

#[test]
fn damaged_dictionaries_are_skipped() {
    for cached in [true, false] {
        survives(
            "zeroed idx",
            |f| overwrite(f, "bad/d.idx", 0, 4000, 0),
            cached,
        );
        survives(
            "zeroed syn",
            |f| overwrite(f, "bad/d.syn", 0, 4000, 0),
            cached,
        );
        survives(
            "zeroed dict",
            |f| overwrite(f, "bad/d.dict", 0, 4000, 0),
            cached,
        );
        survives(
            "garbage idx",
            |f| overwrite(f, "bad/d.idx", 0, 4000, 0xff),
            cached,
        );
        survives(
            "garbage syn",
            |f| overwrite(f, "bad/d.syn", 0, 4000, 1),
            cached,
        );
        survives(
            "zeroed ifo",
            |f| overwrite(f, "bad/d.ifo", 0, 4000, 0),
            cached,
        );
        let truncate = |f: &Folder, name: &str| {
            let bytes = f.read(name);
            f.write(name, &bytes[..bytes.len() / 3]);
        };
        survives("short idx", |f| truncate(f, "bad/d.idx"), cached);
        survives("short dict", |f| truncate(f, "bad/d.dict"), cached);
        survives(
            "missing dict",
            |f| fs::remove_file(f.path("bad/d.dict")).unwrap(),
            cached,
        );
    }
    for count in ["4294967295", "2000000000", "-1", "100000", "201"] {
        let claim = |f: &Folder| {
            let ifo = String::from_utf8(f.read("bad/d.ifo")).unwrap();
            let ifo = ifo.replace("wordcount=200", &format!("wordcount={count}"));
            f.write("bad/d.ifo", ifo);
        };
        survives(count, claim, false);
    }
}

#[test]
fn damaged_compressed_files_are_skipped() {
    for (name, keep) in [
        ("bad/d.dict.dz", 0),
        ("bad/d.idx.gz", 0),
        ("bad/d.dict.dz", 2),
    ] {
        let folder = Folder::new();
        large(&folder, "Bad", "bad/d");
        large(&folder, "Good", "good/d");
        let plain = name
            .strip_suffix(".dz")
            .or(name.strip_suffix(".gz"))
            .unwrap();
        let data = folder.read(plain);
        let mut packed = if name.ends_with(".dz") {
            dictzip(&data, 512)
        } else {
            gzip(&data)
        };
        let end = packed.len() - 10;
        match keep {
            0 => packed[60..end].fill(0x55),
            _ => packed.truncate(packed.len() / keep),
        }
        folder.write(name, packed);
        fs::remove_file(folder.path(plain)).unwrap();
        let found = run(&folder, &["-u", "Bad", "-u", "Good", "-e", "word133"]);
        let good = line(&[("Good", "word133", "about word133")]);
        assert_eq!(
            (found.out, found.status),
            (good, 0),
            "{name}: {}",
            found.err
        );
        assert!(found.err.contains("skip"), "{name}: {}", found.err);
    }
}

#[test]
fn stray_files_and_odd_folders() {
    let folder = Folder::new();
    Dictionary::new("D", &["word"]).write(&folder, "Deep/er/Mixed Case");
    // What macOS leaves on a FAT drive.
    folder.write("Deep/er/._Mixed Case.ifo", [0, 5, 22, 7]);
    folder.write("Deep/er/._Mixed Case.idx", [0, 5, 22, 7]);
    folder.write("Deep/.DS_Store", "junk");
    folder.write("Deep/er/res/picture.gif", "GIF");
    Dictionary::new("Hidden", &["word"]).write(&folder, ".hidden/h");
    Dictionary::new("Upper", &["word"]).write(&folder, "UPPER");
    fs::rename(folder.path("UPPER.ifo"), folder.path("UPPER.IFO")).unwrap();
    symlink("..", folder.path("Deep/loop")).unwrap();
    symlink(".", folder.path("Deep/self")).unwrap();
    symlink("nowhere", folder.path("broken.ifo")).unwrap();
    // Some file systems refuse names that are not UTF-8.
    let odd = std::ffi::OsStr::from_bytes(b"odd-\xff");
    let _ = fs::create_dir(folder.0.join(odd));
    fs::create_dir(folder.path("locked")).unwrap();
    let locked = fs::Permissions::from_mode(0o000);
    fs::set_permissions(folder.path("locked"), locked).unwrap();

    let found = run(&folder, &["word"]);
    fs::set_permissions(folder.path("locked"), fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(
        found.out,
        line(&[("D", "word", "about word")]),
        "{}",
        found.err
    );
    assert!(!found.err.contains("._"), "{}", found.err);
}

/// A dictionary big enough that a fuzzy search is still writing or scanning
/// when its output is no longer read.
#[test]
fn a_closed_pipe_ends_the_search_quietly() {
    let folder = Folder::new();
    let words: Vec<String> = (0..50_000).map(|n| format!("entry{n:06}")).collect();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    Dictionary::new("D", &words).write(&folder, "d");
    let queries = vec!["entry9x9x9x"; 400];
    let mut child = command(&folder.0)
        .args(queries)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    drop(child.stdout.take());
    let start = Instant::now();
    while child.try_wait().unwrap().is_none() {
        if start.elapsed() > Duration::from_secs(20) {
            child.kill().unwrap();
            panic!("still searching with nobody reading");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let mut err = String::new();
    child
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut err)
        .unwrap();
    assert_eq!(err, "");
}

#[test]
fn needs_no_environment() {
    let folder = Folder::new();
    Dictionary::new("D", &["word"]).write(&folder, "d");
    // `command` clears the environment: no HOME, locale or temporary folder.
    let found = finish(command(&folder.0).arg("word").output().unwrap());
    assert_eq!(found.out, line(&[("D", "word", "about word")]));
}
