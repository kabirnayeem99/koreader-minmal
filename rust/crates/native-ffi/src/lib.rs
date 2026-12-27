//! The C interface. Callers pass pointers with explicit lengths and own every buffer; nothing is
//! kept between calls. An output buffer must not overlap an input. A negative result is an error.
//! `lua/koreader-native.lua` declares the same functions and codes.

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::panic::{self, UnwindSafe};
use std::path::Path;
use std::slice;

use native_core::fingerprint::{self, fingerprint};
use native_core::fold::{self, fold};
use native_core::glob::Glob;

const ABI_VERSION: i32 = 1;

const BAD_ARGUMENT: i32 = -1;
const PANICKED: i32 = -2;
const UNREADABLE: i32 = -3;
const NOT_REGULAR: i32 = -4;
const READ_FAILED: i32 = -5;
const TOO_LONG: i32 = -6;

const MAX_PATH: usize = 4096;
/// Bounds the result of a fold, and the text and pattern of a match.
const MAX_TEXT: usize = 64 * 1024;

/// Zero in a build that aborts on panic, so that the Lua refuses to use it.
#[unsafe(no_mangle)]
pub extern "C" fn kn_abi_version() -> i32 {
    if cfg!(panic = "abort") {
        0
    } else {
        ABI_VERSION
    }
}

/// Writes the 32 hexadecimal digits of the file's fingerprint to `out` and returns 0.
///
/// # Safety
/// `path` must be readable for `path_len` bytes and `out` writable for `out_len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kn_partial_md5(
    path: *const u8,
    path_len: usize,
    out: *mut u8,
    out_len: usize,
) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract above; `input` checks null and the length.
        let path = unsafe { input(path, path_len, MAX_PATH) }?;
        // SAFETY: the same, for the output buffer.
        let out = unsafe { output(out, out_len) }?;
        let out = out.get_mut(..32).ok_or(BAD_ARGUMENT)?;
        match fingerprint(Path::new(OsStr::from_bytes(path))) {
            Ok(digest) => out.copy_from_slice(&digest),
            Err(fingerprint::Error::Open(_)) => return Err(UNREADABLE),
            Err(fingerprint::Error::NotRegular) => return Err(NOT_REGULAR),
            Err(fingerprint::Error::Read(_) | fingerprint::Error::Changed) => {
                return Err(READ_FAILED);
            }
        }
        Ok(0)
    })
}

/// Folds `text` for searching and returns the number of bytes written to `out`.
///
/// # Safety
/// `text` must be readable for `text_len` bytes and `out` writable for `out_len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kn_fold(
    text: *const u8,
    text_len: usize,
    case_sensitive: i32,
    out: *mut u8,
    out_len: usize,
) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract above; `input` checks null and the length.
        let text = unsafe { input(text, text_len, fold::MAX_INPUT) }?;
        // SAFETY: the same, for the output buffer.
        let out = unsafe { output(out, out_len) }?;
        match fold(text, case_sensitive != 0, out) {
            Ok(length) => i32::try_from(length).map_err(|_| TOO_LONG),
            Err(fold::Error::InputTooLong | fold::Error::OutputFull) => Err(TOO_LONG),
        }
    })
}

/// Returns 1 if the folded `pattern` (plain text, `*`, `?`) occurs in the folded `text`, else 0.
///
/// # Safety
/// `text` and `pattern` must be readable for their lengths.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kn_glob_match(
    text: *const u8,
    text_len: usize,
    pattern: *const u8,
    pattern_len: usize,
) -> i32 {
    guard(|| {
        // SAFETY: the caller's contract above; `input` checks null and the length.
        let text = unsafe { input(text, text_len, MAX_TEXT) }?;
        // SAFETY: the same, for the pattern.
        let pattern = unsafe { input(pattern, pattern_len, MAX_TEXT) }?;
        let text = str::from_utf8(text).map_err(|_| BAD_ARGUMENT)?;
        let pattern = str::from_utf8(pattern).map_err(|_| BAD_ARGUMENT)?;
        // A Lua pattern ends at its first NUL: leave that oddity to the Lua.
        if pattern.contains('\0') {
            return Err(BAD_ARGUMENT);
        }
        let glob = Glob::new(pattern).ok_or(TOO_LONG)?;
        Ok(i32::from(glob.matches(text)))
    })
}

