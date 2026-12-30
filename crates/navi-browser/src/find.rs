//! Which browser to use: the one the person uses, if it can be driven; or another they have.

use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub name: &'static str,
    pub path: PathBuf,
}

/// The name, its program on Windows, and its folder under the places where programs are installed. All
/// of them are made of Chromium and take the same commands; Firefox is not.
#[cfg(windows)]
const KNOWN: &[(&str, &str, &str)] = &[
    ("Chrome", "chrome.exe", r"Google\Chrome\Application"),
    ("Brave", "brave.exe", r"BraveSoftware\Brave-Browser\Application"),
    ("Edge", "msedge.exe", r"Microsoft\Edge\Application"),
    ("Vivaldi", "vivaldi.exe", r"Vivaldi\Application"),
    ("Opera", "opera.exe", r"Programs\Opera"),
    ("Opera GX", "opera.exe", r"Programs\Opera GX"),
    ("Chromium", "chrome.exe", r"Chromium\Application"),
];

#[cfg(windows)]
pub fn find() -> Option<Found> {
    let usual = usual_browser().and_then(|path| known(&path));
    usual.or_else(|| {
        let places: Vec<PathBuf> = ["ProgramFiles", "ProgramFiles(x86)", "LocalAppData"]
            .iter()
            .filter_map(|place| std::env::var_os(place).map(PathBuf::from))
            .collect();
        KNOWN.iter().find_map(|(name, program, folder)| {
            let path = places.iter().map(|place| place.join(folder).join(program)).find(|path| path.is_file())?;
            Some(Found { name, path })
        })
    })
}

#[cfg(windows)]
fn known(path: &Path) -> Option<Found> {
    let program = path.file_name()?.to_str()?.to_lowercase();
    let whole = path.to_str()?.to_lowercase();
    // Opera's shortcut goes through its launcher.
    let path = if program == "launcher.exe" { path.with_file_name("opera.exe") } else { path.to_owned() };
    let program = path.file_name()?.to_str()?.to_lowercase();
    let same = KNOWN.iter().filter(|(_, other, _)| *other == program);
    // Chrome and Chromium, Opera and Opera GX, have programs with the same name.
    let best =
        same.max_by_key(|(_, _, folder)| if whole.contains(&folder.to_lowercase()) { folder.len() } else { 0 })?;
    path.is_file().then(|| Found { name: best.0, path: path.clone() })
}

/// The program that opens an `https` link.
#[cfg(windows)]
#[allow(unsafe_code)]
fn usual_browser() -> Option<PathBuf> {
    use windows::Win32::UI::Shell::{ASSOCF_NONE, ASSOCSTR_EXECUTABLE, AssocQueryStringW};
    use windows::core::{PWSTR, w};
    let mut buffer = [0u16; 1024];
    let mut size = buffer.len() as u32;
    // SAFETY: `size` is the size of `buffer`, and both outlive the call.
    let asked = unsafe {
        AssocQueryStringW(
            ASSOCF_NONE,
            ASSOCSTR_EXECUTABLE,
            w!("https"),
            w!("open"),
            Some(PWSTR(buffer.as_mut_ptr())),
            &raw mut size,
        )
    };
    asked.ok().ok()?;
    let end = buffer.iter().position(|letter| *letter == 0)?;
    Some(PathBuf::from(String::from_utf16_lossy(&buffer[..end])))
}

#[cfg(target_os = "macos")]
pub fn find() -> Option<Found> {
    const KNOWN: &[(&str, &str)] = &[
        ("Chrome", "Google Chrome"),
        ("Brave", "Brave Browser"),
        ("Edge", "Microsoft Edge"),
        ("Vivaldi", "Vivaldi"),
        ("Opera", "Opera"),
        ("Chromium", "Chromium"),
    ];
    KNOWN.iter().find_map(|(name, app)| {
        let path = Path::new("/Applications").join(format!("{app}.app/Contents/MacOS/{app}"));
        path.is_file().then_some(Found { name, path })
    })
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn find() -> Option<Found> {
    const KNOWN: &[(&str, &str)] = &[
        ("Chrome", "google-chrome"),
        ("Chromium", "chromium"),
        ("Brave", "brave-browser"),
        ("Edge", "microsoft-edge"),
    ];
    let folders = ["/usr/bin", "/usr/local/bin", "/snap/bin"];
    KNOWN.iter().find_map(|(name, program)| {
        let path = folders.iter().map(|folder| Path::new(folder).join(program)).find(|path| path.is_file())?;
        Some(Found { name, path })
    })
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn this_windows_has_one() {
        let found = find().expect("Edge comes with Windows");
        assert!(found.path.is_file(), "{found:?}");
        println!("{found:?}, and the usual one is {:?}", usual_browser());
    }
}
