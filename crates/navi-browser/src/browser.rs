//! One browser window that Navi opened: its tabs, what is on them, and using it.

use std::collections::HashSet;
use std::path::Path;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::process::{Child, Command};
use tokio::time::sleep;

use crate::find::Found;
use crate::page::{self, Element, Page, cut};
use crate::wire::{Tab, Wire};

const OPENING: Duration = Duration::from_secs(20);
/// Longer than any button's: what is judged is all of it, not only what fits in the reading.
const LONGEST_NAME: usize = 4000;
/// Larger pictures are made smaller by the providers anyway.
const WIDEST: f64 = 1568.0;

pub struct Browser {
    wire: Wire,
    /// Nothing when it was already open from before.
    child: Option<Child>,
    /// The tab in use.
    tab: Option<Tab>,
    pub page: Page,
    /// What Navi wrote in fields.
    written: HashSet<String>,
}

/// An element as it is now, which may not be as it was read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Now {
    pub role: String,
    pub name: String,
    pub password: bool,
    pub card: bool,
    /// It sends a form that is not a search.
    pub sends: bool,
}

impl Browser {
    /// `hidden` is for tests: the person sees what is done in their name.
    pub async fn open(found: &Found, profile: &Path, hidden: bool, place: Option<[i32; 4]>) -> Result<Self, String> {
        std::fs::create_dir_all(profile).map_err(|error| format!("could not make its folder: {error}"))?;
        let port = profile.join("DevToolsActivePort");
        // One left open by a Navi that is gone is taken up again.
        if let Some(wire) = connect(&port).await {
            return Self::start(wire, None).await;
        }
        let _ = std::fs::remove_file(&port);
        let mut command = Command::new(&found.path);
        command
            .arg("--remote-debugging-port=0")
            .arg(format!("--user-data-dir={}", profile.display()))
            .args(["--no-first-run", "--no-default-browser-check", "--hide-crash-restore-bubble"])
            .arg("--disable-session-crashed-bubble");
        match place {
            Some([left, top, width, height]) => {
                command.args([format!("--window-position={left},{top}"), format!("--window-size={width},{height}")])
            }
            None => command.arg("--window-size=1100,800"),
        };
        if hidden {
            command.arg("--headless=new");
        }
        command.arg("about:blank").stdin(std::process::Stdio::null());
        command.stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
        let mut child = command.spawn().map_err(|error| format!("could not open {}: {error}", found.name))?;
        let start = tokio::time::Instant::now();
        loop {
            if let Some(wire) = connect(&port).await {
                return Self::start(wire, Some(child)).await;
            }
            // It gave the address to one that is open already, and left.
            if start.elapsed() > Duration::from_secs(4) && matches!(child.try_wait(), Ok(Some(_))) {
                return Err("Navi's own browser window is already open in a way that cannot be used: ask the person to close it, and try again".to_owned());
            }
            if start.elapsed() > OPENING {
                return Err(format!("{} opened, but did not let itself be used", found.name));
            }
            sleep(Duration::from_millis(100)).await;
        }
    }

    async fn start(wire: Wire, child: Option<Child>) -> Result<Self, String> {
        let attach = json!({"autoAttach": true, "waitForDebuggerOnStart": false, "flatten": true});
        wire.call(None, "Target.setAutoAttach", attach).await?;
        let mut browser = Self { wire, child, tab: None, page: Page::default(), written: HashSet::new() };
        for _ in 0..50 {
            browser.tab = browser.tabs().first().cloned();
            if browser.tab.is_some() {
                return Ok(browser);
            }
            sleep(Duration::from_millis(50)).await;
        }
        browser.wire.call(None, "Target.createTarget", json!({"url": "about:blank"})).await?;
        sleep(Duration::from_millis(300)).await;
        browser.tab = browser.tabs().first().cloned();
        Ok(browser)
    }

    pub fn is_open(&self) -> bool {
        !self.wire.known().closed
    }

    pub async fn close(mut self) {
        // It may be closed already.
        let _ = self.wire.call(None, "Browser.close", json!({})).await;
        if let Some(child) = &mut self.child
            && tokio::time::timeout(Duration::from_secs(3), child.wait()).await.is_err()
        {
            let _ = child.kill().await;
        }
    }

