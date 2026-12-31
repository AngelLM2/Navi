//! What is written in the windows of Windows, by UI Automation: the way the programs that read the screen
//! for blind people do it.

use std::ops::Range;
use std::time::{Duration, Instant};

use uiautomation::patterns::{UIScrollItemPattern, UIScrollPattern, UITextPattern, UITextRange};
use uiautomation::types::{
    ControlType, Handle, TextAttribute, TextPatternRangeEndpoint as Edge, TextUnit, TreeScope, UIProperty,
};
use uiautomation::variants::Variant;
use uiautomation::{UIAutomation, UIElement};

use super::picture::{Picture, is_content};
use super::voice::WindowsVoice;
use super::{Area, Page, Place, Room, Voice, VoiceInfo, What, text, to_be_seen};
use crate::windows::{self as system, areas_of};

/// A browser only gets its text ready for others when somebody asks, and that takes it a moment.
const GETTING_READY: Duration = Duration::from_secs(4);
/// The mark of the main part of a page, in the numbers of UI Automation.
const MAIN: i32 = 80002;
/// The styles of titles: from “Heading 1” to “Heading 9”.
const TITLES: std::ops::RangeInclusive<i32> = 70001..=70009;
/// Paragraphs passed over, at most, to get from the menus to what is there to be read.
const MOST_MENUS: usize = 60;
/// How far a program may go that does not tell, in pixels.
const UNKNOWN: i32 = 100_000;
const WHEEL_ENDS: Duration = Duration::from_millis(420);
/// How many letters are enough to tell a language.
const SAMPLE: i32 = 2500;
pub(super) const CLOSED: &str = "a janela que eu estava lendo fechou ou mudou";
/// A picture, in the text of a page.
const PICTURE: char = '\u{FFFC}';

pub(super) struct WindowsRoom {
    automation: UIAutomation,
    voice: WindowsVoice,
    /// Of the person, that it knows of.
    escapes: u64,
    /// When it last looked for the Magnifier, and found it off.
    unmagnified: Option<Instant>,
    /// Where the pointer was the last time, and until when it is the person's, if they moved it.
    pointer: Option<(i32, i32)>,
    theirs_until: Option<Instant>,
}

impl WindowsRoom {
    pub(super) fn new() -> Result<Self, String> {
        system::start_here()?;
        let automation = UIAutomation::new_direct().map_err(|error| error.to_string())?;
        let voice = WindowsVoice::new()?;
        Ok(Self { automation, voice, escapes: 0, unmagnified: None, pointer: None, theirs_until: None })
    }
}

impl Room for WindowsRoom {
    fn voice(&mut self) -> &mut dyn Voice {
        &mut self.voice
    }

    fn voices(&mut self) -> Vec<VoiceInfo> {
        self.voice.voices()
    }

    fn begin(&mut self, what: &What) -> Result<Option<Box<dyn Page>>, String> {
        self.voice.begin();
        let What::Window { window, from } = what else { return Ok(None) };
        let failed = |error: uiautomation::Error| format!("não consegui ler esta janela: {error}");
        if let Some(page) = Written::open(&self.automation, *window, from.as_deref()).map_err(failed)? {
            return Ok(Some(Box::new(page?)));
        }
        let things = Things::open(&self.automation, *window, from.as_deref()).map_err(failed)?;
        // In a browser, what is around the page says nothing of it.
        let says_enough = |things: &Things| things.says_enough && !system::has_pages(*window);
        if things.as_ref().is_ok_and(says_enough) {
            return Ok(Some(Box::new(things?)));
        }
        // Only buttons, if that: what is written there may be in a picture.
        let page = documents_in(&self.automation, *window).unwrap_or_default().first().and_then(area_of);
        match Picture::open(*window, page, from.as_deref()) {
            Some(picture) => Ok(Some(Box::new(picture))),
            None => Ok(Some(Box::new(things?))),
        }
    }

    fn stopped(&mut self) -> bool {
        system::escaped(&mut self.escapes)
    }

