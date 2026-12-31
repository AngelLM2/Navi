//! For who sees badly, reads badly, or would rather listen: reading aloud, and making things larger. They
//! show nothing to the model and change nothing, so they are there without asking.

use std::sync::Arc;

use futures::future::BoxFuture;
use navi_core::tools::{Permission, ToolInfo, ToolOutput, ToolSource};
use serde_json::{Map, Value, json};
use tokio::sync::mpsc::UnboundedSender;

use crate::reading::{Reader, Step, What};
use crate::{Computer, Size};

pub const SERVER: &str = "Acessibilidade";

pub struct Access {
    pub reader: Reader,
    pub computer: Arc<Computer>,
    /// To change the size of Navi's own window.
    pub own_size: UnboundedSender<Size>,
}

impl Access {
    async fn read_aloud(&self, arguments: &Map<String, Value>) -> Result<String, String> {
        let text =
            |name: &str| arguments.get(name).and_then(Value::as_str).map(str::trim).filter(|text| !text.is_empty());
        let step = match text("do").unwrap_or("start") {
            "start" => None,
            "pause" => Some(Step::Pause),
            "go_on" => Some(Step::GoOn),
            "back" => Some(Step::Back),
            "skip" => Some(Step::Skip),
            "slower" => Some(Step::Slower),
            "faster" => Some(Step::Faster),
            "stop" => Some(Step::Stop),
            other => return Err(format!("“{other}” is not something it does")),
        };
        if let Some(step) = step {
            self.reader.step(step);
            return Ok("Done, if something was being read.".to_owned());
        }
        let what = if let Some(text) = text("text") {
            What::Text { title: String::new(), text: text.to_owned() }
        } else {
            let window = self.computer.context().await.ok_or("there is no active window: open one first")?.window;
            What::Window { window: window.id, from: text("from").map(str::to_owned) }
        };
        let paragraphs =
            arguments.get("paragraphs").and_then(Value::as_u64).and_then(|count| usize::try_from(count).ok());
        let first = self.reader.read(what, paragraphs.filter(|count| *count > 0)).await?;
        let first: String = first.chars().take(160).collect();
        Ok(format!(
            "It is being read aloud now, from “{first}”. It goes on by itself, and the person has the buttons to pause, \
             go back and stop. Do not write the text again: a word is enough."
        ))
    }

    async fn zoom(&self, arguments: &Map<String, Value>) -> ToolOutput {
        let text = |name: &str| arguments.get(name).and_then(Value::as_str).unwrap_or_default();
        let to = match text("to") {
            "larger" => Size::Larger,
            "smaller" => Size::Smaller,
            "normal" => Size::Normal,
            other => return ToolOutput::failure(format!("“{other}” is not a size: larger, smaller or normal")),
        };
        if text("what") == "navi" {
            // It fails only when Navi is closing.
            let _ = self.own_size.send(to);
            return ToolOutput::text("Navi's own window changed its size.");
        }
        let times = arguments.get("times").and_then(Value::as_u64).and_then(|times| u32::try_from(times).ok());
        self.computer.zoom(to, text("what") == "screen", times).await
    }
}

fn tool(name: &str, title: &str, description: &str, properties: Value, required: &[&str]) -> ToolInfo {
    let schema =
        json!({"type": "object", "properties": properties, "required": required, "additionalProperties": false});
    ToolInfo {
        title: title.to_owned(),
        permission: Permission::Free,
        judged: true,
        ..ToolInfo::new(SERVER, name, description, schema)
    }
}

impl ToolSource for Access {
    fn tools(&self) -> Vec<ToolInfo> {
        vec![
            tool(
                "read_aloud",
                "Ler em voz alta",
                "Reads aloud what is written in the window the person is in, scrolling it and marking the words as it goes; or a text of yours. \
                 Only when they ask to hear something. You do not need to see the window for it. \
                 For a text in another language, or in a picture, give your own words in `text`, in the person's language.",
                json!({
                    "do": {"type": "string", "enum": ["start", "pause", "go_on", "back", "skip", "slower", "faster", "stop"], "description": "start if not said"},
                    "from": {"type": "string", "description": "The first words of where to begin in the window; without it, from what they marked or have in sight"},
                    "paragraphs": {"type": "integer", "minimum": 1, "description": "So many and no more"},
                    "text": {"type": "string", "description": "This, in place of what is in the window"},
                }),
                &[],
            ),
            tool(
                "zoom",
                "Mudar o tamanho",
                "Makes what the person sees larger or smaller, for who has trouble seeing it: the page or document they are in, \
                 the whole screen, or Navi's own window.",
                json!({
                    "to": {"type": "string", "enum": ["larger", "smaller", "normal"]},
                    "what": {"type": "string", "enum": ["page", "screen", "navi"], "description": "page if not said"},
                    "times": {"type": "integer", "minimum": 1, "maximum": 10, "description": "How many steps, if not a little"},
                }),
                &["to"],
            ),
        ]
    }

    fn label(&self, name: &str, arguments: &Map<String, Value>) -> Option<String> {
        let text = |name: &str| arguments.get(name).and_then(Value::as_str).unwrap_or_default();
        let label = match (name, text("do"), text("to")) {
            ("read_aloud", "" | "start", _) => return None,
            ("read_aloud", "pause", _) => "Pausar a leitura",
            ("read_aloud", "go_on", _) => "Continuar a leitura",
            ("read_aloud", "back", _) => "Voltar na leitura",
            ("read_aloud", "skip", _) => "Pular um parágrafo",
            ("read_aloud", "slower", _) => "Ler mais devagar",
            ("read_aloud", "faster", _) => "Ler mais rápido",
            ("read_aloud", ..) => "Parar a leitura",
            ("zoom", _, "larger") => "Aumentar",
            ("zoom", _, "smaller") => "Diminuir",
            ("zoom", ..) => "Voltar ao tamanho normal",
            _ => return None,
        };
        Some(label.to_owned())
    }

    fn call(&self, name: &str, arguments: Map<String, Value>) -> BoxFuture<'_, ToolOutput> {
        let name = name.to_owned();
        Box::pin(async move {
            match name.as_str() {
                "read_aloud" => self.read_aloud(&arguments).await.map_or_else(ToolOutput::failure, ToolOutput::text),
                "zoom" => self.zoom(&arguments).await,
                _ => ToolOutput::failure("there is no such tool"),
            }
        })
    }
}
