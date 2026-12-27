//! Checks that a Rust program runs on the Kindle, and times random reads of a file.
//!
//! Usage: `kindle-probe [FILE]`. It only reads, and never writes to disk.

use std::env;
use std::ffi::OsStr;
use std::fs::{self, File};
use std::io;
use std::os::unix::fs::FileExt;
use std::process::ExitCode;
use std::time::{Duration, Instant};

const READS: u32 = 500;
const BLOCK: usize = 4096;

fn main() -> ExitCode {
    println!("Rust runs here: {} {}", env::consts::ARCH, env::consts::OS);
    print_matching("/proc/version", "");
    print_matching("/proc/meminfo", "MemTotal");
    print_matching("/proc/meminfo", "MemAvailable");

    if let Some(path) = env::args_os().nth(1) {
        match time_random_reads(&path) {
            Ok(elapsed) => println!(
                "{READS} random {BLOCK}-byte reads: {elapsed:?} total, {:?} each",
                elapsed / READS
            ),
            Err(error) => {
                eprintln!("cannot read {}: {error}", path.display());
                return ExitCode::FAILURE;
            }
        }
    }

    print_matching("/proc/self/status", "VmHWM");
    ExitCode::SUCCESS
}

/// Prints the lines of `path` that start with `prefix`.
fn print_matching(path: &str, prefix: &str) {
    match fs::read_to_string(path) {
        Ok(text) => text
            .lines()
            .filter(|line| line.starts_with(prefix))
            .for_each(|line| println!("{line}")),
        Err(error) => eprintln!("cannot read {path}: {error}"),
    }
}

/// Reads blocks from scattered offsets, as a dictionary lookup does.
fn time_random_reads(path: &OsStr) -> io::Result<Duration> {
    let file = File::open(path)?;
    let blocks = (file.metadata()?.len() / BLOCK as u64).max(1);
    let mut buffer = [0_u8; BLOCK];
    let mut state = 0x9E37_79B9_7F4A_7C15_u64;

    let start = Instant::now();
    for _ in 0..READS {
        // Xorshift: a repeatable spread of offsets is enough here.
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        file.read_at(&mut buffer, (state % blocks) * BLOCK as u64)?;
    }
    Ok(start.elapsed())
}