    fn tabs(&self) -> Vec<Tab> {
        self.wire.known().tabs.iter().filter(|tab| tab.inside.is_none()).cloned().collect()
    }

    fn session(&self) -> Result<String, String> {
        let tab = self.tab.as_ref().filter(|tab| self.wire.known().tabs.contains(tab));
        tab.map(|tab| tab.session.clone()).ok_or_else(|| "that tab was closed: use open_page".to_owned())
    }

    /// The text of a `confirm` or `prompt` the page is waiting on.
    pub fn dialog(&self) -> Option<String> {
        self.wire.known().dialog.as_ref().map(|dialog| dialog.text.clone())
    }

    pub async fn answer_dialog(&self, accept: bool) -> Result<(), String> {
        let dialog = self.wire.known().dialog.clone().ok_or("no question is open on the page")?;
        self.wire.call(Some(&dialog.session), "Page.handleJavaScriptDialog", json!({"accept": accept})).await?;
        Ok(())
    }

    pub async fn go(&mut self, address: &str) -> Result<(), String> {
        let session = match self.session() {
            Ok(session) => session,
            Err(_) => {
                self.wire.call(None, "Target.createTarget", json!({"url": "about:blank"})).await?;
                sleep(Duration::from_millis(300)).await;
                self.tab = self.tabs().last().cloned();
                self.session()?
            }
        };
        let went = self.act(&session, "Page.navigate", json!({"url": address})).await?;
        match went["errorText"].as_str() {
            Some(why) if why != "net::ERR_ABORTED" => Err(format!("the page did not open: {why}")),
            _ => Ok(()),
        }
    }

    pub async fn back(&mut self) -> Result<(), String> {
        let session = self.session()?;
        let history = self.wire.call(Some(&session), "Page.getNavigationHistory", json!({})).await?;
        let at = history["currentIndex"].as_u64().unwrap_or(0) as usize;
        let before = at.checked_sub(1).and_then(|at| history["entries"].get(at)).ok_or("there is no page before")?;
        self.act(&session, "Page.navigateToHistoryEntry", json!({"entryId": before["id"]})).await?;
        Ok(())
    }

    /// To another tab, by its place in the list.
    pub async fn switch(&mut self, number: usize) -> Result<(), String> {
        let tab = self.tabs().get(number).cloned().ok_or("there is no such tab")?;
        self.wire.call(None, "Target.activateTarget", json!({"targetId": tab.target})).await?;
        self.tab = Some(tab);
        Ok(())
    }

    /// Something that may make the page ask a question, and then not answer until it is closed.
    async fn act(&self, session: &str, method: &str, params: Value) -> Result<Value, String> {
        let asking = async {
            loop {
                let changed = self.wire.changed.notified();
                if self.wire.known().dialog.is_some() {
                    return;
                }
                changed.await;
            }
        };
        tokio::select! {
            answer = self.wire.call(Some(session), method, params) => answer,
            () = asking => Ok(Value::Null),
        }
    }

    /// Waits for the page to stop changing, goes to a tab that was just opened, and reads it.
    pub async fn settle(&mut self, before: usize) -> Result<(), String> {
        sleep(Duration::from_millis(250)).await;
        let tabs = self.tabs();
        if tabs.len() > before
            && let Some(new) = tabs.last()
        {
            self.tab = Some(new.clone());
        }
        let session = self.session()?;
        let look =
            "document.readyState + ' ' + (document.body ? document.body.innerText.length : 0) + ' ' + location.href";
        let mut last = String::new();
        for _ in 0..30 {
            if self.dialog().is_some() {
                return Ok(());
            }
            // While it goes to another page there is nothing to ask.
            let now = self.evaluate(&session, look).await.unwrap_or_default();
            if now.starts_with("complete") && now == last {
                break;
            }
            last = now;
            sleep(Duration::from_millis(300)).await;
        }
        self.read().await
    }

    pub fn count(&self) -> usize {
        self.tabs().len()
    }

    async fn evaluate(&self, session: &str, what: &str) -> Result<String, String> {
        let asked = json!({"expression": what, "returnByValue": true, "timeout": 3000});
        let answer = self.act(session, "Runtime.evaluate", asked).await?;
        Ok(answer["result"]["value"].as_str().unwrap_or_default().to_owned())
    }

