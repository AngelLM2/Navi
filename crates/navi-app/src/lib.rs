//! Navi's window. `app` runs it, `view` turns what navi-core knows into what the window shows, and
//! `desktop` is all that depends on Windows.

pub mod app;
mod desktop;
mod ear;
mod hotkey;
pub mod view;

/// Given to the program when Windows opens it: it comes as the character, without its window.
pub const QUIETLY: &str = "--quieto";

pub mod ui {
    #![allow(clippy::all, clippy::unwrap_used)]
    slint::include_modules!();
}
