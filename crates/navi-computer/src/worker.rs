//! One job at a time, with whatever hands there are.

use std::fmt::Write as _;
use std::sync::mpsc;

use base64::Engine as _;
use image::RgbaImage;
use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use navi_core::tools::{Picture, ToolOutput};
use serde_json::{Map, Value};

use crate::{Button, Context, Element, Focus, Hands, Job, Shot, keys, risk};

/// Larger pictures are made smaller by the providers anyway, and then the places in them move.
const LONGEST_SIDE: u32 = 1568;
const MOST_ELEMENTS: usize = 350;
const MOST_LETTERS: usize = 300;
const LONGEST_SELECTION: usize = 20_000;
/// For the window to follow what was done to it, before it is looked at again.
const SETTLE: u64 = 350;

pub(crate) fn work<H: Hands>(inbox: &mpsc::Receiver<Job>, hands: Result<H, String>) {
    let mut desk = hands.map(|hands| Desk { hands, elements: Vec::new(), view: None });
    while let Ok(job) = inbox.recv() {
        // Whoever asked may have given up: then nobody gets the answer.
        match (job, &mut desk) {
            (Job::Call { name, arguments, answer }, Ok(desk)) => {
                // Stopped while it waited for its turn: it is not done any more.
                if !answer.is_closed() {
                    let _ = answer.send(desk.call(&name, &arguments));
                }
            }
            (Job::Call { answer, .. } | Job::Picture(answer), Err(why)) => {
                let _ = answer.send(ToolOutput::failure(why.clone()));
            }
            (Job::Danger { name, arguments, answer }, Ok(desk)) => {
                let _ = answer.send(desk.danger(&name, &arguments));
            }
            (Job::Danger { answer, .. }, Err(_)) => {
                let _ = answer.send(None);
            }
            (Job::Context(answer), Ok(desk)) => {
                let _ = answer.send(desk.context());
            }
            (Job::Context(answer), Err(_)) => {
                let _ = answer.send(None);
            }
            (Job::Picture(answer), Ok(desk)) => {
                let _ = answer.send(desk.look(false).unwrap_or_else(ToolOutput::failure));
            }
        }
    }
}

/// From the pixels of the last picture to the screen's.
#[derive(Debug, Clone, Copy)]
struct View {
    left: i32,
    top: i32,
    scale: f64,
    width: u32,
    height: u32,
}

struct Desk<H> {
    hands: H,
    elements: Vec<Element>,
    view: Option<View>,
}

enum Target {
    Element(usize),
    Place(i32, i32),
}

impl<H: Hands> Desk<H> {
    fn call(&mut self, name: &str, arguments: &Map<String, Value>) -> ToolOutput {
        let acts = !matches!(name, "list_windows" | "read_window" | "look_at_screen" | "wait");
        if acts && self.hands.stopped() {
            return ToolOutput { stopped: true, ..ToolOutput::failure("the person pressed Esc") };
        }
        let done = self.do_it(name, arguments).unwrap_or_else(ToolOutput::failure);
        if acts && !done.failed {
            self.hands.wait(SETTLE);
        }
        done
    }

    fn do_it(&mut self, name: &str, arguments: &Map<String, Value>) -> Result<ToolOutput, String> {
        let done = |text: &str| Ok(ToolOutput::text(text));
        match name {
            "list_windows" => {
                let lines: Vec<String> =
                    self.hands.windows()?.iter().map(|window| format!("- {} ({})", window.title, window.app)).collect();
                done(if lines.is_empty() { "No window is open.".to_owned() } else { lines.join("\n") }.as_str())
            }
            "read_window" => self.read(),
            "look_at_screen" => self.look(flag(arguments, "whole_screen")),
            "wait" => {
                let seconds = arguments.get("seconds").and_then(Value::as_f64).unwrap_or(1.0).clamp(0.1, 10.0);
                self.hands.wait((seconds * 1000.0) as u64);
                done("Waited.")
            }
            "open" => self.open(text(arguments, "what")?),
            "switch_to_window" => {
                let wanted = text(arguments, "window")?;
                let windows = self.hands.windows()?;
                let names: Vec<String> = windows.iter().map(|w| format!("{} ({})", w.title, w.app)).collect();
                let index = best(wanted, &names).map_err(|why| format!("{why} Open windows: {}", names.join("; ")))?;
                self.hands.switch_to(windows[index].id)?;
                self.forget();
                done(&format!("Now in {}.", names[index]))
            }
            "click" => {
                let button = if arguments.get("button").and_then(Value::as_str) == Some("right") {
                    Button::Right
                } else {
                    Button::Left
                };
                let times = if flag(arguments, "double") { 2 } else { 1 };
                match self.target(arguments)?.ok_or("say which element, or x and y")? {
                    Target::Element(index) => {
                        if !self.elements[index].enabled {
                            return Err("that element is disabled now".to_owned());
                        }
                        self.hands.press(index, button, times)?;
                    }
                    Target::Place(x, y) => self.hands.click(x, y, button, times)?,
                }
                done("Clicked. Look again to see what changed.")
            }
            "type_text" => {
                let focus = self.hands.focus();
                if focus.password {
                    return Err("this is a password field: only the person types there. Ask them to".to_owned());
                }
                self.hands.write(text(arguments, "text")?)?;
                done(&format!("Typed into {}.", place_of(&focus)))
            }
            "press_keys" => {
                let keys = keys::parse(text(arguments, "keys")?)?;
                let times = arguments.get("times").and_then(Value::as_u64).unwrap_or(1).clamp(1, 50);
                for _ in 0..times {
                    self.hands.keys(&keys)?;
                }
                done("Pressed. Look again to see what changed.")
            }
            "scroll" => {
                let amount = arguments.get("amount").and_then(Value::as_i64).unwrap_or(5).clamp(1, 30) as i32;
                let (right, down) = match text(arguments, "direction")? {
                    "up" => (0, -amount),
                    "down" => (0, amount),
                    "left" => (-amount, 0),
                    "right" => (amount, 0),
                    other => return Err(format!("“{other}” is not a direction")),
                };
                let at = match self.target(arguments)? {
                    Some(Target::Place(x, y)) => Some((x, y)),
                    _ => None,
                };
                self.hands.scroll(at, right, down)?;
                done("Scrolled.")
            }
            _ => Err("there is no such tool".to_owned()),
        }
    }

