//! A page as text: what is written on it, in order, and what can be used, each with a number. It is made
//! of the tree the browser gives to screen readers, so it is what the page says of itself.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

use serde_json::Value;

/// Something to click or to write in, and where it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Element {
    pub session: String,
    pub node: i64,
    pub role: String,
    pub name: String,
}

#[derive(Debug, Default)]
pub struct Page {
    pub text: String,
    pub elements: Vec<Element>,
}

const USABLE: &[&str] = &[
    "button",
    "link",
    "textbox",
    "searchbox",
    "combobox",
    "listbox",
    "checkbox",
    "radio",
    "switch",
    "slider",
    "spinbutton",
    "menuitem",
    "menuitemcheckbox",
    "menuitemradio",
    "tab",
    "treeitem",
    "option",
    "DisclosureTriangle",
    "ColorWell",
    "Date",
    "DateTime",
    "InputTime",
];
/// These begin a new line.
const BLOCKS: &[&str] = &[
    "paragraph",
    "listitem",
    "row",
    "heading",
    "article",
    "section",
    "list",
    "table",
    "form",
    "dialog",
    "alert",
    "alertdialog",
    "status",
    "navigation",
    "main",
    "banner",
    "contentinfo",
    "region",
    "figure",
    "blockquote",
    "code",
    "pre",
    "DescriptionListTerm",
    "DescriptionListDetail",
    "generic",
    "group",
    "LabelText",
    "Legend",
];
pub const LONGEST_NAME: usize = 160;
const MOST_OPTIONS: usize = 40;

/// Adds one frame's tree. `nodes` is what `Accessibility.getFullAXTree` gives. What the person typed by
/// themselves (a card, a password) stays with them: of a field, only what is in `written` is told.
pub fn add(page: &mut Page, session: &str, nodes: &[Value], written: &HashSet<String>) {
    let by_id: HashMap<&str, &Value> = nodes.iter().filter_map(|node| Some((node["nodeId"].as_str()?, node))).collect();
    let Some(root) = nodes.first() else { return };
    let mut writer = Writer { page, session, by_id, written, line: String::new() };
    writer.node(root, false, 0);
    writer.end_line("");
}

struct Writer<'a> {
    page: &'a mut Page,
    session: &'a str,
    by_id: HashMap<&'a str, &'a Value>,
    written: &'a HashSet<String>,
    line: String,
}

fn value<'a>(node: &'a Value, what: &str) -> &'a str {
    node[what]["value"].as_str().unwrap_or_default()
}

fn property<'a>(node: &'a Value, name: &str) -> Option<&'a Value> {
    node["properties"].as_array()?.iter().find(|property| property["name"] == name).map(|p| &p["value"]["value"])
}

fn is_on(node: &Value, name: &str) -> bool {
    property(node, name).is_some_and(|value| value == true || value == "true")
}

pub fn cut(text: &str, most: usize) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() <= most { text } else { text.chars().take(most).chain(['…']).collect() }
}

