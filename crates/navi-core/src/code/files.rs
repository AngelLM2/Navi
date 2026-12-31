//! The hands of an AI in one folder: reading, finding, changing and running there, and nowhere else. With
//! these any AI that uses tools can work in a project, not only the programs made for it.

use std::fmt::Write as _;
use std::fs;
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use base64::Engine as _;
use futures::future::BoxFuture;
use ignore::WalkBuilder;
use ignore::overrides::OverrideBuilder;
use regex::RegexBuilder;
use serde_json::{Map, Value, json};

use crate::code::commands;
use crate::code::job::Before;
use crate::code::snapshot::{is_made_by_others, name_in};
use crate::code::text::Written;
use crate::data::store::lock;
use crate::tools::{Permission, Picture, Progress, ToolInfo, ToolOutput, ToolSource};

const SERVER: &str = "Projeto";
const MOST_LISTED: usize = 400;
const MOST_FOUND: usize = 120;
const MOST_LINES: usize = 1500;
const LONGEST_LINE: usize = 400;
const LARGEST_READ: u64 = 4 * 1024 * 1024;
const LARGEST_PICTURE: u64 = 3 * 1024 * 1024;
const USUAL_WAIT: u64 = 120;
const LONGEST_WAIT: u64 = 900;

pub struct Files {
    /// As the system writes it, without links on the way.
    folder: PathBuf,
    /// Only looking.
    can_change: bool,
    /// How the folder was before the work: what is not there cannot be put back.
    before: Before,
}

/// What usually keeps passwords.
pub(crate) fn is_secret(name: &str) -> bool {
    let name = name.rsplit('/').next().unwrap_or_default().to_lowercase();
    let example = ["example", "sample", "template", "exemplo", "dist"].iter().any(|word| name.contains(word));
    let secret = name == ".env"
        || name.starts_with(".env.")
        || name.starts_with("id_rsa")
        || name.starts_with("id_ed25519")
        || [".npmrc", ".pypirc", ".netrc", "credentials", "credentials.json", "secrets.json"].contains(&name.as_str())
        || [".pem", ".key", ".pfx", ".p12", ".keystore", ".jks", ".kdbx"].iter().any(|end| name.ends_with(end));
    secret && !example
}

/// Windows' own names for things that are not files.
fn is_a_device(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or_default().to_uppercase();
    let numbered = |start: &str| {
        stem.strip_prefix(start).is_some_and(|rest| rest.len() == 1 && rest.chars().all(|c| c.is_ascii_digit()))
    };
    ["CON", "PRN", "AUX", "NUL"].contains(&stem.as_str()) || numbered("COM") || numbered("LPT")
}

fn text<'a>(arguments: &'a Map<String, Value>, name: &str) -> &'a str {
    arguments.get(name).and_then(Value::as_str).unwrap_or_default()
}

fn number(arguments: &Map<String, Value>, name: &str) -> Option<u64> {
    arguments.get(name).and_then(Value::as_u64)
}

fn is_on(arguments: &Map<String, Value>, name: &str) -> bool {
    arguments.get(name).and_then(Value::as_bool).unwrap_or(false)
}

fn sized(bytes: u64) -> String {
    if bytes < 1024 { format!("{bytes} B") } else { format!("{} KB", bytes / 1024) }
}

fn cut(line: &str) -> String {
    if line.chars().count() <= LONGEST_LINE {
        line.to_owned()
    } else {
        line.chars().take(LONGEST_LINE).chain(['…']).collect()
    }
}