    fn follow(&mut self, word: Area) {
        let now = Instant::now();
        if self.unmagnified.is_some_and(|looked| now.duration_since(looked) < Duration::from_secs(1)) {
            return;
        }
        let (times, left, top) = system::magnified();
        let screen = system::main_screen();
        if times <= 1.0 {
            (self.unmagnified, self.pointer) = (Some(now), None);
            return;
        }
        self.unmagnified = None;
        let part = |side: i32| (side as f32 / times).round() as i32;
        let shown = Area { left, top, right: left + part(screen.width()), bottom: top + part(screen.height()) };
        let there = system::pointer();
        if self.pointer.is_some() && self.pointer != there {
            self.theirs_until = Some(now + Duration::from_secs(4));
        }
        self.pointer = there;
        let may = self.theirs_until.is_none_or(|until| now >= until) && word.inside(&screen).is_some();
        if let Some(point) = to_be_seen(word, shown).filter(|_| may) {
            self.pointer = system::point_to(point);
        }
    }
}

type Uia<T> = uiautomation::Result<T>;

/// A document that tells its text.
struct Written {
    window: isize,
    document: UIElement,
    scroller: Option<UIScrollPattern>,
    /// All that is to be read, and the paragraph it is in.
    whole: UITextRange,
    here: UITextRange,
    /// In place of the letters of this paragraph, what its picture says of itself.
    picture: Option<String>,
    /// How much of the text is before the window, in hundredths, as it was told to be, and when.
    sought: Option<(f64, Instant)>,
    /// It was moved as by the wheel of the mouse, and that takes a moment to end.
    wheeled: Option<Instant>,
}

impl Written {
    /// Nothing if the window has no document that tells its text; or why this one cannot be read.
    fn open(automation: &UIAutomation, window: isize, from: Option<&str>) -> Uia<Option<Result<Self, String>>> {
        let Some((document, pattern)) = document_of(automation, window)? else { return Ok(None) };
        let everything = pattern.get_document_range()?;
        let marked = pattern.get_selection().unwrap_or_default().into_iter().next();
        let marked = marked.filter(|range| range.get_text(200).is_ok_and(|text| !text.trim().is_empty()));
        let (whole, here) = match (from, marked) {
            (Some(words), _) => {
                let Some(found) = find(&everything, words)? else {
                    return Ok(Some(Err(format!("não achei “{words}” nesta janela"))));
                };
                (everything, paragraph_at(&found)?)
            }
            (None, Some(marked)) => {
                let first = within(&paragraph_at(&marked)?, &marked)?;
                (marked, first)
            }
            (None, None) => begin_in_sight(automation, &document, &pattern, everything)?,
        };
        let scroller = document.get_pattern::<UIScrollPattern>().ok();
        Ok(Some(Ok(Self { window, document, scroller, whole, here, picture: None, sought: None, wheeled: None })))
    }

    /// These letters of the paragraph.
    fn part(&self, letters: &Range<usize>) -> Uia<UITextRange> {
        let part = system::copy_of(&self.here)?;
        if self.picture.is_some() {
            return Ok(part);
        }
        let count = |letters: usize| i32::try_from(letters).unwrap_or(i32::MAX);
        part.move_endpoint_by_range(Edge::End, &self.here, Edge::Start)?;
        part.move_endpoint_by_unit(Edge::End, TextUnit::Character, count(letters.end))?;
        part.move_endpoint_by_unit(Edge::Start, TextUnit::Character, count(letters.start))?;
        Ok(part)
    }

    /// How far it can go up and down, in pixels, by how tall its window is.
    fn room(&self, height: i32) -> Option<(f64, f64)> {
        let scroller = self.scroller.as_ref()?;
        let shown = scroller.get_vertical_view_size().ok().filter(|shown| *shown > 0.0 && *shown < 100.0)?;
        let at = scroller.get_vertical_scroll_percent().ok().filter(|at| *at >= 0.0)?;
        let more = f64::from(height) * (100.0 / shown - 1.0);
        Some((at, more))
    }