    /// Judged by what is there now, not by what the model says.
    fn danger(&mut self, name: &str, arguments: &Map<String, Value>) -> Option<String> {
        match name {
            "click" => match self.target(arguments).ok()?? {
                Target::Element(index) => risk::of_press(&self.elements[index].name),
                Target::Place(x, y) => risk::of_press(&self.hands.name_at(x, y)),
            },
            "press_keys" => risk::of_keys(&keys::parse(text(arguments, "keys").ok()?).ok()?, &self.hands.focus()),
            "open" => risk::of_open(text(arguments, "what").ok()?),
            _ => None,
        }
    }

    fn context(&mut self) -> Option<Context> {
        let window = self.hands.window().ok()?;
        let selection = self.hands.selection().filter(|text| !text.trim().is_empty());
        Some(Context { window, selection: selection.map(|text| text.chars().take(LONGEST_SELECTION).collect()) })
    }

    fn read(&mut self) -> Result<ToolOutput, String> {
        let window = self.hands.window()?;
        self.elements = self.hands.elements()?;
        let mut said = format!("Window: {} ({})\n", window.title, window.app);
        for (index, element) in self.elements.iter().enumerate().take(MOST_ELEMENTS) {
            let _ = write!(said, "[{index}] {} \"{}\"", element.kind, cut(&element.name));
            if !element.value.is_empty() && element.value != element.name {
                let _ = write!(said, " = \"{}\"", cut(&element.value));
            }
            said.push_str(if element.enabled { "\n" } else { " (disabled)\n" });
        }
        match self.elements.len() {
            0 => said.push_str("Nothing in it can be read this way: use look_at_screen."),
            count if count > MOST_ELEMENTS => {
                let _ = write!(said, "(and {} more: scroll, or use look_at_screen)", count - MOST_ELEMENTS);
            }
            _ => {}
        }
        Ok(ToolOutput::text(said))
    }

    fn look(&mut self, whole_screen: bool) -> Result<ToolOutput, String> {
        let window = self.hands.window().unwrap_or_default();
        let Shot { image, left, top } = self.hands.shot(whole_screen)?;
        let (wide, high) = image.dimensions();
        if wide == 0 || high == 0 {
            return Err("the picture came out empty".to_owned());
        }
        let scale = (f64::from(wide.max(high)) / f64::from(LONGEST_SIDE)).max(1.0);
        let (width, height) = ((f64::from(wide) / scale) as u32, (f64::from(high) / scale) as u32);
        let (width, height) = (width.max(1), height.max(1));
        let small =
            if scale > 1.0 { image::imageops::resize(&image, width, height, FilterType::Triangle) } else { image };
        self.view = Some(View { left, top, scale, width, height });
        let what = if whole_screen {
            "The whole screen".to_owned()
        } else {
            format!("Window: {} ({})", window.title, window.app)
        };
        Ok(ToolOutput {
            text: format!("{what}. {width}x{height} pixels."),
            pictures: vec![picture(small)?],
            ..ToolOutput::default()
        })
    }

    fn open(&mut self, what: &str) -> Result<ToolOutput, String> {
        let is_place = what.contains("://") || what.contains(['\\', '/']) || what.contains(':');
        let (name, address) = if is_place {
            (what.to_owned(), what.to_owned())
        } else {
            let mut apps = self.hands.apps()?;
            let names: Vec<String> = apps.iter().map(|(name, _)| name.clone()).collect();
            let index = best(what, &names)?;
            apps.swap_remove(index)
        };
        self.hands.open(&address)?;
        self.forget();
        // Something new takes longer to show than a click.
        self.hands.wait(1200);
        Ok(ToolOutput::text(format!("Opened {name}. It may still be loading: look before going on.")))
    }

