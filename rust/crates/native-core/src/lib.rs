//! Book fingerprints and search text handling, compatible with KOReader's, so that a reader built on
//! this crate identifies books and finds names the same way.

pub mod fingerprint;
pub mod fold;
mod fold_table;
pub mod glob;
mod md5;