    /// Nothing when another tab is in its place, or the window is put away.
    fn view(&self) -> Option<Area> {
        if self.document.is_offscreen().unwrap_or(true) {
            return None;
        }
        let place = area_of(&self.document)?;
        place.inside(&system::area_of(self.window)?)
    }

    fn seek(&mut self, percent: f64) -> bool {
        const LEAVE_AS_IT_IS: f64 = -1.0;
        let percent = percent.clamp(0.0, 100.0);
        let done =
            self.scroller.as_ref().is_some_and(|scroller| scroller.set_scroll_percent(LEAVE_AS_IT_IS, percent).is_ok());
        if done {
            self.sought = Some((percent, Instant::now()));
        }
        done
    }
}

impl Page for Written {
    fn text(&mut self) -> Result<String, String> {
        let gone = |_| CLOSED.to_owned();
        let text = self.here.get_text(-1).map_err(gone)?;
        let is_picture = text.contains(PICTURE) && !text.chars().any(char::is_alphanumeric);
        self.picture = if is_picture { described(&self.here) } else { None };
        Ok(self.picture.clone().unwrap_or(text))
    }

    fn sample(&mut self) -> String {
        let rest = || {
            let rest = system::copy_of(&self.here)?;
            rest.move_endpoint_by_range(Edge::End, &self.whole, Edge::End)?;
            rest.get_text(SAMPLE)
        };
        rest().unwrap_or_default()
    }

    fn go(&mut self, forward: bool) -> Result<bool, String> {
        let mut go = || -> Uia<bool> {
            let next = system::copy_of(&self.here)?;
            if next.move_text(TextUnit::Paragraph, if forward { 1 } else { -1 })? == 0 {
                return Ok(false);
            }
            let next = within(&next, &self.whole)?;
            let is_further = if forward {
                next.compare_endpoints(Edge::Start, &self.here, Edge::Start)? > 0
            } else {
                next.compare_endpoints(Edge::Start, &self.here, Edge::Start)? < 0
            };
            if !is_further || next.compare_endpoints(Edge::Start, &next, Edge::End)? >= 0 {
                return Ok(false);
            }
            self.here = next;
            Ok(true)
        };
        go().map_err(|_| CLOSED.to_owned())
    }

    fn place(&mut self, letters: &Range<usize>) -> Option<Place> {
        let view = self.view()?;
        let lines = lines_of(&areas_of(&self.part(letters).ok()?));
        let (at, more) = self.room(view.height()).unwrap_or_else(|| {
            // Some programs scroll and do not say so. It is tried, and seen whether anything moved.
            if self.scroller.is_none() { (50.0, 2.0 * f64::from(UNKNOWN)) } else { (0.0, 0.0) }
        });
        let covered = lines
            .iter()
            .filter_map(|line| line.inside(&view))
            .next()
            .is_some_and(|line| !system::shows(self.window, line.middle()));
        let above = more * at / 100.0;
        Some(Place { lines, view, above: above.round() as i32, below: (more - above).round() as i32, covered })
    }

    fn scroll(&mut self, down: i32) -> bool {
        let Some(view) = self.view() else { return false };
        let Some((at, more)) = self.room(view.height()) else {
            self.wheeled = Some(Instant::now());
            return self.scroller.is_none() && system::wheel(self.window, view.middle(), down);
        };
        // Where it was told to be a moment ago counts more than where it says it is: it may say it late.
        let at = self.sought.filter(|(_, when)| when.elapsed() < Duration::from_millis(400)).map_or(at, |(to, _)| to);
        self.seek(at + 100.0 * f64::from(down) / more.max(1.0))
    }

    fn is_settled(&mut self) -> bool {
        if self.wheeled.is_some_and(|when| when.elapsed() < WHEEL_ENDS) {
            return false;
        }
        let Some((to, when)) = self.sought else { return true };
        let at = self.scroller.as_ref().and_then(|scroller| scroller.get_vertical_scroll_percent().ok());
        // The last pixel or two are lost in the rounding.
        let is_there = at.is_none_or(|at| (at - to).abs() < 0.5);
        if is_there && when.elapsed() > Duration::from_millis(60) {
            self.sought = None;
        }
        self.sought.is_none()
    }