    fn target(&self, arguments: &Map<String, Value>) -> Result<Option<Target>, String> {
        let number = |name: &str| arguments.get(name).and_then(Value::as_f64);
        if let Some(index) = number("element") {
            let index = index as usize;
            return if index < self.elements.len() {
                Ok(Some(Target::Element(index)))
            } else {
                Err("there is no such element: use read_window again".to_owned())
            };
        }
        let (Some(x), Some(y)) = (number("x"), number("y")) else { return Ok(None) };
        let view = self.view.ok_or("there is no picture yet: use look_at_screen first")?;
        if x < 0.0 || y < 0.0 || x >= f64::from(view.width) || y >= f64::from(view.height) {
            return Err(format!("that is outside the picture, which has {}x{} pixels", view.width, view.height));
        }
        let place = |at: f64, corner: i32| corner + ((at + 0.5) * view.scale) as i32;
        Ok(Some(Target::Place(place(x, view.left), place(y, view.top))))
    }

    /// Another window: what was seen is no longer there.
    fn forget(&mut self) {
        self.elements.clear();
        self.view = None;
    }
}

fn flag(arguments: &Map<String, Value>, name: &str) -> bool {
    arguments.get(name).and_then(Value::as_bool).unwrap_or(false)
}

fn text<'a>(arguments: &'a Map<String, Value>, name: &str) -> Result<&'a str, String> {
    arguments
        .get(name)
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
        .ok_or_else(|| format!("“{name}” is missing"))
}

fn cut(text: &str) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() <= MOST_LETTERS { text } else { text.chars().take(MOST_LETTERS).chain(['…']).collect() }
}

fn place_of(focus: &Focus) -> String {
    if focus.name.is_empty() {
        format!("the window {}", cut(&focus.window))
    } else {
        format!("“{}”", cut(&focus.name))
    }
}

fn picture(image: RgbaImage) -> Result<Picture, String> {
    let mut bytes = Vec::new();
    image::DynamicImage::ImageRgba8(image)
        .into_rgb8()
        .write_with_encoder(JpegEncoder::new_with_quality(&mut bytes, 82))
        .map_err(|error| error.to_string())?;
    Ok(Picture { kind: "image/jpeg".to_owned(), base64: base64::engine::general_purpose::STANDARD.encode(bytes) })
}

/// The one of `names` that `wanted` means. Two that fit as well are no answer: opening the wrong one is
/// worse than asking.
fn best(wanted: &str, names: &[String]) -> Result<usize, String> {
    let plain = |text: &str| -> String {
        text.to_lowercase()
            .chars()
            .map(|c| match c {
                'á' | 'à' | 'â' | 'ã' => 'a',
                'é' | 'ê' => 'e',
                'í' => 'i',
                'ó' | 'ô' | 'õ' => 'o',
                'ú' | 'ü' => 'u',
                'ç' => 'c',
                c => c,
            })
            .collect()
    };
    let wanted_plain = plain(wanted.trim());
    if wanted_plain.is_empty() {
        return Err("no name was given".to_owned());
    }
    let wanted_words: Vec<&str> = wanted_plain.split_whitespace().collect();
    let score = |name: &String| {
        let name = plain(name);
        if name == wanted_plain {
            4
        } else if name.starts_with(&wanted_plain) {
            3
        } else if name.contains(&wanted_plain) {
            2
        } else {
            u8::from(wanted_words.iter().all(|word| name.contains(word)))
        }
    };
    let top = names.iter().map(score).max().unwrap_or(0);
    let found: Vec<usize> = (0..names.len()).filter(|index| top > 0 && score(&names[*index]) == top).collect();
    match found.as_slice() {
        [] => Err(format!("Found nothing called “{wanted}”.")),
        [one] => Ok(*one),
        // The shortest name is the thing itself; the others are it with something more.
        several => {
            let mut by_length = several.to_vec();
            by_length.sort_by_key(|index| names[*index].chars().count());
            let options = || several.iter().take(8).map(|index| names[*index].as_str()).collect::<Vec<_>>().join("; ");
            if names[by_length[0]].chars().count() < names[by_length[1]].chars().count() && top >= 3 {
                Ok(by_length[0])
            } else {
                Err(format!("“{wanted}” may be: {}. Say which.", options()))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_what_is_meant_and_asks_when_unsure() {
        let names: Vec<String> = [
            "Bloco de Notas",
            "Calculadora",
            "Word",
            "WordPad",
            "Visual Studio",
            "Visual Studio Code",
            "Olá - Chrome",
            "Oi - Chrome",
        ]
        .map(str::to_owned)
        .into();
        let found = |wanted: &str| best(wanted, &names).ok().map(|index| names[index].as_str());
        assert_eq!(found("bloco de notas"), Some("Bloco de Notas"));
        assert_eq!(found("calc"), Some("Calculadora"));
        assert_eq!(found("word"), Some("Word"));
        assert_eq!(found("visual studio"), Some("Visual Studio"));
        assert_eq!(found("code studio"), Some("Visual Studio Code"));
        assert_eq!(found("ola"), Some("Olá - Chrome"));
        assert_eq!(found("chrome"), None, "there are two");
        assert_eq!(found("photoshop"), None);
        assert_eq!(found(" "), None);
    }
}
