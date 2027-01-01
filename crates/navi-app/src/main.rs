// No console window beside Navi.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() -> Result<(), Box<dyn std::error::Error>> {
    if std::env::args().nth(1).is_some_and(|word| word == navi_app::TELLS) {
        println!("{}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    navi_app::app::run()
}
