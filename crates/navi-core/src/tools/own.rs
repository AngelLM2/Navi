//! Navi's own tools that need neither the screen nor the internet: remembering, routines, skills.

use std::sync::{Arc, Mutex};

use futures::future::BoxFuture;
use serde_json::{Map, Value, json};

use crate::data::memory::Memory;
use crate::data::routines::{Routine, Routines};
use crate::data::skills::Skill;
use crate::data::store::lock;
use crate::tools::{Permission, ToolInfo, ToolOutput, ToolSource};

const SERVER: &str = "Navi";

pub struct Own {
    pub memory: Arc<Mutex<Memory>>,
    pub routines: Arc<Mutex<Routines>>,
    pub skills: Vec<Skill>,
    /// The person may not want it to remember.
    pub remembers: bool,
}

fn tool(name: &str, title: &str, description: &str, properties: Value, required: &[&str]) -> ToolInfo {
    let schema =
        json!({"type": "object", "properties": properties, "required": required, "additionalProperties": false});
    ToolInfo {
        title: title.to_owned(),
        permission: Permission::Free,
        lasting: true,
        ..ToolInfo::new(SERVER, name, description, schema)
    }
}

fn text<'a>(arguments: &'a Map<String, Value>, name: &str) -> &'a str {
    arguments.get(name).and_then(Value::as_str).unwrap_or_default().trim()
}

fn routine(arguments: &Map<String, Value>) -> Routine {
    let open = arguments.get("open").and_then(Value::as_array);
    Routine {
        name: text(arguments, "name").to_owned(),
        open: open.into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect(),
        ask: text(arguments, "ask").to_owned(),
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
            "save_routine" => {
                let routine = routine(arguments);
                let name = routine.name.clone();
                lock(&self.routines).save(routine)?;
                Ok(format!("Saved. The person only has to say or type “{name}”."))
            }
            "use_skill" => {
                let wanted = text(arguments, "name");
                let skill = self.skills.iter().find(|skill| skill.name == wanted);
                skill.map(|skill| skill.body.clone()).ok_or_else(|| "there is no such skill".to_owned())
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
                "Keeps one lasting fact about the person for the next conversations, in their language, short: \
                 \"Prefere respostas curtas\". Not what matters only now, and never secrets, documents, health or money.",
                json!({"fact": {"type": "string"}}),
                &["fact"],
            ));
            tools.push(tool(
                "forget",
                "Esquecer",
                "Forgets a fact, by its number, when the person asks or it is no longer true.",
                json!({"number": {"type": "integer"}}),
                &["number"],
            ));
        }
        tools.push(ToolInfo {
            permission: Permission::EachTime,
            ..tool(
                "save_routine",
                "Criar rotina",
                "Keeps things the person does together. Later they say its name and it runs. One with the same name is replaced.",
                json!({
                    "name": {"type": "string", "description": "Short and easy to say, in the person's language: \"começar o dia\""},
                    "open": {
                        "type": "array", "items": {"type": "string"},
                        "description": "What it opens: apps by their Start menu name, web addresses, files or folders",
                    },
                    "ask": {"type": "string", "description": "What to ask the AI after opening them, as the person would say it. Empty if opening is all"},
                }),
                &["name", "open", "ask"],
            )
        });
        if !self.skills.is_empty() {
            tools.push(tool(
                "use_skill",
                "Usar habilidade",
                "Reads how to do a kind of work well. Call it before starting whenever one of your skills fits.",
                json!({"name": {"type": "string", "enum": self.skills.iter().map(|skill| &skill.name).collect::<Vec<_>>()}}),
                &["name"],
            ));
        }
        tools
    }

    fn label(&self, name: &str, arguments: &Map<String, Value>) -> Option<String> {
        match name {
            "remember" => Some(format!("Guardar na memória: {}", text(arguments, "fact"))),
            "save_routine" => Some(format!("Criar a rotina “{}”", text(arguments, "name"))),
            "use_skill" => Some(format!("Habilidade: {}", text(arguments, "name"))),
            _ => None,
        }
    }

    fn call(&self, name: &str, arguments: Map<String, Value>) -> BoxFuture<'_, ToolOutput> {
        let done = self.run(name, &arguments).map_or_else(ToolOutput::failure, ToolOutput::text);
        Box::pin(async move { done })
    }
}