    fn bring(&mut self, letters: &Range<usize>, time: usize) -> bool {
        let Ok(part) = self.part(letters) else { return false };
        // What one way does not do is tried in the next.
        match time {
            // Browsers take this one, and not the other.
            0 => {
                let _ = part
                    .get_enclosing_element()
                    .and_then(|element| element.get_pattern::<UIScrollItemPattern>())
                    .and_then(|item| item.scroll_into_view());
                true
            }
            1 => {
                let _ = part.scroll_into_view(true);
                true
            }
            // By how much of the text is before it.
            2 => {
                let before = || -> Uia<f64> {
                    let before = system::copy_of(&self.whole)?;
                    before.move_endpoint_by_range(Edge::End, &part, Edge::Start)?;
                    let count = |range: &UITextRange| -> Uia<f64> { Ok(range.get_text(-1)?.chars().count() as f64) };
                    Ok(100.0 * count(&before)? / count(&self.whole)?.max(1.0))
                };
                before().is_ok_and(|percent| self.seek(percent))
            }
            _ => false,
        }
    }
}

/// With fewer words than this, a window says little of what is in it.
const ENOUGH_WORDS: usize = 6;
const AROUND: [ControlType; 4] =
    [ControlType::TitleBar, ControlType::MenuBar, ControlType::StatusBar, ControlType::ScrollBar];

/// A window without a document: a dialog, the settings of a program. What is in it is said by its name, one
/// thing after the other, as it stands there.
struct Things {
    window: isize,
    things: Vec<(UIElement, String)>,
    at: usize,
    /// There is something written in it, besides the names of buttons.
    says_enough: bool,
}

impl Things {
    fn open(automation: &UIAutomation, window: isize, from: Option<&str>) -> Uia<Result<Self, String>> {
        let wanted = automation.create_cache_request()?;
        for property in [
            UIProperty::Name,
            UIProperty::ControlType,
            UIProperty::IsOffscreen,
            UIProperty::IsPassword,
            UIProperty::ValueValue,
            UIProperty::ToggleToggleState,
            UIProperty::SelectionItemIsSelected,
        ] {
            wanted.add_property(property)?;
        }
        let root = automation.element_from_handle(Handle::from(system::handle(window)))?;
        let all =
            root.find_all_build_cache(TreeScope::Descendants, &automation.get_control_view_condition()?, &wanted)?;
        // What goes around every window is not what is in this one.
        let around: Vec<Area> = all
            .iter()
            .filter(|thing| thing.get_cached_control_type().is_ok_and(|kind| AROUND.contains(&kind)))
            .filter_map(area_of)
            .collect();
        let mut things: Vec<(UIElement, String)> = Vec::new();
        for thing in all.into_iter().filter(|thing| !thing.is_cached_offscreen().unwrap_or(false)) {
            let Some(said) = said_of(&thing) else { continue };
            let is_around = area_of(&thing).is_some_and(|area| {
                let (x, y) = area.middle();
                around.iter().any(|other| other.holds(x, y, 0))
            });
            if is_around {
                continue;
            }
            // A button and the text on it are one thing.
            let is_again = things.last().is_some_and(|(_, last)| last.ends_with(&said));
            if !is_again {
                things.push((thing, said));
            }
        }
        if things.is_empty() {
            return Ok(Err("não consigo ler o que está escrito nesta janela".to_owned()));
        }
        let at = match from.map(str::to_lowercase) {
            Some(words) => things.iter().position(|(_, said)| said.to_lowercase().contains(&words)),
            None => Some(0),
        };
        let Some(at) = at else { return Ok(Err("não achei essas palavras nesta janela".to_owned())) };
        let written = things.iter().filter(|(thing, _)| is_content(thing));
        let says_enough = written.map(|(_, said)| said.split_whitespace().count()).sum::<usize>() >= ENOUGH_WORDS;
        Ok(Ok(Self { window, things, at, says_enough }))
    }
}

