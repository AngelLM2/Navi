//! Navi's window. `app` runs it, `view` turns what navi-core knows into what the window shows, and
//! `desktop` is all that depends on Windows.

pub mod app;
mod desktop;
mod ear;
mod hotkey;
pub mod view;

pub mod ui {
    #![allow(clippy::all, clippy::unwrap_used)]
    slint::include_modules!();
}
