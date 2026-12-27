//! The JSON reply, and ending quietly when nobody reads it any more: KOReader
//! cancels a lookup by closing the pipe.

use std::fmt;
use std::io::{self, BufWriter, ErrorKind, StdoutLock, Write};

use rustix::event::{PollFd, PollFlags, Timespec, poll};

/// Writes to stderr; unlike `eprintln!` it cannot panic.
pub fn warn(message: fmt::Arguments<'_>) {
    let _ = writeln!(io::stderr(), "sdcv: {message}");
}

/// Ends the process if the reading end of stdout has been closed. Called
/// during long searches, which write nothing that could fail.
pub fn stop_if_reader_gone() {
    let stdout = io::stdout();
    let mut fds = [PollFd::new(&stdout, PollFlags::OUT)];
    let now = Timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    let gone = PollFlags::ERR | PollFlags::HUP;
    if poll(&mut fds, Some(&now)).is_ok() && fds[0].revents().intersects(gone) {
        std::process::exit(1);
    }
}

fn check(result: io::Result<()>) {
    if let Err(error) = result {
        if error.kind() != ErrorKind::BrokenPipe {
            warn(format_args!("cannot write the result: {error}"));
        }
        std::process::exit(1);
    }
}

fn escape(out: &mut impl Write, mut text: &[u8]) -> io::Result<()> {
    let special = |byte: &u8| *byte < 0x20 || *byte == b'"' || *byte == b'\\';
    while let Some(at) = text.iter().position(special) {
        out.write_all(&text[..at])?;
        match text[at] {
            b'"' => out.write_all(b"\\\"")?,
            b'\\' => out.write_all(b"\\\\")?,
            8 => out.write_all(b"\\b")?,
            12 => out.write_all(b"\\f")?,
            b'\n' => out.write_all(b"\\n")?,
            b'\r' => out.write_all(b"\\r")?,
            b'\t' => out.write_all(b"\\t")?,
            control => write!(out, "\\u{control:04x}")?,
        }
        text = &text[at + 1..];
    }
    out.write_all(text)
}

/// One line per word: an array of results, written as they are found.
pub struct Reply<'a> {
    out: &'a mut BufWriter<StdoutLock<'static>>,
    any: bool,
}

impl<'a> Reply<'a> {
    pub fn new(out: &'a mut BufWriter<StdoutLock<'static>>) -> Self {
        Self { out, any: false }
    }

    pub fn add(&mut self, dictionary: &[u8], word: &[u8], definition: &[u8]) {
        let separator: &[u8] = if self.any { b"," } else { b"[" };
        self.any = true;
        let out = &mut *self.out;
        check((|| {
            out.write_all(separator)?;
            out.write_all(b"{\"dict\": \"")?;
            escape(out, dictionary)?;
            out.write_all(b"\",\"word\":\"")?;
            escape(out, word)?;
            out.write_all(b"\",\"definition\":\"")?;
            escape(out, definition)?;
            out.write_all(b"\"}")
        })());
    }

    /// Ends the line and reports whether it held any result.
    pub fn finish(self) -> bool {
        let end: &[u8] = if self.any { b"]\n" } else { b"[]\n" };
        check(self.out.write_all(end).and_then(|()| self.out.flush()));
        self.any
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn escapes_like_the_original() {
        let mut out = Vec::new();
        super::escape(&mut out, b"a\"\\\x08\x0c\n\r\t\x0b\x1f\x7f/\xff").unwrap();
        assert_eq!(out, b"a\\\"\\\\\\b\\f\\n\\r\\t\\u000b\\u001f\x7f/\xff");
    }
}