impl Page for Things {
    fn text(&mut self) -> Result<String, String> {
        if system::is_open(self.window) { Ok(self.things[self.at].1.clone()) } else { Err(CLOSED.to_owned()) }
    }

    fn sample(&mut self) -> String {
        self.things[self.at..].iter().map(|(_, said)| said.as_str()).collect::<Vec<_>>().join(" ")
    }

    fn go(&mut self, forward: bool) -> Result<bool, String> {
        let to = if forward { self.at.checked_add(1) } else { self.at.checked_sub(1) };
        let to = to.filter(|to| *to < self.things.len());
        self.at = to.unwrap_or(self.at);
        Ok(to.is_some())
    }

    fn place(&mut self, _letters: &Range<usize>) -> Option<Place> {
        let line = area_of(&self.things[self.at].0)?;
        let view = system::area_of(self.window)?;
        let covered = !system::shows(self.window, line.inside(&view)?.middle());
        Some(Place { lines: vec![line], view, above: 0, below: 0, covered })
    }

    fn scroll(&mut self, _down: i32) -> bool {
        false
    }

    fn is_settled(&mut self) -> bool {
        true
    }

    fn bring(&mut self, _letters: &Range<usize>, time: usize) -> bool {
        let item = self.things[self.at].0.get_pattern::<UIScrollItemPattern>();
        time == 0 && item.is_ok_and(|item| item.scroll_into_view().is_ok())
    }
}

/// What a thing is, and what it says; nothing for what is only a frame, or one of the window's own buttons.
fn said_of(thing: &UIElement) -> Option<String> {
    let kind = format!("{:?}", thing.get_cached_control_type().ok()?);
    let name = thing.get_cached_name().unwrap_or_default();
    let name = name.trim();
    let property = |property| thing.get_cached_property_value(property).ok();
    let is_on = |on: UIProperty| property(on).and_then(|value| TryInto::<bool>::try_into(value).ok()).unwrap_or(false);
    let is_checked =
        || property(UIProperty::ToggleToggleState).and_then(|value| TryInto::<i32>::try_into(value).ok()) == Some(1);
    let value = || {
        let value = property(UIProperty::ValueValue).and_then(|value| value.get_string().ok()).unwrap_or_default();
        value.trim().to_owned()
    };
    let has_name = name.chars().any(char::is_alphanumeric);
    let said = match kind.as_str() {
        "Edit" if thing.is_cached_password().unwrap_or(true) => format!("Campo de senha {name}."),
        "Edit" => match value() {
            // What matters is what is written, not what the box is called.
            text if text.chars().count() > 80 => text,
            text if text.is_empty() => format!("Campo {name}, vazio."),
            text => format!("Campo {name}: {text}."),
        },
        "ComboBox" | "Spinner" | "Slider" => format!("{name}: {}.", value()),
        _ if !has_name => return None,
        "Text" | "ListItem" | "DataItem" | "TreeItem" | "Header" | "HeaderItem" | "StatusBar" => name.to_owned(),
        "Button" | "SplitButton" => format!("Botão {name}."),
        "CheckBox" => format!("{name}, {}.", if is_checked() { "marcado" } else { "desmarcado" }),
        "RadioButton" => {
            let chosen = if is_on(UIProperty::SelectionItemIsSelected) { "escolhida" } else { "não escolhida" };
            format!("Opção {name}, {chosen}.")
        }
        "TabItem" => format!("Aba {name}."),
        "Hyperlink" => format!("Link {name}."),
        "MenuItem" => format!("Menu {name}."),
        "Image" => format!("Imagem: {name}."),
        _ => return None,
    };
    said.chars().any(char::is_alphanumeric).then_some(said)
}

fn area_of(element: &UIElement) -> Option<Area> {
    let place = element.get_bounding_rectangle().ok()?;
    let (left, top) = (place.get_left(), place.get_top());
    Some(Area { left, top, right: place.get_right(), bottom: place.get_bottom() })
}

