//! Navi's window. `app` runs it, `view` turns what navi-core knows into what the window shows, and
//! `desktop` is all that depends on Windows.

pub mod app;
mod desktop;
mod ear;
mod hotkey;
pub mod view;

/// Given to the program when Windows opens it: it comes as the character, without its window.
pub const QUIETLY: &str = "--quieto";

/// Given to the new one, when it takes the place of another.
pub const UPDATED: &str = "--atualizado";

/// Given to a program that came to take the place of this one: it says its version and leaves. Then it is known that
/// it runs on this computer.
pub const TELLS: &str = "--versao";

pub mod ui {
    #![allow(clippy::all, clippy::unwrap_used)]
    slint::include_modules!();
}
