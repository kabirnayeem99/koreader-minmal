//! A book's identifier: the MD5 of 1 KiB samples at growing offsets (KOReader's `partialMD5`).

use std::fs::File;
use std::io::{self, ErrorKind};
use std::os::unix::fs::FileExt;
use std::path::Path;

use crate::md5::Md5;

const SAMPLE: usize = 1024;

/// KOReader computes `lshift(1024, 2 * i)` for `i` from -1 to 10. LuaJIT masks the shift count to
/// five bits, so the first offset (a shift by -2, that is 30) overflows to 0.
const OFFSETS: [u64; 12] = [
    0,
    1 << 10,
    1 << 12,
    1 << 14,
    1 << 16,
    1 << 18,
    1 << 20,
    1 << 22,
    1 << 24,
    1 << 26,
    1 << 28,
    1 << 30,
];

#[derive(Debug)]
pub enum Error {
    /// The file cannot be opened.
    Open(io::Error),
    /// A directory, pipe or device.
    NotRegular,
    /// Reading failed. No digest of the part that was read is given.
    Read(io::Error),
    /// The file's size moved, or a read ended before the size said it would.
    Changed,
}

/// Positioned reads, so that tests can inject the faults a real device produces.
trait ReadAt {
    fn read_at(&self, buffer: &mut [u8], offset: u64) -> io::Result<usize>;
    fn len(&self) -> io::Result<u64>;
}

impl ReadAt for File {
    fn read_at(&self, buffer: &mut [u8], offset: u64) -> io::Result<usize> {
        FileExt::read_at(self, buffer, offset)
    }

    fn len(&self) -> io::Result<u64> {
        Ok(self.metadata()?.len())
    }
}

/// The fingerprint of the file at `path`, as 32 lowercase hexadecimal digits.
pub fn fingerprint(path: &Path) -> Result<[u8; 32], Error> {
    let file = File::open(path).map_err(Error::Open)?;
    if !file.metadata().map_err(Error::Read)?.is_file() {
        return Err(Error::NotRegular);
    }
    digest(&file)
}

fn digest(source: &impl ReadAt) -> Result<[u8; 32], Error> {
    let length = source.len().map_err(Error::Read)?;
    let mut md5 = Md5::new();
    let mut buffer = [0; SAMPLE];
    for offset in OFFSETS {
        let read = read_sample(source, &mut buffer, offset).map_err(Error::Read)?;
        let expected = length.saturating_sub(offset).min(SAMPLE as u64);
        if read as u64 != expected {
            return Err(Error::Changed);
        }
        if read == 0 {
            break;
        }
        md5.update(&buffer[..read]);
    }
    if source.len().map_err(Error::Read)? != length {
        return Err(Error::Changed);
    }
    Ok(md5.finish_hex())
}