/// The documents of a window that are in sight, the largest first.
pub(crate) fn documents_in(automation: &UIAutomation, window: isize) -> Uia<Vec<UIElement>> {
    let kind = Variant::from(ControlType::Document as i32);
    let is_document = automation.create_property_condition(UIProperty::ControlType, kind, None)?;
    let root = automation.element_from_handle(Handle::from(system::handle(window)))?;
    let mut found: Vec<(i64, UIElement)> = root
        .find_all(TreeScope::Subtree, &is_document)?
        .into_iter()
        // The pages of the other tabs may be there too.
        .filter(|document| !document.is_offscreen().unwrap_or(false))
        .filter_map(|document| {
            let area = area_of(&document)?;
            let size = i64::from(area.width().max(0)) * i64::from(area.height().max(0));
            (size > 0).then_some((size, document))
        })
        .collect();
    found.sort_by_key(|(size, _)| -size);
    Ok(found.into_iter().map(|(_, document)| document).collect())
}

/// Where the text of a window is: the largest of its documents that has one. Without any, the box that has the
/// keyboard.
fn document_of(automation: &UIAutomation, window: isize) -> Uia<Option<(UIElement, UITextPattern)>> {
    let has_pages = system::has_pages(window);
    let began = Instant::now();
    let mut seen: Option<Instant> = None;
    loop {
        // While a browser gets ready, what was just there may be gone.
        let found = documents_in(automation, window).unwrap_or_default();
        if !found.is_empty() {
            seen = seen.or_else(|| Some(Instant::now()));
        }
        let with_text = found.into_iter().find_map(|document| {
            let pattern = document.get_pattern::<UITextPattern>().ok()?;
            let text = pattern.get_document_range().ok()?.get_text(4000).ok()?;
            text.chars().any(char::is_alphanumeric).then_some((document, pattern))
        });
        if with_text.is_some() {
            return Ok(with_text);
        }
        // A page that is there and still has no text may be only a picture.
        let is_only_a_picture = seen.is_some_and(|seen| seen.elapsed() > GETTING_READY / 3);
        if !has_pages || is_only_a_picture || began.elapsed() > GETTING_READY {
            break;
        }
        std::thread::sleep(Duration::from_millis(120));
    }
    if has_pages {
        // What has the keyboard there is the address, or a search.
        return Ok(None);
    }
    let focused = automation.get_focused_element()?;
    let is_ours = system::root_of(focused.get_native_window_handle().map(Into::into).unwrap_or_default()) == window;
    if !is_ours || focused.is_password().unwrap_or(true) {
        return Ok(None);
    }
    Ok(focused.get_pattern::<UITextPattern>().ok().map(|pattern| (focused, pattern)))
}

/// From the first paragraph in sight, past the menus, to the end of what the page is about.
fn begin_in_sight(
    automation: &UIAutomation,
    document: &UIElement,
    pattern: &UITextPattern,
    everything: UITextRange,
) -> Uia<(UITextRange, UITextRange)> {
    let visible = pattern.get_visible_ranges().unwrap_or_default();
    let first = visible.iter().find(|range| range.get_text(20).is_ok_and(|text| !text.trim().is_empty()));
    let mut here = match first {
        Some(range) => paragraph_at(range)?,
        None => {
            let top = system::copy_of(&everything)?;
            top.move_endpoint_by_range(Edge::End, &everything, Edge::Start)?;
            paragraph_at(&top)?
        }
    };
    let main = automation
        .create_property_condition(UIProperty::LandmarkType, Variant::from(MAIN), None)
        .and_then(|is_main| document.find_first(TreeScope::Descendants, &is_main))
        .and_then(|main| pattern.get_range_from_child(&main));
    if let Ok(main) = main {
        let last_in_sight = visible.last().unwrap_or(&everything);
        let is_in_sight = main.compare_endpoints(Edge::Start, last_in_sight, Edge::End)? < 0
            && main.compare_endpoints(Edge::End, &here, Edge::Start)? > 0;
        if is_in_sight && main.get_text(-1)?.chars().count() > 80 {
            if here.compare_endpoints(Edge::Start, &main, Edge::Start)? < 0 {
                let top = system::copy_of(&main)?;
                top.move_endpoint_by_range(Edge::End, &main, Edge::Start)?;
                here = paragraph_at(&top)?;
            }
            let here = within(&here, &main)?;
            return Ok((main, here));
        }
    }
    // Without that mark, menus are told by their few words. If it is all like that, it is read from the first.
    let from = system::copy_of(&here)?;
    for _ in 0..MOST_MENUS {
        if text::is_prose(&here.get_text(400)?) || is_title(&here)? {
            return Ok((everything, here));
        }
        if here.move_text(TextUnit::Paragraph, 1)? == 0 {
            break;
        }
    }
    Ok((everything, from))
}