/// Where it really is, written as people do: Windows' own long form (`\\\\?\\C:\\x`) is refused by its `cmd`.
pub(crate) fn real(path: &Path) -> std::io::Result<PathBuf> {
    let whole = fs::canonicalize(path)?;
    let text = whole.to_string_lossy();
    // Of a network, too: `\\?\UNC\casa\fotos` is `\\casa\fotos`.
    let network = text.strip_prefix(r"\\?\UNC\").map(|rest| PathBuf::from(format!(r"\\{rest}")));
    let short = text.strip_prefix(r"\\?\").filter(|rest| rest.as_bytes().get(1) == Some(&b':')).map(PathBuf::from);
    Ok(network.or(short).unwrap_or_else(|| whole.clone()))
}

impl Files {
    pub fn new(folder: &Path, can_change: bool) -> Result<Self, String> {
        let folder = real(folder).map_err(|error| format!("{}: {error}", folder.display()))?;
        Ok(Self { folder, can_change, before: Before::default() })
    }

    pub(crate) fn knowing(self, before: Before) -> Self {
        Self { before, ..self }
    }

    /// Every name that this path has: the one it was called by, and, if it leads to another, that one.
    fn names(&self, path: &str) -> Vec<String> {
        let Ok(place) = self.place(path) else { return Vec::new() };
        let real = real(&place).ok().and_then(|real| name_in(&self.folder, &real));
        name_in(&self.folder, &place).into_iter().chain(real).collect()
    }

    fn keeps_secrets(&self, path: &str) -> bool {
        self.names(path).iter().any(|name| is_secret(name))
    }

    /// Changed or deleted, it would be lost.
    fn has_no_way_back(&self, path: &str) -> bool {
        let before = lock(&self.before);
        before.as_ref().is_some_and(|before| self.names(path).iter().any(|name| !before.has_a_way_back(name)))
    }

    /// Where `path` is, if it is in the folder: neither by `..`, nor by a link, does it lead out of there.
    fn place(&self, path: &str) -> Result<PathBuf, String> {
        let outside = || format!("“{path}” is not in the project's folder: use a path inside it, like src/app.js");
        let clean = path.trim().replace('\\', "/");
        let clean = clean.trim_start_matches("./");
        let whole = self.folder.to_string_lossy().replace('\\', "/");
        let clean = clean.strip_prefix(&whole).map_or(clean, |rest| rest.trim_start_matches('/'));
        let mut place = self.folder.clone();
        for part in Path::new(clean).components() {
            match part {
                Component::Normal(name) => {
                    let name = name.to_string_lossy();
                    // `file:stream` is another file hidden in the first; a dot at the end is lost by Windows.
                    if name.contains(':') || name.ends_with(['.', ' ']) || is_a_device(&name) {
                        return Err(format!("“{path}” is not a name a file can have here"));
                    }
                    place.push(name.as_ref());
                }
                Component::CurDir => {}
                _ => return Err(outside()),
            }
        }
        // What is there already says where it really is; what is not yet, its folder does.
        let mut there = place.as_path();
        while !there.exists() && !there.is_symlink() {
            there = there.parent().ok_or_else(outside)?;
        }
        let really = real(there).map_err(|error| format!("{path}: {error}"))?;
        if really.starts_with(&self.folder) { Ok(place) } else { Err(outside()) }
    }

    /// The same, for a file that is going to be changed.
    fn place_to_change(&self, path: &str) -> Result<PathBuf, String> {
        let place = self.place(path)?;
        if place == self.folder {
            return Err("it needs the name of a file".to_owned());
        }
        let in_git = self.names(path).iter().any(|name| name.split('/').any(commands::is_of_git));
        if in_git { Err("what is in .git is Git's own: use its commands".to_owned()) } else { Ok(place) }
    }

    fn list(&self, arguments: &Map<String, Value>) -> Result<String, String> {
        let from = self.place(text(arguments, "folder"))?;
        let deep = usize::try_from(number(arguments, "deep").unwrap_or(3)).unwrap_or(3).clamp(1, 12);
        let walk = WalkBuilder::new(&from)
            .hidden(false)
            .git_global(false)
            .require_git(false)
            .max_depth(Some(deep))
            .filter_entry(|entry| !is_made_by_others(entry))
            .sort_by_file_name(Ord::cmp)
            .build();
        let mut said = String::new();
        let mut count = 0;
        for entry in walk.flatten() {
            let Some(name) = name_in(&self.folder, entry.path()).filter(|_| entry.depth() > 0) else { continue };
            count += 1;
            if count > MOST_LISTED {
                continue;
            }
            let is_folder = entry.file_type().is_some_and(|kind| kind.is_dir());
            let _ = match entry.metadata() {
                _ if is_folder => writeln!(said, "{name}/"),
                Ok(about) => writeln!(said, "{name} ({})", sized(about.len())),
                Err(_) => writeln!(said, "{name}"),
            };
        }
        if count > MOST_LISTED {
            let _ = writeln!(said, "(and {} more: list a folder at a time)", count - MOST_LISTED);
        }
        Ok(if said.is_empty() { "(empty)".to_owned() } else { said })
    }

    fn find(&self, arguments: &Map<String, Value>) -> Result<String, String> {
        let wanted = text(arguments, "text");
        if wanted.is_empty() {
            return Err("“text” is empty".to_owned());
        }
        let pattern = if is_on(arguments, "regex") { wanted.to_owned() } else { regex::escape(wanted) };
        let pattern = RegexBuilder::new(&pattern)
            .case_insensitive(!is_on(arguments, "same_case"))
            .size_limit(1 << 20)
            .build()
            .map_err(|error| error.to_string())?;
        let mut only = OverrideBuilder::new(&self.folder);
        for glob in text(arguments, "files").split(',').map(str::trim).filter(|glob| !glob.is_empty()) {
            only.add(glob).map_err(|error| error.to_string())?;
        }
        let walk = WalkBuilder::new(&self.folder)
            .hidden(false)
            .git_global(false)
            .require_git(false)
            .overrides(only.build().map_err(|error| error.to_string())?)
            .filter_entry(|entry| !is_made_by_others(entry))
            .sort_by_file_name(Ord::cmp)
            .build();
        let mut said = String::new();
        let mut count = 0;
        for entry in walk.flatten().filter(|entry| entry.file_type().is_some_and(|kind| kind.is_file())) {
            let Some(name) = name_in(&self.folder, entry.path()).filter(|name| !is_secret(name)) else { continue };
            if entry.metadata().map_or(true, |about| about.len() > LARGEST_READ) {
                continue;
            }
            let Some(written) = fs::read(entry.path()).ok().and_then(|bytes| Written::read(&bytes)) else { continue };
            for (at, line) in written.text.lines().enumerate().filter(|(_, line)| pattern.is_match(line)) {
                count += 1;
                if count <= MOST_FOUND {
                    let _ = writeln!(said, "{name}:{}: {}", at + 1, cut(line.trim()));
                }
            }
        }
        if count > MOST_FOUND {
            let _ = writeln!(said, "(and {} more lines: be more precise, or say which files)", count - MOST_FOUND);
        }
        Ok(if said.is_empty() { "Nothing has it.".to_owned() } else { said })
    }

    fn read(&self, arguments: &Map<String, Value>) -> Result<ToolOutput, String> {
        let path = text(arguments, "path");
        let place = self.place(path)?;
        let about = fs::metadata(&place).map_err(|error| explain(path, &error))?;
        if about.is_dir() {
            return Err(format!("“{path}” is a folder: use list_files"));
        }
        if let Some(kind) = picture_kind(path).filter(|_| about.len() <= LARGEST_PICTURE) {
            let bytes = fs::read(&place).map_err(|error| explain(path, &error))?;
            let base64 = base64::engine::general_purpose::STANDARD.encode(bytes);
            let pictures = vec![Picture { kind: kind.to_owned(), base64 }];
            return Ok(ToolOutput { pictures, ..ToolOutput::text(format!("{path} ({})", sized(about.len()))) });
        }
        if about.len() > LARGEST_READ {
            return Err(format!(
                "it is too large ({}): find what you need in it with find_in_files",
                sized(about.len())
            ));
        }
        let bytes = fs::read(&place).map_err(|error| explain(path, &error))?;
        let written = Written::read(&bytes).ok_or_else(|| format!("“{path}” is not text"))?;
        let all: Vec<&str> = written.text.lines().collect();
        let from = usize::try_from(number(arguments, "from").unwrap_or(1)).unwrap_or(1).max(1);
        let most = usize::try_from(number(arguments, "lines").unwrap_or(MOST_LINES as u64)).unwrap_or(MOST_LINES);
        let shown = all.iter().enumerate().skip(from - 1).take(most.clamp(1, MOST_LINES));
        let mut said = String::new();
        let mut last = from - 1;
        for (at, line) in shown {
            let _ = writeln!(said, "{:>5}\t{line}", at + 1);
            last = at + 1;
        }
        if last < all.len() {
            let _ = writeln!(said, "(lines {from} to {last} of {}: go on with \"from\": {})", all.len(), last + 1);
        }
        Ok(ToolOutput::text(if said.is_empty() { "(empty)".to_owned() } else { said }))
    }

    fn edit(&self, arguments: &Map<String, Value>) -> Result<String, String> {
        let path = text(arguments, "path");
        let place = self.place_to_change(path)?;
        let bytes = fs::read(&place).map_err(|error| explain(path, &error))?;
        let written = Written::read(&bytes).ok_or_else(|| format!("“{path}” is not text"))?;
        let (old, new) = (text(arguments, "old").replace("\r\n", "\n"), text(arguments, "new").replace("\r\n", "\n"));
        if old.is_empty() || old == new {
            return Err(
                "“old” is what is there now and “new” what goes in its place: they have to be different".to_owned()
            );
        }
        let places: Vec<usize> = written.text.match_indices(&old).map(|(at, _)| at).collect();
        let line = |at: usize| written.text[..at].matches('\n').count() + 1;
        match places.as_slice() {
            [] => return Err(
                "“old” is not in the file as you wrote it: read it again and copy it exactly, without the line numbers"
                    .to_owned(),
            ),
            [_] => {}
            several if !is_on(arguments, "all") => {
                let lines: Vec<String> = several.iter().take(8).map(|at| line(*at).to_string()).collect();
                return Err(format!(
                    "“old” is in {} places (lines {}): give more of what is around it, or use \"all\"",
                    several.len(),
                    lines.join(", ")
                ));
            }
            _ => {}
        }
        let changed = written.text.replace(&old, &new);
        fs::write(&place, written.with(&changed)).map_err(|error| explain(path, &error))?;
        let first = line(places[0]);
        Ok(format!("Changed {path}, line {first}{}.", if places.len() > 1 { " and others" } else { "" }))
    }

    fn write(&self, arguments: &Map<String, Value>) -> Result<String, String> {
        let path = text(arguments, "path");
        let place = self.place_to_change(path)?;
        let new = text(arguments, "text");
        let bytes = match fs::read(&place) {
            Ok(old) => Written::read(&old).map_or_else(|| new.as_bytes().to_vec(), |written| written.with(new)),
            Err(error) if error.kind() == ErrorKind::NotFound => new.as_bytes().to_vec(),
            Err(error) => return Err(explain(path, &error)),
        };
        if let Some(folder) = place.parent() {
            fs::create_dir_all(folder).map_err(|error| explain(path, &error))?;
        }
        fs::write(&place, bytes).map_err(|error| explain(path, &error))?;
        Ok(format!("Written: {path} ({} lines).", new.lines().count()))
    }

    fn remove(&self, arguments: &Map<String, Value>) -> Result<String, String> {
        let path = text(arguments, "path");
        fs::remove_file(self.place_to_change(path)?).map_err(|error| explain(path, &error))?;
        Ok(format!("Deleted: {path}."))
    }

    fn rename(&self, arguments: &Map<String, Value>) -> Result<String, String> {
        let (from, to) = (text(arguments, "from"), text(arguments, "to"));
        let (old, new) = (self.place_to_change(from)?, self.place_to_change(to)?);
        if new.exists() {
            return Err(format!("“{to}” is there already"));
        }
        if let Some(folder) = new.parent() {
            fs::create_dir_all(folder).map_err(|error| explain(to, &error))?;
        }
        fs::rename(old, new).map_err(|error| explain(from, &error))?;
        Ok(format!("{from} is {to} now."))
    }

    async fn run(&self, arguments: &Map<String, Value>, progress: &Progress) -> Result<ToolOutput, String> {
        let command = text(arguments, "command").trim();
        if command.is_empty() {
            return Err("“command” is empty".to_owned());
        }
        let seconds = number(arguments, "seconds").unwrap_or(USUAL_WAIT).clamp(1, LONGEST_WAIT);
        let tell = |line: &str| {
            if !line.trim().is_empty() {
                progress.doing(cut(line.trim()));
            }
        };
        let ran = commands::run(command, &self.folder, Duration::from_secs(seconds), tell).await;
        let ran = ran.map_err(|error| error.to_string())?;
        let how = match ran.code {
            Some(0) => "It went well.".to_owned(),
            Some(code) => format!("It failed, with code {code}."),
            None => format!("It was still running after {seconds} seconds, and was ended."),
        };
        let said = if ran.said.trim().is_empty() { "(it said nothing)" } else { ran.said.trim_end() };
        Ok(ToolOutput { failed: !ran.went_well(), ..ToolOutput::text(format!("{how}\n{said}")) })
    }

    async fn use_one(
        &self,
        name: &str,
        arguments: &Map<String, Value>,
        progress: &Progress,
    ) -> Result<ToolOutput, String> {
        let changes = !["list_files", "find_in_files", "read_file"].contains(&name);
        if changes && !self.can_change {
            return Err("nothing can be changed now, only read".to_owned());
        }
        match name {
            "list_files" => self.list(arguments).map(ToolOutput::text),
            "find_in_files" => self.find(arguments).map(ToolOutput::text),
            "read_file" => self.read(arguments),
            "edit_file" => self.edit(arguments).map(ToolOutput::text),
            "write_file" => self.write(arguments).map(ToolOutput::text),
            "delete_file" => self.remove(arguments).map(ToolOutput::text),
            "move_file" => self.rename(arguments).map(ToolOutput::text),
            "run_command" => self.run(arguments, progress).await,
            _ => Err("there is no such tool".to_owned()),
        }
    }
}

fn explain(path: &str, error: &std::io::Error) -> String {
    match error.kind() {
        ErrorKind::NotFound => format!("there is no “{path}”"),
        ErrorKind::PermissionDenied => {
            format!("“{path}” cannot be touched: it is protected, or open in another program")
        }
        _ => format!("{path}: {error}"),
    }
}

fn picture_kind(path: &str) -> Option<&'static str> {
    match path.rsplit('.').next()?.to_lowercase().as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "webp" => Some("image/webp"),
        "gif" => Some("image/gif"),
        _ => None,
    }
}

