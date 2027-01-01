//! Navi's own tools that need neither the screen nor the internet: remembering, routines, skills, tables.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use futures::future::BoxFuture;
use serde_json::{Map, Value, json};
use tokio::sync::mpsc::UnboundedSender;

use crate::data::guides::Guides;
use crate::data::lessons::{Lessons, PROJECTS};
use crate::data::memory::Memory;
use crate::data::places::Places;
use crate::data::routines::{Routine, Routines, Step};
use crate::data::skills::{self, Skill};
use crate::data::store::lock;
use crate::tools::{Permission, ToolInfo, ToolOutput, ToolSource, kits};

const SERVER: &str = "Navi";

#[derive(Default)]
pub struct Own {
    pub memory: Arc<Mutex<Memory>>,
    pub routines: Arc<Mutex<Routines>>,
    pub skills: Vec<Skill>,
    /// The person may not want it to remember.
    pub remembers: bool,
    pub lessons: Arc<Mutex<Lessons>>,
    pub places: Arc<Mutex<Places>>,
    /// Where tables are written, if there is a place for them.
    pub tables: Option<PathBuf>,
    pub guides: Arc<Mutex<Guides>>,
    /// Begins the lesson with this name; nothing where there is nobody to take the person through it.
    pub teach: Option<UnboundedSender<String>>,
}

/// The folder the person finds them in: `Documentos/Navi`.
pub fn tables_folder() -> Option<PathBuf> {
    Some(directories::UserDirs::new()?.document_dir()?.join("Navi"))
}

fn tool(name: &str, title: &str, description: &str, properties: Value, required: &[&str]) -> ToolInfo {
    let schema =
        json!({"type": "object", "properties": properties, "required": required, "additionalProperties": false});
    ToolInfo {
        title: title.to_owned(),
        permission: Permission::Free,
        lasting: true,
        judged: true,
        ..ToolInfo::new(SERVER, name, description, schema)
    }
}

fn text<'a>(arguments: &'a Map<String, Value>, name: &str) -> &'a str {
    arguments.get(name).and_then(Value::as_str).unwrap_or_default().trim()
}

fn routine(arguments: &Map<String, Value>) -> Result<Routine, String> {
    let open = arguments.get("open").and_then(Value::as_array);
    let list = |name: &str| arguments.get(name).cloned().filter(|value| !value.is_null()).unwrap_or_else(|| json!([]));
    let steps: Vec<Step> = serde_json::from_value(list("steps")).map_err(|error| format!("“steps”: {error}"))?;
    let items = serde_json::from_value(list("items")).map_err(|error| format!("“items”: {error}"))?;
    Ok(Routine {
        name: text(arguments, "name").to_owned(),
        open: open.into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect(),
        steps,
        items,
        ask: text(arguments, "ask").to_owned(),
        when: text(arguments, "when").to_owned(),
        last: None,
    })
}

/// A table that Excel in Portuguese opens right: with `;` and the mark that says the accents are UTF-8.
fn table(columns: &[Value], rows: &[Value]) -> String {
    let cell = |value: &Value| {
        let text = match value {
            Value::String(text) => text.clone(),
            Value::Null => String::new(),
            // With a dot, Excel in Portuguese takes 1.234 for a thousand and something.
            Value::Number(number) => number.to_string().replace('.', ","),
            other => other.to_string(),
        };
        // Excel would run what begins like this, and a page may have written it.
        let number = text.replace(',', ".").parse::<f64>().is_ok();
        let formula = text.starts_with(['=', '+', '-', '@', '\t', '\r']) && !number;
        let text = if formula { format!("'{text}") } else { text };
        if text.contains([';', '"', '\n', '\r']) { format!("\"{}\"", text.replace('"', "\"\"")) } else { text }
    };
    let line = |cells: &[Value]| cells.iter().map(cell).collect::<Vec<_>>().join(";");
    let mut said = format!("\u{FEFF}{}\r\n", line(columns));
    for row in rows {
        let _ = write!(said, "{}\r\n", line(row.as_array().map_or(&[], Vec::as_slice)));
    }
    said
}

