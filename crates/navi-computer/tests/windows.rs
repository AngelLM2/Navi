//! The real hands, on a real Windows with someone logged in. It opens Notepad and types, so it runs only
//! when asked: `cargo test -p navi-computer --test windows -- --ignored --nocapture`.
#![cfg(windows)]

use std::process::Command;
use std::time::Duration;

use navi_computer::Computer;
use navi_core::tools::{ToolOutput, ToolSource};
use serde_json::{Value, json};

async fn call(computer: &Computer, name: &str, arguments: Value) -> ToolOutput {
    let Value::Object(arguments) = arguments else { panic!("an object") };
    let danger = computer.danger(name, &arguments).await;
    let output = computer.call(name, arguments).await;
    if let Some(danger) = danger {
        println!("(asked: {danger})");
    }
    println!("--- {name}\n{}", output.text.chars().take(1500).collect::<String>());
    output
}

/// Each step of reading a selection, for when it fails somewhere no one can look.
fn why_no_selection() {
    use uiautomation::UIAutomation;
    use uiautomation::patterns::{UITextPattern, UIValuePattern};
    let element = UIAutomation::new().and_then(|automation| automation.get_focused_element()).expect("a focus");
    println!("focus: {element:?}, window {:?}", element.get_native_window_handle());
    println!("value: {:?}", element.get_pattern::<UIValuePattern>().and_then(|pattern| pattern.get_value()));
    match element.get_pattern::<UITextPattern>().and_then(|pattern| pattern.get_selection()) {
        Ok(ranges) => println!("ranges: {:?}", ranges.iter().map(|range| range.get_text(-1)).collect::<Vec<_>>()),
        Err(error) => println!("no ranges: {error}"),
    }
}

#[tokio::test]
#[ignore = "opens Notepad and uses the keyboard"]
async fn writes_in_notepad_and_reads_it_back() {
    let computer = Computer::new().expect("hands");
    let opened = call(&computer, "open", json!({"what": "Notepad"})).await;
    assert!(!opened.failed);
    std::thread::sleep(Duration::from_secs(3));

    let windows = call(&computer, "list_windows", json!({})).await;
    assert!(windows.text.to_lowercase().contains("notepad"));
    assert!(!call(&computer, "switch_to_window", json!({"window": "notepad"})).await.failed);

    let text = "Olá, Navi! Ação e coração: 100% \"certo\".\nSegunda linha.";
    assert!(!call(&computer, "type_text", json!({"text": text})).await.failed);
    let read = call(&computer, "read_window", json!({})).await;
    assert!(read.text.contains("Ação e coração: 100%") && read.text.contains("Segunda linha."), "it is not there");

    let picture = call(&computer, "look_at_screen", json!({})).await;
    assert_eq!(picture.pictures.len(), 1, "a picture of the window");
    let picture = call(&computer, "look_at_screen", json!({"whole_screen": true})).await;
    assert_eq!(picture.pictures.len(), 1, "a picture of the screen");

    assert!(!call(&computer, "press_keys", json!({"keys": "ctrl+a"})).await.failed);
    let context = computer.context().await.expect("a context");
    println!("{context:?}");
    if context.selection.is_none() {
        why_no_selection();
    }
    assert_eq!(context.window.app.to_lowercase(), "notepad");
    assert!(context.selection.expect("a selection").contains("Segunda linha."));

    let Value::Object(enter) = json!({"keys": "enter"}) else { unreachable!() };
    assert!(computer.danger("press_keys", &enter).await.is_some(), "Enter outside a search is asked about");
    let _ = Command::new("taskkill").args(["/f", "/im", "notepad.exe"]).status();
}