    pub async fn address(&self) -> String {
        let Ok(session) = self.session() else { return String::new() };
        self.evaluate(&session, "location.href").await.unwrap_or_default()
    }

    async fn read(&mut self) -> Result<(), String> {
        let session = self.session()?;
        let mut page = Page::default();
        self.read_frames(&session, &mut page).await?;
        let frames: Vec<Tab> =
            self.wire.known().tabs.iter().filter(|tab| tab.inside.as_deref() == Some(&session)).cloned().collect();
        for frame in frames {
            // An advertisement that does not answer is no reason to stop.
            let _ = self.read_frames(&frame.session, &mut page).await;
        }
        self.page = page;
        Ok(())
    }

    /// The page of a session and its frames of the same site.
    async fn read_frames(&self, session: &str, page: &mut Page) -> Result<(), String> {
        let tree = self.wire.call(Some(session), "Page.getFrameTree", json!({})).await?;
        let mut frames = Vec::new();
        frames_in(&tree["frameTree"], &mut frames);
        for (index, frame) in frames.iter().take(20).enumerate() {
            let read = self.wire.call(Some(session), "Accessibility.getFullAXTree", json!({"frameId": frame})).await;
            match read {
                Ok(tree) => {
                    page::add(page, session, tree["nodes"].as_array().map_or(&[], Vec::as_slice), &self.written);
                }
                Err(why) if index == 0 => return Err(why),
                Err(_) => {}
            }
        }
        Ok(())
    }

    /// Of the last reading.
    pub fn elements(&self) -> &[Element] {
        &self.page.elements
    }

    /// `text` is in small letters.
    pub fn has(&self, text: &str) -> bool {
        self.page.text.to_lowercase().contains(text)
    }

    pub fn element(&self, number: usize) -> Result<&Element, String> {
        self.page.elements.get(number).ok_or_else(|| "there is no such element: read the page again".to_owned())
    }