impl ToolSource for Files {
    fn tools(&self) -> Vec<ToolInfo> {
        let tool = |name: &str, title: &str, description: &str, properties: Value, required: &[&str]| ToolInfo {
            title: title.to_owned(),
            // The person chose the folder, and what is changed in it is shown to them and can be undone.
            permission: Permission::Free,
            judged: true,
            ..ToolInfo::new(
                SERVER,
                name,
                description,
                json!({"type": "object", "properties": properties, "required": required, "additionalProperties": false}),
            )
        };
        let path = json!({"type": "string", "description": "From the project's folder: src/app.js"});
        let mut tools = vec![
            tool(
                "list_files",
                "Listar arquivos",
                "Lists the files and folders of the project, without what Git ignores.",
                json!({"folder": {"type": "string", "description": "Empty for the whole project"}, "deep": {"type": "integer", "description": "How many folders inside folders; 3 if left out"}}),
                &[],
            ),
            tool(
                "find_in_files",
                "Procurar no projeto",
                "Finds the lines that have a text, in all the files: file:line: text.",
                json!({
                    "text": {"type": "string"},
                    "files": {"type": "string", "description": "Only in these: \"*.js\", \"src/**,!*.min.js\""},
                    "regex": {"type": "boolean"}, "same_case": {"type": "boolean"},
                }),
                &["text"],
            ),
            tool(
                "read_file",
                "Ler arquivo",
                "Reads a file, with the number of each line. A picture is shown to you.",
                json!({"path": path, "from": {"type": "integer", "description": "The first line"}, "lines": {"type": "integer"}}),
                &["path"],
            ),
        ];
        if self.can_change {
            tools.extend([
                tool(
                    "edit_file",
                    "Mudar arquivo",
                    "Puts a text in the place of another in a file. Read the file first, and copy “old” exactly, without the line numbers, with enough around it to be in one place only.",
                    json!({"path": path, "old": {"type": "string"}, "new": {"type": "string"}, "all": {"type": "boolean", "description": "In every place where it is"}}),
                    &["path", "old", "new"],
                ),
                tool(
                    "write_file",
                    "Escrever arquivo",
                    "Writes a whole file: a new one, or in the place of the one there is. For a small change use edit_file.",
                    json!({"path": path, "text": {"type": "string"}}),
                    &["path", "text"],
                ),
                tool("delete_file", "Apagar arquivo", "Deletes one file.", json!({"path": path}), &["path"]),
                tool(
                    "move_file",
                    "Mover arquivo",
                    "Moves a file, or gives it another name.",
                    json!({"from": path, "to": path}),
                    &["from", "to"],
                ),
                ToolInfo {
                    permission: Permission::Ask,
                    grant: format!("{SERVER}/{}/comandos", self.folder.display()),
                    longest: Duration::from_secs(LONGEST_WAIT + 30),
                    ..tool(
                        "run_command",
                        "Rodar comando",
                        &format!(
                            "Runs a command in the project's folder, in {}, and gives what it said: to build, to test, to see Git. \
                             It is ended after “seconds”: not for a server that stays open. Nobody can answer its questions.",
                            if cfg!(windows) { "Windows' cmd" } else { "sh" }
                        ),
                        json!({"command": {"type": "string"}, "seconds": {"type": "integer", "description": "At most; 120 if left out"}}),
                        &["command"],
                    )
                },
            ]);
        }
        tools
    }

