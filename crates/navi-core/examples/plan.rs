//! Asks Claude Code or Codex as Navi does, by the plan it is signed in with:
//! `cargo run -p navi-core --example plan -- claude-code "oi"`. Without a question, only how much is used.

use navi_core::ai::agent::{Event, Work, answer};
use navi_core::ai::chat::Target;
use navi_core::ai::limits;
use navi_core::ai::program::{Plan, Program};
use navi_core::ai::provider::Provider;
use navi_core::tools::Toolbox;
use navi_core::tools::own::Own;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut words = std::env::args().skip(1);
    let which = words.next().unwrap_or_default();
    let program = Program::ALL.into_iter().find(|program| program.id() == which).ok_or("claude-code or codex?")?;
    let path = program.find().ok_or("it is not on this computer")?;
    println!("{} at {}", program.name(), path.display());
    println!("signed in: {:?}", program.is_signed_in(&path).await);
    let plan = Plan { program, path, folder: std::env::temp_dir().join("navi-exemplo") };
    for meter in limits::of(&plan).await {
        println!("{}: {}%", meter.name, meter.used);
    }
    let Some(question) = words.next() else { return Ok(()) };
    let provider = if program == Program::ClaudeCode { Provider::Claude } else { Provider::OpenAi };
    let work = Work {
        target: Target { provider, plan: Some(plan), ..Target::default() },
        system: "You are Navi, an assistant. Be brief.".to_owned(),
        messages: vec![genai::chat::ChatMessage::user(question)],
        toolbox: Toolbox::new(
            &[std::sync::Arc::new(Own { remembers: true, ..Own::default() })],
            &[],
            Default::default(),
        ),
        ..Work::default()
    };
    let (events, mut news) = tokio::sync::mpsc::unbounded_channel();
    let answering = tokio::spawn(answer(work, events));
    while let Some(event) = news.recv().await {
        match event {
            Event::Piece(piece) => print!("{piece}"),
            Event::ToolStarted(tool) => println!("\n> {} ({})", tool.title, tool.server),
            // Nobody is here to say yes.
            Event::Question(question) => println!("\n? {}", question.title),
            _ => {}
        }
    }
    match answering.await? {
        Ok(report) => println!("\n\n{:?}, thread {:?}, tokens {:?}", report.ending, report.thread, report.tokens),
        Err(error) => println!("\n{error:?}\n{error}"),
    }
    Ok(())
}