fn is_title(paragraph: &UITextRange) -> Uia<bool> {
    let first = system::copy_of(paragraph)?;
    first.move_endpoint_by_range(Edge::End, paragraph, Edge::Start)?;
    first.move_endpoint_by_unit(Edge::End, TextUnit::Character, 1)?;
    // Where there are several styles, or none, it is not a number that comes.
    let style: Uia<i32> = first.get_attribute_value(TextAttribute::StyleId).and_then(TryInto::try_into);
    Ok(style.is_ok_and(|style| TITLES.contains(&style)))
}

fn paragraph_at(range: &UITextRange) -> Uia<UITextRange> {
    let paragraph = system::copy_of(range)?;
    paragraph.move_endpoint_by_range(Edge::End, range, Edge::Start)?;
    paragraph.expand_to_enclosing_unit(TextUnit::Paragraph)?;
    Ok(paragraph)
}

/// The part of one that is in the other.
fn within(range: &UITextRange, whole: &UITextRange) -> Uia<UITextRange> {
    let part = system::copy_of(range)?;
    if part.compare_endpoints(Edge::Start, whole, Edge::Start)? < 0 {
        part.move_endpoint_by_range(Edge::Start, whole, Edge::Start)?;
    }
    if part.compare_endpoints(Edge::End, whole, Edge::End)? > 0 {
        part.move_endpoint_by_range(Edge::End, whole, Edge::End)?;
    }
    Ok(part)
}

/// These words, or the first of them: who asks may have written the others a little differently.
fn find(whole: &UITextRange, words: &str) -> Uia<Option<UITextRange>> {
    let words: Vec<&str> = words.split_whitespace().collect();
    for count in [words.len(), 6, 3] {
        if count == 0 || count > words.len() {
            continue;
        }
        // One that is not there comes as an error, or as nothing at all.
        if let Ok(found) = whole.find_text(&words[..count].join(" "), false, true)
            && found.get_text(1).is_ok_and(|text| !text.is_empty())
        {
            return Ok(Some(found));
        }
    }
    Ok(None)
}

/// What the pictures of a paragraph say they show.
fn described(paragraph: &UITextRange) -> Option<String> {
    let children = paragraph.get_children().unwrap_or_default();
    // In some browsers the paragraph is the picture itself.
    let itself = || paragraph.get_enclosing_element().into_iter().collect();
    let names: Vec<String> = if children.is_empty() { itself() } else { children }
        .iter()
        .filter_map(|child| child.get_name().ok())
        .map(|name| name.trim().to_owned())
        .filter(|name| name.chars().any(char::is_alphanumeric))
        .collect();
    (!names.is_empty()).then(|| format!("Imagem: {}.", names.join(". ")))
}

/// Several of a line (a link in the middle of it) are one; the ends of lines are none.
pub(super) fn lines_of(areas: &[Area]) -> Vec<Area> {
    let mut lines: Vec<Area> = Vec::new();
    for area in areas.iter().filter(|area| area.width() > 1 && area.height() > 1) {
        match lines.last_mut() {
            Some(line)
                if (i32::midpoint(area.top, area.bottom) - i32::midpoint(line.top, line.bottom)).abs()
                    < line.height() / 2
                    && area.left <= line.right + line.height() =>
            {
                line.left = line.left.min(area.left);
                line.top = line.top.min(area.top);
                line.right = line.right.max(area.right);
                line.bottom = line.bottom.max(area.bottom);
            }
            _ => lines.push(*area),
        }
    }
    lines
}