    /// What it is now. The page may have changed it since it was read.
    pub async fn now(&self, element: &Element) -> Result<Now, String> {
        let gone = |_| "it is not on the page any more: read the page again".to_owned();
        let asked = json!({"backendNodeId": element.node, "fetchRelatives": false});
        let tree =
            self.wire.call(Some(&element.session), "Accessibility.getPartialAXTree", asked).await.map_err(gone)?;
        let node = &tree["nodes"][0];
        let mut name = cut(node["name"]["value"].as_str().unwrap_or_default(), LONGEST_NAME);
        let asked = json!({"backendNodeId": element.node});
        let told = self.wire.call(Some(&element.session), "DOM.describeNode", asked).await.map_err(gone)?;
        let attributes: Vec<&str> =
            told["node"]["attributes"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
        let attribute = |wanted: &str| {
            attributes
                .as_chunks::<2>()
                .0
                .iter()
                .find(|pair| pair[0].eq_ignore_ascii_case(wanted))
                .map_or("", |pair| pair[1])
        };
        if name.is_empty() {
            let said = "function() { return (this.innerText || this.value || '').slice(0, 4000) }";
            name = cut(&self.on(element, said, &[]).await.unwrap_or_default(), LONGEST_NAME);
        }
        let sends = "function() { const b = this.closest ? this.closest('button, input') : null; \
            return b && b.form && (b.type === 'submit' || b.type === 'image') && b.form.method === 'post' ? 'yes' : '' }";
        let sends = self.on(element, sends, &[]).await.is_ok_and(|answer| answer == "yes");
        let fills = attribute("autocomplete").to_lowercase();
        Ok(Now {
            role: node["role"]["value"].as_str().unwrap_or_default().to_owned(),
            name,
            password: attribute("type").eq_ignore_ascii_case("password") || fills.contains("password"),
            card: fills.contains("cc-") || fills.contains("one-time-code"),
            sends,
        })
    }

    /// Runs `function` on the element.
    async fn on(&self, element: &Element, function: &str, arguments: &[&str]) -> Result<String, String> {
        let session = Some(element.session.as_str());
        let found = self.wire.call(session, "DOM.resolveNode", json!({"backendNodeId": element.node})).await?;
        let arguments: Vec<Value> = arguments.iter().map(|argument| json!({"value": argument})).collect();
        let asked = json!({
            "objectId": found["object"]["objectId"], "functionDeclaration": function, "arguments": arguments, "returnByValue": true,
        });
        let answer = self.act(&element.session, "Runtime.callFunctionOn", asked).await?;
        if let Some(why) = answer["exceptionDetails"]["exception"]["description"].as_str() {
            return Err(cut(why, 200));
        }
        Ok(answer["result"]["value"].as_str().unwrap_or_default().to_owned())
    }

    /// Brings it into sight and gives its middle, if nothing covers it.
    async fn place(&self, element: &Element) -> Result<(f64, f64), String> {
        let session = Some(element.session.as_str());
        let node = json!({"backendNodeId": element.node});
        self.wire
            .call(session, "DOM.scrollIntoViewIfNeeded", node.clone())
            .await
            .map_err(|_| "it is hidden, or not on the page any more: read the page again")?;
        let quads = self.wire.call(session, "DOM.getContentQuads", node).await?;
        let quad: Vec<f64> = quads["quads"][0].as_array().into_iter().flatten().filter_map(Value::as_f64).collect();
        let [x1, y1, x2, y2, x3, y3, x4, y4] = quad[..] else {
            return Err("it has no place on the page: it may be hidden".to_owned());
        };
        let (x, y) = ((x1 + x2 + x3 + x4) / 4.0, (y1 + y2 + y3 + y4) / 4.0);
        // What is really there: a cookie notice over the button would take the click.
        let there = "function() { const box = this.getBoundingClientRect(); \
            const top = this.getRootNode().elementFromPoint(box.x + box.width / 2, box.y + box.height / 2); \
            if (!top || this.contains(top) || top.contains(this) || (this.labels && [...this.labels].some(l => l.contains(top)))) return ''; \
            return (top.closest('[role=dialog],[role=alertdialog],dialog') || top).innerText?.slice(0, 120) || top.tagName }";
        let over = self.on(element, there, &[]).await.unwrap_or_default();
        if over.is_empty() { Ok((x, y)) } else { Err(format!("something is over it: “{}”", cut(&over, 120))) }
    }

    pub async fn click(&self, element: &Element) -> Result<(), String> {
        let (x, y) = self.place(element).await?;
        for (kind, buttons) in [("mouseMoved", 0), ("mousePressed", 1), ("mouseReleased", 0)] {
            let button = if kind == "mouseMoved" { "none" } else { "left" };
            let event = json!({"type": kind, "x": x, "y": y, "button": button, "buttons": buttons, "clickCount": 1});
            self.act(&element.session, "Input.dispatchMouseEvent", event).await?;
        }
        Ok(())
    }

    /// Writes in place of what was there.
    pub async fn write(&mut self, element: &Element, text: &str) -> Result<(), String> {
        let session = element.session.as_str();
        self.wire
            .call(Some(session), "DOM.focus", json!({"backendNodeId": element.node}))
            .await
            .map_err(|_| "nothing can be written there")?;
        let all = "function() { if (this.select) this.select(); else { const r = document.createRange(); \
            r.selectNodeContents(this); const s = getSelection(); s.removeAllRanges(); s.addRange(r) } }";
        self.on(element, all, &[]).await?;
        if text.is_empty() {
            return self.press(session, "Delete").await;
        }
        self.written.insert(cut(text, page::LONGEST_NAME));
        self.act(session, "Input.insertText", json!({"text": text})).await?;
        Ok(())
    }

    pub async fn press(&self, session: &str, key: &str) -> Result<(), String> {
        let (code, number, text) = match key {
            "Enter" => ("Enter", 13, "\r"),
            "Escape" => ("Escape", 27, ""),
            "Delete" => ("Delete", 46, ""),
            _ => return Err("there is no such key".to_owned()),
        };
        for kind in ["keyDown", "keyUp"] {
            let mut event = json!({"type": kind, "key": key, "code": code, "windowsVirtualKeyCode": number});
            if kind == "keyDown" && !text.is_empty() {
                event["text"] = text.into();
            }
            self.act(session, "Input.dispatchKeyEvent", event).await?;
        }
        Ok(())
    }

    /// Picks an option of a list by what is written on it.
    pub async fn choose(&self, element: &Element, option: &str) -> Result<(), String> {
        let pick = "function(wanted) { const plain = t => t.trim().toLowerCase(); \
            const all = [...(this.options || [])]; \
            const one = all.find(o => plain(o.text) === plain(wanted)) || all.find(o => plain(o.text).includes(plain(wanted))); \
            if (!one) return 'no'; this.value = one.value; \
            this.dispatchEvent(new Event('input', {bubbles: true})); this.dispatchEvent(new Event('change', {bubbles: true})); return 'ok' }";
        match self.on(element, pick, &[option]).await?.as_str() {
            "ok" => Ok(()),
            _ => Err("it is not a simple list, or has no such option: click it and read the page".to_owned()),
        }
    }

    pub async fn scroll(&self, down: bool) -> Result<(), String> {
        let session = self.session()?;
        let by = if down { "0.85" } else { "-0.85" };
        self.evaluate(&session, &format!("window.scrollBy(0, innerHeight * {by}); ''")).await?;
        Ok(())
    }

    /// What is in sight, as a JPEG in base64.
    pub async fn picture(&self) -> Result<String, String> {
        let session = self.session()?;
        // A card's number and code are not in the picture either.
        let hide = "document.querySelectorAll('input[autocomplete^=\"cc-\"], input[autocomplete=\"one-time-code\"]')\
            .forEach(field => field.style.webkitTextSecurity = 'disc'); ''";
        self.evaluate(&session, hide).await?;
        let size = self.wire.call(Some(&session), "Page.getLayoutMetrics", json!({})).await?;
        let view = &size["cssVisualViewport"];
        let side = |name: &str| view[name].as_f64().unwrap_or(0.0);
        let (wide, high) = (side("clientWidth"), side("clientHeight"));
        let scale = (WIDEST / wide.max(high).max(1.0)).min(1.0);
        let clip = json!({"x": side("pageX"), "y": side("pageY"), "width": wide, "height": high, "scale": scale});
        let asked = json!({"format": "jpeg", "quality": 78, "clip": clip});
        let picture = self.wire.call(Some(&session), "Page.captureScreenshot", asked).await?;
        picture["data"].as_str().map(str::to_owned).ok_or_else(|| "the picture came out empty".to_owned())
    }

    /// The page as the model gets it, from the letter `from` on.
    pub async fn told(&self, from: usize, most: usize) -> String {
        let mut text = String::new();
        for alert in std::mem::take(&mut self.wire.known().alerts) {
            text.push_str(&format!("The page said: “{}”\n", cut(&alert, 300)));
        }
        if let Some(dialog) = self.dialog() {
            let asks = cut(&dialog, 300);
            return format!(
                "{text}The page is asking “{asks}”, and waits. The person decides: use move_on_page to accept or refuse."
            );
        }
        let session = self.session().unwrap_or_default();
        let title = self.evaluate(&session, "document.title").await.unwrap_or_default();
        text.push_str(&format!("Page: {} ({})\n", cut(&title, 160), self.address().await));
        let tabs = self.tabs();
        if tabs.len() > 1 {
            let at = tabs.iter().position(|tab| Some(tab) == self.tab.as_ref()).unwrap_or(0);
            text.push_str(&format!("Tab {at} of 0 to {}\n", tabs.len() - 1));
        }
        let total = self.page.text.chars().count();
        text.extend(self.page.text.chars().skip(from).take(most));
        if from + most < total {
            text.push_str(&format!("\n(There is more: read_page with from={}, of {total})", from + most));
        } else if self.page.text.trim().is_empty() {
            text.push_str("(Nothing can be read on it: use look_at_page)");
        }
        text
    }
}

async fn connect(port: &Path) -> Option<Wire> {
    let text = std::fs::read_to_string(port).ok()?;
    let (number, place) = text.trim().split_once('\n')?;
    let number: u16 = number.trim().parse().ok()?;
    let address = format!("ws://127.0.0.1:{number}{}", place.trim());
    tokio::time::timeout(Duration::from_secs(5), Wire::open(&address)).await.ok()?.ok()
}

fn frames_in(tree: &Value, all: &mut Vec<String>) {
    if let Some(id) = tree["frame"]["id"].as_str() {
        all.push(id.to_owned());
    }
    for child in tree["childFrames"].as_array().into_iter().flatten() {
        frames_in(child, all);
    }
}