impl Writer<'_> {
    /// `named`: what is written here was already said, as the name of what it is in.
    fn node(&mut self, node: &Value, named: bool, depth: usize) {
        // A page deeper than this is made to break who reads it.
        if depth > 400 {
            return;
        }
        let role = value(node, "role");
        if node["ignored"] == true {
            return self.children(node, named, depth);
        }
        let name = value(node, "name");
        match role {
            "StaticText" if !named => self.word(name),
            "StaticText" | "InlineTextBox" => {}
            "LineBreak" => self.end_line(""),
            "image" | "img" if !named && !name.trim().is_empty() => {
                let name = cut(name, LONGEST_NAME);
                self.word(&format!("(imagem: {name})"));
            }
            "heading" => {
                self.end_line("");
                self.children(node, named, depth);
                self.end_line("## ");
            }
            "cell" | "gridcell" | "columnheader" | "rowheader" => {
                self.children(node, named, depth);
                self.word("|");
            }
            _ if USABLE.contains(&role) || self.is_made_to_be_used(node, role) => self.usable(node, role, name, depth),
            _ => {
                let block = BLOCKS.contains(&role);
                if block {
                    self.end_line("");
                }
                self.children(node, named, depth);
                if block {
                    self.end_line(if role == "listitem" { "- " } else { "" });
                }
            }
        }
    }

    /// A plain part of the page that takes the keyboard was made into a button by its page.
    fn is_made_to_be_used(&self, node: &Value, role: &str) -> bool {
        matches!(role, "generic" | "listitem" | "image" | "img" | "gridcell" | "LabelText")
            && is_on(node, "focusable")
            && !self.has_usable(node, 0)
            && !(value(node, "name").is_empty() && self.written(node, 0).is_empty())
    }

    fn has_usable(&self, node: &Value, depth: usize) -> bool {
        depth > 30
            || self.of(node).any(|child| {
                (child["ignored"] != true && USABLE.contains(&value(child, "role")))
                    || is_on(child, "focusable")
                    || self.has_usable(child, depth + 1)
            })
    }

    fn written(&self, node: &Value, depth: usize) -> String {
        let mut text = String::new();
        for child in self.of(node) {
            if value(child, "role") == "StaticText" {
                text.push_str(value(child, "name"));
                text.push(' ');
            } else if depth < 30 {
                text.push_str(&self.written(child, depth + 1));
            }
        }
        cut(&text, LONGEST_NAME)
    }

    fn of(&self, node: &Value) -> impl Iterator<Item = &Value> {
        let ids = node["childIds"].as_array().into_iter().flatten().filter_map(Value::as_str);
        ids.filter_map(|id| self.by_id.get(id).copied()).collect::<Vec<_>>().into_iter()
    }

    fn children(&mut self, node: &Value, named: bool, depth: usize) {
        let children: Vec<Value> = self.of(node).cloned().collect();
        for child in &children {
            self.node(child, named, depth + 1);
        }
    }

    fn usable(&mut self, node: &Value, role: &str, name: &str, depth: usize) {
        let Some(place) = node["backendDOMNodeId"].as_i64() else { return self.children(node, false, depth) };
        let written = if name.trim().is_empty() { self.written(node, 0) } else { cut(name, LONGEST_NAME) };
        let number = self.page.elements.len();
        self.page.elements.push(Element {
            session: self.session.to_owned(),
            node: place,
            role: role.to_owned(),
            name: written.clone(),
        });
        let what = match role {
            "generic" | "listitem" | "image" | "img" | "gridcell" | "LabelText" => "button",
            role => role,
        };
        let mut said = format!("[{number}] {what} \"{written}\"");
        let holds = cut(
            &node["value"]["value"].as_str().map_or_else(
                || node["value"]["value"].as_f64().map(|n| n.to_string()).unwrap_or_default(),
                str::to_owned,
            ),
            LONGEST_NAME,
        );
        let options = if matches!(role, "combobox" | "listbox") { self.options(node, 0) } else { Vec::new() };
        let private = matches!(role, "textbox" | "searchbox" | "combobox" | "spinbutton")
            && !self.written.contains(&holds)
            && !options.contains(&holds);
        if !holds.is_empty() && private {
            said.push_str(" (filled)");
        } else if !holds.is_empty() && holds != written {
            let _ = write!(said, " = \"{holds}\"");
        }
        let states = [
            ("disabled", "disabled"),
            ("checked", "checked"),
            ("selected", "selected"),
            ("expanded", "open"),
            ("required", "required"),
        ];
        for (property, word) in states {
            if is_on(node, property) {
                let _ = write!(said, " ({word})");
            }
        }
        if !options.is_empty() {
            let _ = write!(said, " options: {}", options.join(" | "));
        }
        // Links run in a text; the others have a line of their own.
        if role == "link" {
            self.word(&said);
        } else {
            self.end_line("");
            self.line = said;
            self.end_line("");
        }
        // A card that is a link may have buttons in it.
        if !matches!(role, "combobox" | "listbox" | "textbox" | "searchbox") {
            self.children(node, true, depth);
        }
    }

    fn options(&self, node: &Value, depth: usize) -> Vec<String> {
        let mut all = Vec::new();
        for child in self.of(node) {
            if matches!(value(child, "role"), "option" | "MenuListOption") {
                all.push(cut(value(child, "name"), 60));
            } else if depth < 4 {
                all.extend(self.options(child, depth + 1));
            }
        }
        all.truncate(MOST_OPTIONS);
        all
    }

    fn word(&mut self, text: &str) {
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if text.is_empty() {
            return;
        }
        let joins = text.starts_with(['.', ',', ';', ':', '!', '?', ')', '%']);
        if !self.line.is_empty() && !joins {
            self.line.push(' ');
        }
        self.line.push_str(&text);
    }

    fn end_line(&mut self, before: &str) {
        let line = std::mem::take(&mut self.line);
        let line = line.trim().trim_end_matches('|').trim_end();
        if !line.is_empty() {
            self.page.text.push_str(before);
            self.page.text.push_str(line);
            self.page.text.push('\n');
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn node(id: u32, role: &str, name: &str, children: &[u32]) -> Value {
        json!({
            "nodeId": id.to_string(), "role": {"value": role}, "name": {"value": name}, "backendDOMNodeId": id * 10,
            "childIds": children.iter().map(u32::to_string).collect::<Vec<_>>(),
        })
    }

    #[test]
    fn a_page_is_read_in_order() {
        let mut email = node(8, "textbox", "E-mail", &[]);
        email["value"] = json!({"value": "eu@site.com"});
        email["properties"] = json!([{"name": "required", "value": {"value": true}}]);
        let mut hidden = node(9, "none", "", &[10]);
        hidden["ignored"] = true.into();
        let mut made = node(13, "generic", "", &[14]);
        made["properties"] = json!([{"name": "focusable", "value": {"value": true}}]);
        let nodes = [
            node(1, "RootWebArea", "Loja", &[2, 4, 8, 9, 13, 15]),
            node(2, "heading", "Ofertas", &[3]),
            node(3, "StaticText", "Ofertas", &[]),
            node(4, "paragraph", "", &[5, 6, 7]),
            node(5, "StaticText", "Veja o ", &[]),
            node(6, "link", "notebook", &[12]),
            node(7, "StaticText", ", só hoje.", &[]),
            email,
            hidden,
            node(10, "button", "Comprar", &[]),
            node(12, "StaticText", "notebook", &[]),
            made,
            node(14, "StaticText", "Ver mais", &[]),
            node(15, "combobox", "Cor", &[16]),
            node(16, "MenuListPopup", "", &[17, 18]),
            node(17, "option", "Azul", &[]),
            node(18, "option", "Preto", &[]),
        ];
        let mut page = Page::default();
        add(&mut page, "s", &nodes, &HashSet::new());
        assert_eq!(
            page.text,
            "## Ofertas\nVeja o [0] link \"notebook\", só hoje.\n[1] textbox \"E-mail\" (filled) (required)\n\
             [2] button \"Comprar\"\n[3] button \"Ver mais\"\n[4] combobox \"Cor\" options: Azul | Preto\n"
        );
        let mut page = Page::default();
        add(&mut page, "s", &nodes, &HashSet::from(["eu@site.com".to_owned()]));
        assert!(page.text.contains("= \"eu@site.com\""), "what Navi wrote it may read");
        assert_eq!(page.elements[2].node, 100);
        assert_eq!(page.elements[3].name, "Ver mais");
    }
}