    fn label(&self, name: &str, arguments: &Map<String, Value>) -> Option<String> {
        let of = |name: &str| Some(text(arguments, name).trim()).filter(|text| !text.is_empty());
        match name {
            "find_in_files" => Some(format!("Procurar “{}”", of("text")?)),
            "read_file" => Some(format!("Ler {}", of("path")?)),
            "edit_file" => Some(format!("Mudar {}", of("path")?)),
            "write_file" => Some(format!("Escrever {}", of("path")?)),
            "delete_file" => Some(format!("Apagar {}", of("path")?)),
            "move_file" => Some(format!("Mover {}", of("from")?)),
            "run_command" => Some(format!("Rodar {}", of("command")?)),
            _ => None,
        }
    }

    fn call(&self, name: &str, arguments: Map<String, Value>) -> BoxFuture<'_, ToolOutput> {
        self.call_telling(name, arguments, Progress::new(|_| {}))
    }

    fn call_telling(&self, name: &str, arguments: Map<String, Value>, progress: Progress) -> BoxFuture<'_, ToolOutput> {
        let name = name.to_owned();
        Box::pin(async move { self.use_one(&name, &arguments, &progress).await.unwrap_or_else(ToolOutput::failure) })
    }

    fn danger(&self, name: &str, arguments: &Map<String, Value>) -> BoxFuture<'_, Option<String>> {
        let paths = ["path", "from", "to"].map(|name| text(arguments, name));
        let any = |is: &dyn Fn(&str) -> bool| paths.iter().any(|path| !path.is_empty() && is(path));
        let why = match name {
            "run_command" => commands::danger(text(arguments, "command"), &self.folder),
            "read_file" if any(&|path| self.keeps_secrets(path)) => {
                Some("Este arquivo costuma guardar senhas. Mostrar para a IA?".to_owned())
            }
            "write_file" | "edit_file" | "delete_file" | "move_file" if any(&|path| self.keeps_secrets(path)) => {
                Some("Este arquivo costuma guardar senhas. Mexer nele?".to_owned())
            }
            "write_file" | "edit_file" | "delete_file" | "move_file" if any(&|path| self.has_no_way_back(path)) => {
                Some("Este não dá para desfazer depois: é grande demais, ou o Git o deixa de fora.".to_owned())
            }
            _ => None,
        };
        Box::pin(async move { why })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::code::snapshot::{LARGEST, Snapshot};

    fn arguments(value: Value) -> Map<String, Value> {
        let Value::Object(arguments) = value else { panic!("an object: {value}") };
        arguments
    }

    async fn uses(files: &Files, name: &str, with: Value) -> Result<String, String> {
        let output = files.call(name, arguments(with)).await;
        if output.failed { Err(output.text) } else { Ok(output.text) }
    }

    fn project() -> (tempfile::TempDir, Files) {
        let folder = tempfile::tempdir().expect("a folder");
        let at = |name: &str| folder.path().join("site").join(name);
        for (name, text) in [
            ("src/app.js", "let nome = 'Navi'\r\nlet cor = 'azul'\r\nlet cor2 = 'azul'\r\n"),
            ("src/menu.js", "// menu\n"),
            (".gitignore", "dist\n"),
            ("dist/feito.js", "azul"),
            (".env", "SENHA=azul"),
            ("node_modules/x/index.js", "azul"),
        ] {
            fs::create_dir_all(at(name).parent().expect("a folder")).expect("made");
            fs::write(at(name), text).expect("written");
        }
        fs::write(folder.path().join("fora.txt"), "segredo").expect("written");
        let files = Files::new(&folder.path().join("site"), true).expect("the folder");
        (folder, files)
    }

    #[tokio::test]
    async fn a_project_is_read_found_and_changed() {
        let (folder, files) = project();
        let listed = uses(&files, "list_files", json!({})).await.expect("listed");
        assert!(
            listed.contains("src/\nsrc/app.js (") && !listed.contains("dist") && !listed.contains("node_modules"),
            "{listed}"
        );
        let found = uses(&files, "find_in_files", json!({"text": "AZUL"})).await.expect("found");
        assert_eq!(
            found, "src/app.js:2: let cor = 'azul'\nsrc/app.js:3: let cor2 = 'azul'\n",
            "neither what is ignored nor a password"
        );
        let read =
            uses(&files, "read_file", json!({"path": "src\\app.js", "from": 2, "lines": 1})).await.expect("read");
        assert_eq!(read, "    2\tlet cor = 'azul'\n(lines 2 to 2 of 3: go on with \"from\": 3)\n");

        let twice = uses(&files, "edit_file", json!({"path": "src/app.js", "old": "'azul'", "new": "'verde'"})).await;
        assert!(twice.expect_err("two places").contains("lines 2, 3"));
        let old = "let cor = 'azul'\nlet cor2";
        uses(&files, "edit_file", json!({"path": "./src/app.js", "old": old, "new": "let cor = 'verde'\nlet cor2"}))
            .await
            .expect("changed");
        let now = fs::read_to_string(folder.path().join("site/src/app.js")).expect("read");
        assert_eq!(
            now, "let nome = 'Navi'\r\nlet cor = 'verde'\r\nlet cor2 = 'azul'\r\n",
            "the ends of its lines are kept"
        );
        let missing = uses(&files, "edit_file", json!({"path": "src/app.js", "old": "não está", "new": "x"})).await;
        assert!(missing.expect_err("not there").contains("read it again"));

        uses(&files, "write_file", json!({"path": "novo/a.txt", "text": "um\n"})).await.expect("written");
        uses(&files, "move_file", json!({"from": "novo/a.txt", "to": "b.txt"})).await.expect("moved");
        assert!(uses(&files, "move_file", json!({"from": "b.txt", "to": "src/app.js"})).await.is_err());
        uses(&files, "delete_file", json!({"path": "b.txt"})).await.expect("deleted");
        assert!(!folder.path().join("site/b.txt").exists());

        let ran = uses(&files, "run_command", json!({"command": "echo oi"})).await.expect("ran");
        assert!(ran.starts_with("It went well.") && ran.ends_with("oi"), "{ran}");
        assert!(
            uses(&files, "run_command", json!({"command": "exit 4"})).await.expect_err("failed").contains("code 4")
        );
    }

    #[tokio::test]
    async fn nothing_leads_out_of_the_folder() {
        let (folder, files) = project();
        let whole = folder.path().join("fora.txt").display().to_string();
        for path in
            ["../fora.txt", "src/../../fora.txt", whole.as_str(), "/etc/passwd", "a.txt:escondido", "NUL", "src/con.js"]
        {
            assert!(uses(&files, "read_file", json!({"path": path})).await.is_err(), "{path}");
            assert!(uses(&files, "write_file", json!({"path": path, "text": "x"})).await.is_err(), "{path}");
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(folder.path(), folder.path().join("site/atalho")).expect("a link");
            assert!(uses(&files, "read_file", json!({"path": "atalho/fora.txt"})).await.is_err());
            assert!(uses(&files, "write_file", json!({"path": "atalho/novo.txt", "text": "x"})).await.is_err());
        }
        for path in [".git/hooks/pre-commit", ".GIT/config", "sub/.Git/config", "GIT~1/config"] {
            assert!(uses(&files, "write_file", json!({"path": path, "text": "x"})).await.is_err(), "{path}");
        }
        assert_eq!(fs::read_to_string(&whole).expect("read"), "segredo");
        // The whole path of a file that is in it is as good as the short one.
        let inside = files.folder.join("src/menu.js").display().to_string();
        assert!(uses(&files, "read_file", json!({"path": inside})).await.expect("read").contains("// menu"));

        let looking = Files::new(&folder.path().join("site"), false).expect("the folder");
        assert_eq!(looking.tools().len(), 3);
        assert!(uses(&looking, "write_file", json!({"path": "a.txt", "text": "x"})).await.is_err());
    }

    #[tokio::test]
    async fn passwords_and_serious_commands_are_asked_about() {
        let (_folder, files) = project();
        let danger = |name: &'static str, with: Value| {
            let files = &files;
            async move { files.danger(name, &arguments(with)).await }
        };
        for path in [".env", "./.env", ".\\.env", ".env/", "config\\.env", "chaves/id_rsa"] {
            assert!(danger("read_file", json!({"path": path})).await.is_some(), "{path}");
            assert!(danger("move_file", json!({"from": path, "to": "a.txt"})).await.is_some(), "{path}");
        }
        #[cfg(unix)]
        {
            let link = files.folder.join("notas.txt");
            std::os::unix::fs::symlink(files.folder.join(".env"), link).expect("a link");
            assert!(danger("read_file", json!({"path": "notas.txt"})).await.is_some(), "it leads there");
        }
        assert!(danger("read_file", json!({"path": "config/.env.example"})).await.is_none());
        assert!(danger("run_command", json!({"command": "npm test"})).await.is_none());
        assert!(danger("run_command", json!({"command": "rm -rf src"})).await.is_some());

        // What cannot be put back is asked about, and what can is not.
        let large = files.folder.join("casamento.mp4");
        fs::File::create(&large).expect("a file").set_len(LARGEST + 1).expect("large");
        let pack = _folder.path().join("navi/antes.pack");
        let taken = Snapshot::take(&files.folder, &pack).expect("taken");
        // As on another disk, where it cannot have another name.
        let lost = taken.without_the_large();
        let files = Files::new(&files.folder, true).expect("the folder").knowing(Arc::new(Mutex::new(Some(lost))));
        let danger = |name: &'static str, with: Value| {
            let files = &files;
            async move { files.danger(name, &arguments(with)).await }
        };
        assert!(danger("delete_file", json!({"path": "casamento.mp4"})).await.is_some());
        assert!(danger("delete_file", json!({"path": "src/menu.js"})).await.is_none());
        assert!(danger("write_file", json!({"path": "src/novo.js", "text": "x"})).await.is_none());
        let commands = files.tools().into_iter().find(|tool| tool.name == "run_command").expect("the tool");
        assert_eq!(commands.permission, Permission::Ask);
    }
}