/// Fills `buffer` from `offset` until it is full or the file ends.
fn read_sample(source: &impl ReadAt, buffer: &mut [u8], offset: u64) -> io::Result<usize> {
    let mut filled = 0;
    while filled < buffer.len() {
        match source.read_at(&mut buffer[filled..], offset + filled as u64) {
            Ok(0) => break,
            Ok(count) => filled += count,
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    Ok(filled)
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::ffi::OsStr;
    use std::fs;
    use std::os::unix::ffi::OsStrExt;
    use std::path::PathBuf;

    use super::*;

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("native-core-{}-{name}", std::process::id()));
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// An in-memory file that misbehaves on request.
    #[derive(Default)]
    struct Faulty {
        data: Vec<u8>,
        chunk: usize,
        interrupt_every_other: bool,
        fail_from: Option<u64>,
        shrunk_to: Option<usize>,
        reported_later: Option<u64>,
        calls: Cell<usize>,
        length_calls: Cell<usize>,
    }

    impl ReadAt for Faulty {
        fn read_at(&self, buffer: &mut [u8], offset: u64) -> io::Result<usize> {
            self.calls.set(self.calls.get() + 1);
            if self.interrupt_every_other && self.calls.get() % 2 == 1 {
                return Err(ErrorKind::Interrupted.into());
            }
            if self.fail_from.is_some_and(|from| offset >= from) {
                return Err(io::Error::other("I/O error"));
            }
            let end = self.shrunk_to.unwrap_or(self.data.len());
            let rest = &self.data[(offset as usize).min(end)..end];
            let count = rest.len().min(buffer.len()).min(self.chunk);
            buffer[..count].copy_from_slice(&rest[..count]);
            Ok(count)
        }

        fn len(&self) -> io::Result<u64> {
            self.length_calls.set(self.length_calls.get() + 1);
            let later = self.reported_later.filter(|_| self.length_calls.get() > 1);
            Ok(later.unwrap_or(self.data.len() as u64))
        }
    }

    fn healthy() -> Faulty {
        Faulty {
            data: (0..70_000).map(|i| (i % 251) as u8).collect(),
            chunk: usize::MAX,
            ..Faulty::default()
        }
    }

    #[test]
    fn interrupted_and_short_reads_change_nothing() {
        let expected = digest(&healthy()).unwrap();
        let rough = Faulty {
            chunk: 7,
            interrupt_every_other: true,
            ..healthy()
        };
        assert_eq!(digest(&rough).unwrap(), expected);
    }

    #[test]
    fn a_read_error_halfway_gives_no_digest() {
        let failing = Faulty {
            fail_from: Some(4096),
            ..healthy()
        };
        assert!(matches!(digest(&failing), Err(Error::Read(_))));
    }

    #[test]
    fn a_file_that_shrinks_or_grows_gives_no_digest() {
        for end in [0, 1000, 4096, 5000, 66_000] {
            let shrunk = Faulty {
                shrunk_to: Some(end),
                ..healthy()
            };
            assert!(matches!(digest(&shrunk), Err(Error::Changed)), "{end}");
        }
        let grown = Faulty {
            reported_later: Some(80_000),
            ..healthy()
        };
        assert!(matches!(digest(&grown), Err(Error::Changed)));
    }

    #[test]
    fn paths_that_are_not_readable_files() {
        let scratch = Scratch::new("paths");
        let open = |path: &Path| matches!(fingerprint(path), Err(Error::Open(_)));
        assert!(open(&scratch.0.join("missing")));
        assert!(open(Path::new("")));
        assert!(open(Path::new(OsStr::from_bytes(b"/tmp/a\0b"))));
        assert!(open(&scratch.0.join("x".repeat(5000))));
        assert!(matches!(fingerprint(&scratch.0), Err(Error::NotRegular)));
    }

    #[test]
    fn names_are_bytes() {
        let scratch = Scratch::new("names");
        // Bengali with a precomposed and a decomposed nukta letter, and Urdu.
        for name in ["\u{9DF}.epub", "\u{9AF}\u{9BC}.pdf", "\u{6A9}\u{6CC}.epub"] {
            let path = scratch.0.join(name);
            fs::write(&path, b"abc").unwrap();
            assert_eq!(
                &fingerprint(&path).unwrap(),
                b"900150983cd24fb0d6963f7d28e17f72"
            );
        }
        // Not UTF-8. Some filesystems (APFS) refuse to create such a name.
        let path = scratch.0.join(OsStr::from_bytes(b"\xff\xfe.epub"));
        if fs::write(&path, b"abc").is_ok() {
            assert_eq!(
                &fingerprint(&path).unwrap(),
                b"900150983cd24fb0d6963f7d28e17f72"
            );
        }
    }

    #[test]
    fn a_file_larger_than_two_gibibytes() {
        let scratch = Scratch::new("large");
        let path = scratch.0.join("large");
        // Sparse: every sample is zeros, and the last offset (1 GiB) is inside the file.
        File::create(&path).unwrap().set_len(3 << 30).unwrap();
        let mut md5 = Md5::new();
        md5.update(&[0; 12 * SAMPLE]);
        assert_eq!(fingerprint(&path).unwrap(), md5.finish_hex());
    }
}
