//! A question from the terminal, with Navi's own tools and no window:
//! `cargo run -p navi-core --example ask -- gemini "qual a cotação do dólar?"`, with the key in
//! `GEMINI_API_KEY`. `NAVI_ENDPOINT` asks somewhere else. What would be asked of the person is refused.

use std::collections::BTreeSet;
use std::io::Write as _;
use std::sync::Arc;

use navi_core::ai::agent::{Decision, Event, Work, answer};
use navi_core::ai::chat::Target;
use navi_core::ai::conversation::Conversation;
use navi_core::ai::prompt::{self, Told};
use navi_core::ai::provider::Provider;
use navi_core::data::skills;
use navi_core::tools::internet::Internet;
use navi_core::tools::own::Own;
use navi_core::tools::{ToolSource, Toolbox};
use tokio::sync::mpsc;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut words = std::env::args().skip(1);
    let who = words.next().ok_or("who, and what?")?;
    let question = words.collect::<Vec<_>>().join(" ");
    let provider = Provider::ALL.into_iter().find(|provider| provider.id() == who).ok_or("claude, openai or gemini")?;
    let pair = provider.pair(&[]).ok_or("only the ones in the cloud")?;
    let endpoint = std::env::var("NAVI_ENDPOINT").ok();
    let key = provider.key_variable().and_then(|variable| std::env::var(variable).ok());
    let target = Target { provider, model: pair.light, strong: Some(pair.strong), key, endpoint, plan: None };

    let internet = Arc::new(Internet::default());
    internet.heard(&question);
    let skills = skills::all(None);
    let system = prompt::system(&Told { skills: skills::told(&skills), ..Told::default() });
    let own = Own { skills, remembers: true, ..Own::default() };
    let sources: [Arc<dyn ToolSource>; 2] = [Arc::new(own), internet];
    let toolbox = Toolbox::new(&sources, &[], BTreeSet::new());
    let mut conversation = Conversation::default();
    conversation.ask(&question, Vec::new());
    let messages = conversation.messages(&target.model);
    let (events, mut news) = mpsc::unbounded_channel();
    let answering = tokio::spawn(answer(Work { target, system, messages, toolbox, ..Work::default() }, events));
    while let Some(event) = news.recv().await {
        match event {
            Event::Piece(piece) => {
                print!("{piece}");
                std::io::stdout().flush()?;
            }
            Event::ToolStarted(tool) => println!("\n  > {} [{}]", tool.title, tool.server),
            Event::Handed { why, model } => println!("\n  > {why}: {model}"),
            Event::Question(question) => {
                println!("\n  ? {}: refused", question.title);
                question.answer.send(Decision::No).map_err(|_| "nobody waits for it")?;
            }
            Event::ToolEnded(..) | Event::Outside | Event::ToolDoing(..) | Event::Changed(_) | Event::Learned(_) => {}
            Event::Said { who, text } => println!("\n[{who}] {text}"),
        }
    }
    let report = answering.await??;
    println!("\n\n({}, {:?})", report.model, report.ending);
    Ok(())
}
