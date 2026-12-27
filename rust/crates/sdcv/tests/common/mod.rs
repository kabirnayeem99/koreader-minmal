//! Builds small dictionaries in temporary folders and runs the program.

#![allow(dead_code)] // Each test file uses its own part of this.

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};

use miniz_oxide::deflate::core::{CompressorOxide, create_comp_flags_from_zip_params};
use miniz_oxide::deflate::stream::deflate;
use miniz_oxide::{MZFlush, deflate::compress_to_vec};

pub struct Folder(pub PathBuf);

impl Folder {
    pub fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("sdcv-test-{}-{number}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    pub fn read(&self, name: &str) -> Vec<u8> {
        fs::read(self.path(name)).unwrap()
    }

    pub fn write(&self, name: &str, bytes: impl AsRef<[u8]>) {
        let path = self.path(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn order(a: &str, b: &str) -> std::cmp::Ordering {
    a.to_ascii_lowercase()
        .cmp(&b.to_ascii_lowercase())
        .then_with(|| a.cmp(b))
}

/// What to build. `words` are headword and article; `synonyms` point at
/// headwords.
pub struct Dictionary<'a> {
    pub name: &'a str,
    pub words: Vec<(String, Vec<u8>)>,
    pub synonyms: Vec<(String, String)>,
    pub sequence: &'a str,
    pub wide: bool,
}

impl<'a> Dictionary<'a> {
    pub fn new(name: &'a str, words: &[&str]) -> Self {
        let article = |word: &str| (word.to_owned(), format!("about {word}").into_bytes());
        Self {
            name,
            words: words.iter().map(|word| article(word)).collect(),
            synonyms: Vec::new(),
            sequence: "h",
            wide: false,
        }
    }

    pub fn synonym(mut self, synonym: &str, word: &str) -> Self {
        self.synonyms.push((synonym.into(), word.into()));
        self
    }

    /// Writes `<stem>.ifo`, `.idx`, `.dict` and `.syn`.
    pub fn write(mut self, folder: &Folder, stem: &str) {
        self.words.sort_by(|a, b| order(&a.0, &b.0));
        self.synonyms.sort_by(|a, b| order(&a.0, &b.0));
        let (mut idx, mut data, mut syn) = (Vec::new(), Vec::new(), Vec::new());
        for (word, article) in &self.words {
            idx.extend_from_slice(word.as_bytes());
            idx.push(0);
            if self.wide {
                idx.extend_from_slice(&(data.len() as u64).to_be_bytes());
            } else {
                idx.extend_from_slice(&(data.len() as u32).to_be_bytes());
            }
            idx.extend_from_slice(&(article.len() as u32).to_be_bytes());
            data.extend_from_slice(article);
        }
        for (synonym, word) in &self.synonyms {
            let target = self
                .words
                .iter()
                .position(|entry| entry.0 == *word)
                .unwrap();
            syn.extend_from_slice(synonym.as_bytes());
            syn.push(0);
            syn.extend_from_slice(&(target as u32).to_be_bytes());
        }
        let mut ifo = format!(
            "StarDict's dict ifo file\nversion=3.0.0\nbookname={}\nwordcount={}\nidxfilesize={}\n",
            self.name,
            self.words.len(),
            idx.len()
        );
        if !self.synonyms.is_empty() {
            ifo += &format!("synwordcount={}\n", self.synonyms.len());
            folder.write(&format!("{stem}.syn"), syn);
        }
        if self.wide {
            ifo += "idxoffsetbits=64\n";
        }
        if !self.sequence.is_empty() {
            ifo += &format!("sametypesequence={}\n", self.sequence);
        }
        folder.write(&format!("{stem}.ifo"), ifo);
        folder.write(&format!("{stem}.idx"), idx);
        folder.write(&format!("{stem}.dict"), data);
    }
}

/// The offset table the original would save: one offset per `stride` entries.
pub fn cache(folder: &Folder, name: &str, trailer: usize, stride: usize) {
    let bytes = folder.read(name);
    let mut offsets = Vec::new();
    let (mut at, mut number) = (0, 0);
    while at < bytes.len() {
        if number % stride == 0 {
            offsets.push(at as u32);
        }
        at += bytes[at..].iter().position(|&b| b == 0).unwrap() + 1 + trailer;
        number += 1;
    }
    offsets.push(at as u32);
    let mut out = b"StarDict's Cache, Version: 0.2".to_vec();
    out.extend_from_slice(&0x51a4_d1c1_u32.to_le_bytes());
    out.extend(offsets.iter().flat_map(|offset| offset.to_le_bytes()));
    folder.write(&format!("{name}.oft"), out);
}

const GZIP: [u8; 10] = [0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 3];

pub fn gzip(bytes: &[u8]) -> Vec<u8> {
    let mut out = GZIP.to_vec();
    out.extend(compress_to_vec(bytes, 6));
    out.extend([0; 4]); // The checksum, which neither program looks at.
    out.extend((bytes.len() as u32).to_le_bytes());
    out
}

pub fn dictzip(bytes: &[u8], chunk_length: u16) -> Vec<u8> {
    let flags = create_comp_flags_from_zip_params(6, -15, 0);
    let mut compressor = Box::new(CompressorOxide::new(flags));
    let (mut sizes, mut data) = (Vec::new(), Vec::new());
    for chunk in bytes.chunks(usize::from(chunk_length)) {
        let mut out = vec![0; chunk.len() * 2 + 64];
        let result = deflate(&mut compressor, chunk, &mut out, MZFlush::Full);
        assert_eq!(result.bytes_consumed, chunk.len());
        sizes.push(result.bytes_written as u16);
        data.extend_from_slice(&out[..result.bytes_written]);
    }
    let mut table = Vec::new();
    for value in [1, chunk_length, sizes.len() as u16] {
        table.extend(value.to_le_bytes());
    }
    table.extend(sizes.iter().flat_map(|size| size.to_le_bytes()));
    let mut out = GZIP.to_vec();
    out[3] = 4 | 8; // An extra field and a file name.
    out.extend((table.len() as u16 + 4).to_le_bytes());
    out.extend(b"RA");
    out.extend((table.len() as u16).to_le_bytes());
    out.extend(table);
    out.extend(b"x.dict\0");
    out.extend(data);
    out.extend([3, 0, 0, 0, 0, 0]);
    out.extend((bytes.len() as u32).to_le_bytes());
    out
}

pub fn command(data: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_sdcv"));
    command
        .env_clear()
        .args(["--utf8-input", "--utf8-output", "--json-output"])
        .args(["--non-interactive", "--data-dir"])
        .arg(data)
        .stdin(Stdio::null());
    command
}

pub struct Run {
    pub status: i32,
    pub out: String,
    pub err: String,
}

pub fn finish(output: Output) -> Run {
    let err = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(!err.contains("panicked"), "{err}");
    Run {
        status: output.status.code().expect("ended by a signal"),
        out: String::from_utf8_lossy(&output.stdout).into_owned(),
        err,
    }
}

pub fn run<S: AsRef<OsStr>>(folder: &Folder, arguments: &[S]) -> Run {
    finish(command(&folder.0).args(arguments).output().unwrap())
}

/// The line printed for results given as dictionary, headword and article.
pub fn line(results: &[(&str, &str, &str)]) -> String {
    let results: Vec<String> = results
        .iter()
        .map(|(dict, word, article)| {
            format!("{{\"dict\": \"{dict}\",\"word\":\"{word}\",\"definition\":\"\\n{article}\"}}")
        })
        .collect();
    format!("[{}]\n", results.join(","))
}