/// Beside the ones there are, never over them.
fn write_table(folder: &Path, name: &str, text: &str) -> std::io::Result<PathBuf> {
    let name: String = name
        .chars()
        .map(|c| if c.is_alphanumeric() || matches!(c, ' ' | '-' | '_') { c } else { '-' })
        .take(80)
        .collect();
    let name = if name.trim().is_empty() { "tabela" } else { name.trim() };
    std::fs::create_dir_all(folder)?;
    let mut number = 1;
    loop {
        let end = if number == 1 { String::new() } else { format!(" {number}") };
        let path = folder.join(format!("{name}{end}.csv"));
        match std::fs::File::create_new(&path) {
            Ok(mut file) => {
                std::io::Write::write_all(&mut file, text.as_bytes())?;
                return Ok(path);
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists && number < 1000 => number += 1,
            Err(error) => return Err(error),
        }
    }
}

impl Own {
    fn run(&self, name: &str, arguments: &Map<String, Value>) -> Result<String, String> {
        match name {
            "remember" => {
                let id = lock(&self.memory).add(text(arguments, "fact"))?;
                Ok(format!("Kept, number {id}."))
            }
            "forget" => {
                let id = arguments.get("number").and_then(Value::as_u64).and_then(|id| u32::try_from(id).ok());
                match lock(&self.memory).remove(id.unwrap_or_default()) {
                    Ok(Some(fact)) => Ok(format!("Forgotten: {}", fact.text)),
                    Ok(None) => Err("there is nothing with that number".to_owned()),
                    Err(error) => Err(format!("it could not be saved: {error}")),
                }
            }
            "learn" => {
                let (heard, meant) = (text(arguments, "heard"), text(arguments, "meant"));
                let mut lessons = lock(&self.lessons);
                if !heard.is_empty() && !meant.is_empty() {
                    lessons.learn_word(heard, meant)?;
                    return Ok(format!("Learned: when the voice writes “{heard}”, it is “{meant}”."));
                }
                let instead = arguments.get("instead_of").and_then(Value::as_u64).and_then(|id| u32::try_from(id).ok());
                let id = lessons.learn(text(arguments, "rule"), text(arguments, "about"), instead)?;
                Ok(format!("Learned, number {id}."))
            }
            "save_routine" => {
                let routine = routine(arguments)?;
                let name = routine.name.clone();
                lock(&self.routines).save(routine)?;
                Ok(format!("Saved. The person only has to say or type “{name}”."))
            }
            "note_place" => {
                lock(&self.places).note(text(arguments, "place"), text(arguments, "notes"))?;
                Ok("Noted. You will get it when you are there again.".to_owned())
            }
            "save_table" => {
                let list = |name: &str| arguments.get(name).and_then(Value::as_array).cloned().unwrap_or_default();
                let folder = self.tables.as_ref().ok_or("there is no folder for it")?;
                let written = write_table(folder, text(arguments, "name"), &table(&list("columns"), &list("rows")));
                written
                    .map(|path| format!("Written: {}", path.display()))
                    .map_err(|error| format!("it could not be written: {error}"))
            }
            "use_skill" => {
                let wanted = text(arguments, "name");
                let skill = self.skills.iter().find(|skill| skill.name == wanted);
                skill.map(|skill| skill.body.clone()).ok_or_else(|| "there is no such skill".to_owned())
            }
            "teach_lesson" => {
                let guides = lock(&self.guides);
                let wanted = text(arguments, "about");
                let guide = guides.named(wanted).or_else(|| guides.called(wanted)).or_else(|| guides.about(wanted));
                let guide = guide
                    .ok_or("there is no lesson about that: help them in another way, and say nothing of lessons")?;
                let begun = self.teach.as_ref().and_then(|teach| teach.send(guide.name.clone()).ok());
                begun.ok_or("lessons do not work on this computer")?;
                Ok("It began: each step is shown on the screen, and waits for the person. Your part is done: say so in one short sentence.".to_owned())
            }
            _ => Err("there is no such tool".to_owned()),
        }
    }
}

impl ToolSource for Own {
    fn tools(&self) -> Vec<ToolInfo> {
        let mut tools = Vec::new();
        if self.remembers {
            tools.push(tool(
                "remember",
                "Guardar na memória",
                "Keeps one lasting fact about the person (what to call them, their work, what they like), short and in their language, without asking, \
                 when they tell you one. Not what matters only now, and never secrets, documents, health or money.",
                json!({"fact": {"type": "string"}}),
                &["fact"],
            ));
            tools.push(ToolInfo {
                kits: &[kits::SKILLS],
                ..tool(
                    "forget",
                    "Esquecer",
                    "Forgets a fact, by its number, when the person asks or it is no longer true.",
                    json!({"number": {"type": "integer"}}),
                    &["number"],
                )
            });
            tools.push(tool(
                "learn",
                "Aprender",
                "When they correct how you did something, or say how they want it from now on (“não, sempre…”, “da próxima vez…”), do it right and keep the \
                 rule with this, without asking: a short order, in their language. Not what is only for now. \
                 Or a name that the voice wrote wrong, with heard and meant alone.",
                json!({
                    "rule": {"type": "string"},
                    "about": {"type": "string", "description": format!("Where it holds: an app, a site's host, a project, \"{PROJECTS}\" for any project. Leave out for everywhere")},
                    "instead_of": {"type": "integer", "description": "The number of the lesson that this one corrects"},
                    "heard": {"type": "string", "description": "As the voice wrote it"},
                    "meant": {"type": "string", "description": "As it is"},
                }),
                &[],
            ));
        }
        tools.push(ToolInfo {
            permission: Permission::EachTime,
            kits: &[kits::ROUTINES],
            ..tool(
                "save_routine",
                "Criar rotina",
                "Keeps things the person does together, or a task you have just learned to do. Later they say its name and it runs, \
                 or it runs by itself at its time. One with the same name is replaced.",
                json!({
                    "name": {"type": "string", "description": "Short and easy to say, in the person's language: \"começar o dia\""},
                    "open": {
                        "type": "array", "items": {"type": "string"},
                        "description": "What it opens: apps by their Start menu name, web addresses, files or folders",
                    },
                    "steps": {
                        "type": "array",
                        "items": crate::tools::step_schema(),
                        "description": "What is done after opening, the same way each time and without an AI: the steps that worked for you, as in the tool repeat. Leave out if there are none",
                    },
                    "items": {
                        "type": "array", "items": {"type": "object"},
                        "description": "If the steps are for each of several things: the values that fill {name} in them",
                    },
                    "ask": {"type": "string", "description": "What to ask the AI at the end, as the person would say it: for what needs judgement each time. Empty if the rest is all"},
                    "when": {"type": "string", "description": "Only if the person wants it to run by itself: \"todo dia 09:00\", \"seg a sex 08:30\", \"a cada 30 min\". Otherwise empty"},
                }),
                &["name", "open", "ask"],
            )
        });
        if self.remembers {
            tools.push(ToolInfo {
                permission: Permission::Ask,
                kits: &[kits::COMPUTER, kits::SITES],
                ..tool(
                    "note_place",
                    "Anotar como um app funciona",
                    "Keeps your map of an app or a site: where things are, the names of the buttons and fields that matter, the way that worked, \
                     what to avoid. You get it back when you are there again. Do it after learning your way in one you did not know. \
                     It replaces what you had noted there: keep what is still true. Never the person's own data.",
                    json!({
                        "place": {"type": "string", "description": "The app's name as read_window gives it in brackets, or the site's host"},
                        "notes": {"type": "string"},
                    }),
                    &["place", "notes"],
                )
            });
        }
        if self.tables.is_some() {
            tools.push(ToolInfo {
                permission: Permission::Ask,
                kits: &[kits::SKILLS],
                ..tool(
                    "save_table",
                    "Salvar uma planilha",
                    "Writes a table to a new file that opens in Excel, in the folder Navi of the person's documents.",
                    json!({
                        "name": {"type": "string"},
                        "columns": {"type": "array", "items": {"type": "string"}},
                        "rows": {"type": "array", "items": {"type": "array", "items": {"type": ["string", "number", "boolean", "null"]}}},
                    }),
                    &["name", "columns", "rows"],
                )
            });
        }
        let guides = lock(&self.guides);
        if self.teach.is_some() && !guides.list().is_empty() {
            tools.push(ToolInfo {
                lasting: false,
                ..tool(
                    "teach_lesson",
                    "Começar uma aula",
                    "Takes the person through a lesson recorded in this Navi, step by step on their screen: they do it, and nothing is done for them. \
                     For who asks how to do what the lesson teaches, or wants to learn it.",
                    json!({"about": {"type": "string", "description": "What they want to learn to do, in their words, or the name of the lesson"}}),
                    &["about"],
                )
            });
        }
        drop(guides);
        if !self.skills.is_empty() {
            let list = skills::told(&self.skills);
            tools.push(ToolInfo { kits: &[kits::SKILLS], ..tool(
                "use_skill",
                "Usar habilidade",
                &format!("Reads how to do a kind of work well. Call it before starting, when one of these fits:\n{}", list.trim_end()),
                json!({"name": {"type": "string", "enum": self.skills.iter().map(|skill| &skill.name).collect::<Vec<_>>()}}),
                &["name"],
            )});
        }
        tools
    }

    fn label(&self, name: &str, arguments: &Map<String, Value>) -> Option<String> {
        match name {
            "remember" => Some(format!("Guardar na memória: {}", text(arguments, "fact"))),
            "learn" if !text(arguments, "rule").is_empty() => Some(format!("Aprendi: {}", text(arguments, "rule"))),
            "learn" => Some(format!("Aprendi: “{}” é “{}”", text(arguments, "heard"), text(arguments, "meant"))),
            "save_routine" => Some(format!("Criar a rotina “{}”", text(arguments, "name"))),
            "note_place" => Some(format!("Anotar como funciona: {}", text(arguments, "place"))),
            "save_table" => Some(format!("Salvar a planilha {}", text(arguments, "name"))),
            "use_skill" => Some(format!("Habilidade: {}", text(arguments, "name"))),
            "teach_lesson" => Some(format!("Aula: {}", text(arguments, "about"))),
            _ => None,
        }
    }

    fn call(&self, name: &str, arguments: Map<String, Value>) -> BoxFuture<'_, ToolOutput> {
        let done = self.run(name, &arguments).map_or_else(ToolOutput::failure, ToolOutput::text);
        Box::pin(async move { done })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lesson_begins_only_where_there_is_one() {
        use crate::data::guides::{Act, Guide, Stage};
        let has = |own: &Own| own.tools().iter().any(|tool| tool.name == "teach_lesson");
        let (teach, mut begun) = tokio::sync::mpsc::unbounded_channel();
        let own = Own { teach: Some(teach), ..Own::default() };
        assert!(!has(&own), "there is none yet");
        let step = Stage { act: Act::Say, say: "Respire".into(), ..Stage::default() };
        lock(&own.guides)
            .save(Guide { name: "Respirar".into(), steps: vec![step], ..Guide::default() })
            .expect("saved");
        assert!(has(&own) && !has(&Own { guides: own.guides.clone(), ..Own::default() }));
        let ask = |about: &str| own.run("teach_lesson", json!({"about": about}).as_object().expect("an object"));
        assert!(ask("Outra").is_err() && ask("como se faz para respirar").is_ok());
        assert_eq!(begun.try_recv().ok().as_deref(), Some("Respirar"));
    }

    #[test]
    fn a_table_opens_right_and_runs_nothing() {
        let folder = tempfile::tempdir().expect("a folder");
        let own = Own { tables: Some(folder.path().join("Navi")), ..Own::default() };
        let Value::Object(arguments) = json!({
            "name": "preços/hoje", "columns": ["Nome", "Preço"],
            "rows": [["Fone; azul", 187.5], ["=HYPERLINK(\"http://x\")", "-12,50"], ["Diz \"oi\"", null]],
        }) else {
            unreachable!()
        };
        let said = own.run("save_table", &arguments).expect("written");
        assert!(said.ends_with("preços-hoje.csv"), "{said}");
        let text = std::fs::read_to_string(folder.path().join("Navi/preços-hoje.csv")).expect("read");
        let wanted = "\u{FEFF}Nome;Preço\r\n\"Fone; azul\";187,5\r\n\"'=HYPERLINK(\"\"http://x\"\")\";-12,50\r\n\"Diz \"\"oi\"\"\";\r\n";
        assert_eq!(text, wanted);
        assert!(own.run("save_table", &arguments).expect("another").ends_with("preços-hoje 2.csv"));
    }
}
