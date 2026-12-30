//! What a model gets of a page, and of what comes after looking for something on it, without a window:
//! `cargo run -p navi-browser --example page -- https://openlibrary.org "Dom Casmurro"`.

use std::sync::Arc;

use navi_browser::{Pages, find};
use navi_core::tools::internet::Internet;
use navi_core::tools::{ToolOutput, ToolSource};
use serde_json::{Value, json};

async fn does(pages: &Pages, name: &str, arguments: Value) -> ToolOutput {
    let Value::Object(arguments) = arguments else { return ToolOutput::failure("wrong arguments") };
    if let Some(why) = pages.danger(name, &arguments).await {
        println!("(it would ask: {why})");
    }
    pages.call(name, arguments).await
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut words = std::env::args().skip(1);
    let address = words.next().ok_or("which page?")?;
    let internet = Arc::new(Internet::default());
    internet.heard(&address);
    let profile = std::env::temp_dir().join("navi-exemplo");
    let pages = Pages::with(find(), profile, internet, true);
    let read = does(&pages, "open_page", json!({"address": address})).await;
    println!("{}", read.text);
    if let Some(wanted) = words.next() {
        let is_box = |line: &&str| line.contains("searchbox") || line.contains("textbox") || line.contains("combobox");
        let line = read.text.lines().find(is_box).ok_or("nowhere to write")?;
        let number: u64 = line[line.find('[').ok_or("no number")? + 1..].split(']').next().unwrap_or("").parse()?;
        let found = does(&pages, "write_on_page", json!({"element": number, "text": wanted, "enter": true})).await;
        println!("\n==========\n{}", found.text);
    }
    pages.close().await;
    Ok(())
}
