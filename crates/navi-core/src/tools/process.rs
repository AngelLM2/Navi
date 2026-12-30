//! Starting other programs without a console window, and ending all of what they started.

use std::path::Path;
use std::process::Stdio;

use tokio::process::{Child, Command};

use crate::ai::provider::Provider;

/// Without a window of its own, and without the keys of the providers: those are Navi's, and a program
/// has only what is given to it.
pub(crate) fn quiet(program: &Path) -> Command {
    let mut command = Command::new(program);
    for variable in Provider::ALL.into_iter().filter_map(Provider::key_variable) {
        command.env_remove(variable);
    }
    command.kill_on_drop(true);
    #[cfg(windows)]
    command.creation_flags(NO_CONSOLE_WINDOW);
    command
}

#[cfg(windows)]
const NO_CONSOLE_WINDOW: u32 = 0x0800_0000;

/// A program that ends when nobody holds it any more, with the ones it started: on Windows what npm
/// installs is a small script that starts the real one.
pub(crate) struct Running(pub Child);

impl Running {
    pub fn start(mut command: Command) -> std::io::Result<Self> {
        command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        command.spawn().map(Self)
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        #[cfg(windows)]
        if let Some(id) = self.0.id() {
            use std::os::windows::process::CommandExt;
            // Without it, only the script would end.
            let _ = std::process::Command::new("taskkill")
                .args(["/PID", &id.to_string(), "/T", "/F"])
                .creation_flags(NO_CONSOLE_WINDOW)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
        let _ = self.0.start_kill();
    }
}