#[cfg(feature = "panic-test")]
#[unsafe(no_mangle)]
pub extern "C" fn kn_test_panic() -> i32 {
    guard(|| panic!("deliberate panic"))
}

/// Keeps a panic from unwinding into LuaJIT. The host's panic hook is left alone.
fn guard(body: impl FnOnce() -> Result<i32, i32> + UnwindSafe) -> i32 {
    match panic::catch_unwind(body) {
        Ok(Ok(value) | Err(value)) => value,
        Err(_) => PANICKED,
    }
}

/// # Safety
/// A non-null `data` must be readable for `len` bytes, and not written while the slice lives.
unsafe fn input<'a>(data: *const u8, len: usize, max: usize) -> Result<&'a [u8], i32> {
    if data.is_null() {
        return Err(BAD_ARGUMENT);
    }
    if len > max {
        return Err(TOO_LONG);
    }
    // SAFETY: non-null, readable for `len` bytes by the caller's contract, `len` <= `max`, and
    // bytes need no alignment.
    Ok(unsafe { slice::from_raw_parts(data, len) })
}

/// # Safety
/// A non-null `data` must be writable for `len` bytes, and unaliased while the slice lives.
unsafe fn output<'a>(data: *mut u8, len: usize) -> Result<&'a mut [u8], i32> {
    if data.is_null() {
        return Err(BAD_ARGUMENT);
    }
    // SAFETY: non-null, writable for the length used by the caller's contract, which also rules out
    // aliasing; the length is capped far below `isize::MAX`.
    Ok(unsafe { slice::from_raw_parts_mut(data, len.min(MAX_TEXT)) })
}

#[cfg(test)]
mod tests {
    use std::ptr;

    use super::*;

    #[test]
    fn a_panic_is_caught() {
        assert_eq!(guard(|| panic!("caught")), PANICKED);
    }

    #[test]
    fn null_and_oversized_arguments_are_refused() {
        let mut out = [0; 32];
        // SAFETY: null is refused before use, and the other pointers match their lengths.
        unsafe {
            let path = ptr::null();
            assert_eq!(kn_partial_md5(path, 0, out.as_mut_ptr(), 32), BAD_ARGUMENT);
            assert_eq!(
                kn_fold(b"a".as_ptr(), 1, 0, ptr::null_mut(), 0),
                BAD_ARGUMENT
            );
            assert_eq!(
                kn_partial_md5(b"a".as_ptr(), 1, out.as_mut_ptr(), 31),
                BAD_ARGUMENT
            );
            let long = [b'a'; MAX_PATH + 1];
            let result = kn_partial_md5(long.as_ptr(), long.len(), out.as_mut_ptr(), 32);
            assert_eq!(result, TOO_LONG);
            assert_eq!(
                kn_glob_match(b"\xff".as_ptr(), 1, b"a".as_ptr(), 1),
                BAD_ARGUMENT
            );
        }
    }

    #[test]
    fn calls_work_through_pointers() {
        let mut out = [0; 8];
        // SAFETY: every pointer matches its length.
        unsafe {
            assert_eq!(kn_fold(b"AB".as_ptr(), 2, 0, out.as_mut_ptr(), 8), 2);
            assert_eq!(kn_glob_match(out.as_ptr(), 2, b"a?".as_ptr(), 2), 1);
            assert_eq!(kn_glob_match(out.as_ptr(), 2, b"".as_ptr(), 0), 1);
        }
    }
}
