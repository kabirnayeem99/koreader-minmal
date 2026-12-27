//! Kashkol: the library screen and test page of an e-reader for the Kindle
//! Paperwhite 4.

pub mod app;
pub mod canvas;
pub mod desktop;
#[cfg(target_os = "linux")]
pub mod kindle;
pub mod library;
pub mod log;
pub mod picture;
pub mod screen_info;
pub mod screens;
pub mod text;
pub mod touch;
