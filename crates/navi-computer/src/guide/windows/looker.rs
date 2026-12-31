//! What is on the screen, by the names that Windows gives to those who cannot see it.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use navi_core::data::guides::{self, ADDRESS, Thing};
use uiautomation::core::{UICacheRequest, UICondition};
use uiautomation::patterns::{
    UIExpandCollapsePattern, UIInvokePattern, UISelectionItemPattern, UITextPattern, UITogglePattern, UIValuePattern,
};
use uiautomation::types::{ControlType, Handle, Point, TreeScope, UIProperty};
use uiautomation::variants::Variant;
use uiautomation::{UIAutomation, UIElement};
use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GW_OWNER, GWL_STYLE, GetWindow, GetWindowLongPtrW, IsWindowVisible,
};

use super::super::{At, Field};
use crate::reading::Area;
use crate::windows as system;

pub(super) type Uia<T> = uiautomation::Result<T>;

/// Looking at everything there is takes long: it is not done more often.
const BROADLY: Duration = Duration::from_millis(1100);
/// From what is under the pointer to what is pressed: an icon inside a button inside a row.
const LEVELS: usize = 10;
const SAME_PLACE: i32 = 2;
const LONGEST_NAME: usize = 120;
const LONGEST_TEXT: i32 = 2000;
/// The box of the address: of Chrome and the others made of it, and of Firefox.
const OMNIBOX: &str = "OmniboxViewViews";
const URLBAR: &str = "urlbar-input";

/// What the window in front shows, if it is a browser.
#[derive(Clone)]
pub(super) struct Page {
    pub window: isize,
    pub title: String,
    pub address: String,
    pub document: Option<UIElement>,
    pub area: Option<Area>,
    pub looked: Instant,
}

// SAFETY: every thread that has one began with `start_here_freely`: they share an apartment, and there what UI
// Automation gives may be used by any of them.
unsafe impl Send for Page {}

/// The page is looked for by one, and used by both.
pub(super) type Shown = Arc<Mutex<Option<Page>>>;

/// What is at a point of the screen, or has the keyboard.
pub(super) struct Noticed {
    pub place: (i32, i32),
    pub at: At,
    /// To ask more of it, if it is something.
    pub element: Option<UIElement>,
    /// The box that has the keyboard, if it is one.
    pub field: Option<Field>,
    /// Which one it is of those with the same name takes longer to know.
    pub is_placed: bool,
    pub since: Instant,
}

// SAFETY: as for the page.
unsafe impl Send for Noticed {}

impl Noticed {
    pub(super) fn only(place: (i32, i32), at: At) -> Self {
        Self { place, at, element: None, field: None, is_placed: true, since: Instant::now() }
    }
}

pub(super) struct Looker {
    automation: UIAutomation,
    shown: Shown,
    /// What was found by looking at everything there is, for what, and when.
    broadly: Option<(Thing, Vec<UIElement>, Instant)>,
}

impl Looker {
    /// In a thread that began with `start_here_freely`.
    pub(super) fn new(shown: Shown) -> Result<Self, String> {
        let automation = UIAutomation::new_direct().map_err(|error| error.to_string())?;
        Ok(Self { automation, shown, broadly: None })
    }

    fn page(&self) -> Option<Page> {
        self.shown.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    pub(super) fn page_of(&self, window: isize) -> Option<Page> {
        self.page().filter(|page| page.window == window)
    }

    pub(super) fn shows(&self, page: Page) {
        *self.shown.lock().unwrap_or_else(PoisonError::into_inner) = Some(page);
    }

    pub(super) fn automation(&self) -> &UIAutomation {
        &self.automation
    }

    // ---- by its name ----

    fn named(&self, name: &str) -> Uia<UICondition> {
        self.automation.create_property_condition(UIProperty::Name, Variant::from(name), None)
    }

    /// Where to look for something, the likeliest first: what is open over the window in front, like a menu, and
    /// the page in sight; then all of the window. The pages of the other tabs may be in it too.
    fn roots(&self, front: isize) -> [Vec<UIElement>; 2] {
        let page = self.page_of(front).and_then(|page| page.document);
        let front = system::handle(front);
        if front.is_invalid() {
            return [Vec::new(), Vec::new()];
        }
        let mut windows: Vec<HWND> = Vec::new();
        // SAFETY: `add` gets this very vector back, only during the call. What fails leaves it shorter.
        unsafe {
            let _ = EnumWindows(Some(system::add), LPARAM(&raw mut windows as isize));
        }
        windows.retain(|window| *window != front && is_opened_from(*window, front));
        let element = |window: HWND| self.automation.element_from_handle(Handle::from(window)).ok();
        [windows.into_iter().filter_map(element).chain(page).collect(), element(front).into_iter().collect()]
    }

    /// Everything that is like this one, by its name, in the first place that has any; first by the very same name.
    pub(super) fn all_like(&mut self, thing: &Thing, front: isize) -> Vec<UIElement> {
        let Ok(exact) = self.named(&thing.name) else { return Vec::new() };
        let places = self.roots(front);
        for (at, roots) in places.iter().enumerate() {
            let found = roots.iter().filter_map(|root| root.find_all(TreeScope::Descendants, &exact).ok()).flatten();
            let all: Vec<UIElement> = found
                .filter(|element| kind_of(element).is_some_and(|kind| thing.is_like(&kind)))
                .filter(|element| at == 0 || !is_of_another_tab(element, front))
                .collect();
            if !all.is_empty() {
                return all;
            }
        }
        if let Some((of, all, when)) = &self.broadly
            && when.elapsed() < BROADLY
        {
            // Until it looks again, what it found is what there is.
            let is_same = (&of.kind, &of.name) == (&thing.kind, &thing.name);
            let is_there = |element: &&UIElement| element.get_process_id().is_ok();
            return if is_same { all.iter().filter(is_there).cloned().collect() } else { Vec::new() };
        }
        let all = self.almost_like(thing, &places, front);
        self.broadly = Some((thing.clone(), all.clone(), Instant::now()));
        all
    }

    /// “Entrada (3)” is “Entrada (5)” today. If more than one could be it, none is.
    fn almost_like(&self, thing: &Thing, places: &[Vec<UIElement>], front: isize) -> Vec<UIElement> {
        let Ok((pressed, wanted)) = self.what_is_pressed() else { return Vec::new() };
        let name_of = |element: &UIElement| short(&element.get_cached_name().unwrap_or_default());
        for (at, roots) in places.iter().enumerate() {
            let found = roots
                .iter()
                .filter_map(|root| root.find_all_build_cache(TreeScope::Descendants, &pressed, &wanted).ok())
                .flatten();
            let of_its_kind: Vec<UIElement> = found
                .filter(|element| {
                    let kind = element.get_cached_control_type().map(|kind| format!("{kind:?}")).unwrap_or_default();
                    thing.is_like(&kind)
                })
                .collect();
            let these = |is_it: &dyn Fn(&str) -> bool| -> Vec<UIElement> {
                let named = of_its_kind.iter().filter(|element| is_it(&name_of(element)));
                named.filter(|element| at == 0 || !is_of_another_tab(element, front)).cloned().collect()
            };
            let is_called = these(&|name| thing.is_called(name));
            if !is_called.is_empty() {
                return is_called;
            }
            let almost = these(&|name| thing.is_almost(name));
            let is_one = almost.windows(2).all(|pair| name_of(&pair[0]) == name_of(&pair[1]));
            if !almost.is_empty() && is_one {
                return almost;
            }
        }
        Vec::new()
    }

    fn what_is_pressed(&self) -> Uia<(UICondition, UICacheRequest)> {
        let is = |kind: ControlType| {
            self.automation.create_property_condition(UIProperty::ControlType, Variant::from(kind as i32), None)
        };
        let mut any = is(ControlType::Button)?;
        for kind in [
            ControlType::Hyperlink,
            ControlType::MenuItem,
            ControlType::TabItem,
            ControlType::ListItem,
            ControlType::TreeItem,
            ControlType::DataItem,
            ControlType::CheckBox,
            ControlType::RadioButton,
            ControlType::SplitButton,
            ControlType::ComboBox,
            ControlType::Edit,
            ControlType::Image,
        ] {
            any = self.automation.create_or_condition(any, is(kind)?)?;
        }
        let wanted = self.automation.create_cache_request()?;
        wanted.add_property(UIProperty::Name)?;
        wanted.add_property(UIProperty::ControlType)?;
        Ok((any, wanted))
    }

    pub(super) fn address_bar(&self, front: isize) -> Option<UIElement> {
        let is = |property: UIProperty, value: &str| {
            self.automation.create_property_condition(property, Variant::from(value), None)
        };
        let either = is(UIProperty::ClassName, OMNIBOX)
            .and_then(|omnibox| self.automation.create_or_condition(omnibox, is(UIProperty::AutomationId, URLBAR)?));
        let root = self.automation.element_from_handle(Handle::from(system::handle(front))).ok()?;
        root.find_first(TreeScope::Descendants, &either.ok()?).ok()
    }

    /// How many with the same name come before it, and how many there are besides it.
    fn place_among(&mut self, element: &UIElement, thing: &Thing, front: isize) -> (usize, usize) {
        if thing.name.is_empty() {
            return (0, 0);
        }
        let all = self.all_like(thing, front);
        // Gone with the page, it is not one of those that are there now.
        let is_it = |other: &UIElement| self.automation.compare_elements(element, other).unwrap_or(false);
        all.iter().position(is_it).map_or((0, 0), |nth| (nth, all.len() - 1))
    }

    /// Which one it is, of those with the same name.
    pub(super) fn place(&mut self, noticed: &mut Noticed, front: isize) {
        if noticed.is_placed {
            return;
        }
        noticed.is_placed = true;
        let Some(element) = &noticed.element else { return };
        if let At::Thing { thing, .. } = &mut noticed.at {
            (thing.nth, thing.twins) = self.place_among(element, thing, front);
        }
        if let (Some(field), At::Thing { thing, .. }) = (&mut noticed.field, &noticed.at) {
            field.thing = thing.clone();
        }
    }

    // ---- at a point ----

    /// What is there, but for which one it is of those with the same name.
    pub(super) fn look_at(&self, x: i32, y: i32) -> Noticed {
        let since = Instant::now();
        let only = |at: At| Noticed { since, ..Noticed::only((x, y), at) };
        let window = system::window_at(x, y);
        if let Some(at) = whose(system::handle(window)) {
            return only(at);
        }
        // What opens over the page, like a menu, is a window of its own. In an empty tab there is no page at all.
        let is_around = |page: Page| page.area.is_none_or(|area| !area.holds(x, y, 0));
        let around = system::has_pages(window) && self.page_of(window).is_some_and(is_around);
        // The press is known, and not of what: whoever teaches says it.
        match self.what_is_at(x, y) {
            // The whole window is no answer: it is still getting ready to say what is in it.
            Ok((_, thing, _)) if thing.kind == "Window" && system::has_pages(window) => only(nameless(around)),
            // A list that opened over the page: Chrome tells what is under it.
            Ok((element, _, _)) if !self.is_in(&element, window) => {
                only(self.by_place(x, y).map_or_else(|| nameless(around), |noticed| noticed.at))
            }
            // Of a page that is gone, Firefox tells for a moment what was there.
            Ok((element, _, _)) if !area_of(&element).is_some_and(|area| area.holds(x, y, 1)) => only(nameless(around)),
            Ok((element, thing, writes)) => {
                let text = writes.then(|| text_if_told(&element, &thing)).flatten();
                let at = At::Thing { thing, writes, text, read: Instant::now(), around };
                Noticed { element: Some(element), is_placed: false, ..only(at) }
            }
            Err(_) => only(nameless(around)),
        }
    }

    /// Is it of the window that is at that point?
    fn is_in(&self, element: &UIElement, window: isize) -> bool {
        if system::in_front() == window {
            return true;
        }
        let Ok(walker) = self.automation.get_control_view_walker() else { return true };
        let mut here = element.clone();
        // A page may be as deep as this, and its things have no window of their own.
        for _ in 0..80 {
            let own: HWND = here.get_native_window_handle().map(HWND::from).unwrap_or_default();
            if !own.is_invalid() {
                return system::root_of(own) == window;
            }
            match walker.get_parent(&here) {
                Ok(parent) => here = parent,
                Err(_) => return true,
            }
        }
        true
    }

    /// The smallest thing of the page in front that is there. Right after a page opens, Firefox knows what is in
    /// it, and does not know yet what is at a point.
    pub(super) fn by_place(&self, x: i32, y: i32) -> Option<Noticed> {
        let page = self.page().filter(|page| page.area.is_some_and(|area| area.holds(x, y, 0)))?;
        let (pressed, wanted) = self.what_is_pressed().ok()?;
        wanted.add_property(UIProperty::BoundingRectangle).ok()?;
        let all = page.document?.find_all_build_cache(TreeScope::Descendants, &pressed, &wanted).ok()?;
        let size_if_there = |element: &UIElement| {
            let place = element.get_cached_bounding_rectangle().ok()?;
            let (left, top) = (place.get_left(), place.get_top());
            let area = Area { left, top, right: place.get_right(), bottom: place.get_bottom() };
            area.holds(x, y, 0).then(|| i64::from(area.width()) * i64::from(area.height()))
        };
        let (_, element) = all
            .into_iter()
            .filter_map(|element| Some((size_if_there(&element)?, element)))
            .min_by_key(|(size, _)| *size)?;
        let kind = kind_of(&element)?;
        let writes = is_written_in(&element, &kind);
        let thing = if writes { box_of(&element, &kind) } else { Thing::new(&kind, &self.name_of(&element)) };
        if thing.name.is_empty() {
            return None;
        }
        let text = writes.then(|| text_if_told(&element, &thing)).flatten();
        let at = At::Thing { thing, writes, text, read: Instant::now(), around: false };
        Some(Noticed { element: Some(element), is_placed: false, ..Noticed::only((x, y), at) })
    }

    /// Is it that one, or something in it?
    pub(super) fn is_inside(&self, element: &UIElement, holder: &UIElement) -> bool {
        let Ok(walker) = self.automation.get_control_view_walker() else { return true };
        let mut here = element.clone();
        for _ in 0..40 {
            if self.automation.compare_elements(&here, holder).unwrap_or(false) {
                return true;
            }
            match walker.get_parent(&here) {
                Ok(parent) => here = parent,
                Err(_) => return false,
            }
        }
        false
    }

    /// What the person is really pressing: the button around the icon, the row around the word.
    fn what_is_at(&self, x: i32, y: i32) -> Uia<(UIElement, Thing, bool)> {
        let under = self.automation.element_from_point(Point::new(x, y))?;
        let walker = self.automation.get_control_view_walker()?;
        let mut here = under.clone();
        for _ in 0..LEVELS {
            let kind = kind_of(&here).unwrap_or_default();
            if matches!(kind.as_str(), "Window" | "Pane" | "TitleBar") {
                break;
            }
            if is_written_in(&here, &kind) {
                let thing = box_of(&here, &kind);
                return Ok((here, thing, true));
            }
            if kind == "Document" {
                break;
            }
            if is_pressed(&here, &kind) {
                let name = self.name_of(&here);
                return Ok((here, Thing::new(&kind, &name), false));
            }
            here = walker.get_parent(&here)?;
        }
        // A page may answer to a press anywhere: the words that are there are its name.
        let kind = kind_of(&under).unwrap_or_default();
        let name = if kind == "Document" || kind == "Pane" { String::new() } else { short(&under.get_name()?) };
        Ok((under, Thing::new(&kind, &name), false))
    }

    /// What is written on it, or inside it.
    fn name_of(&self, element: &UIElement) -> String {
        let name = short(&element.get_name().unwrap_or_default());
        if !name.is_empty() {
            return name;
        }
        let inside = || -> Uia<String> {
            let is_nameless = self.named("")?;
            let has_name = self.automation.create_not_condition(is_nameless)?;
            element.find_first(TreeScope::Descendants, &has_name)?.get_name()
        };
        let inside = short(&inside().unwrap_or_default());
        if inside.is_empty() { short(&element.get_help_text().unwrap_or_default()) } else { inside }
    }

    // ---- with the keyboard ----

    /// What has it, but for which one it is of those with the same name.
    pub(super) fn focused(&self) -> Noticed {
        let since = Instant::now();
        let nobodys = Noticed { since, ..Noticed::only((0, 0), nameless(false)) };
        let Ok(element) = self.automation.get_focused_element() else { return nobodys };
        let Some(kind) = kind_of(&element) else { return nobodys };
        if element.get_process_id().is_ok_and(|process| process == system::own_process()) {
            return nobodys;
        }
        if is_written_in(&element, &kind) {
            let thing = box_of(&element, &kind);
            let field = field_of(&element, &kind, thing.clone());
            let at = At::Thing { thing, writes: true, text: field.text.clone(), read: Instant::now(), around: false };
            return Noticed { at, element: Some(element), field: Some(field), is_placed: false, ..nobodys };
        }
        if !is_pressed(&element, &kind) {
            return nobodys;
        }
        let thing = Thing::new(&kind, &self.name_of(&element));
        let at = At::Thing { thing, writes: false, text: None, read: Instant::now(), around: false };
        Noticed { at, element: Some(element), is_placed: false, ..nobodys }
    }
}

/// Of a window where what is done is no step by itself.
pub(super) fn whose(window: HWND) -> Option<At> {
    match () {
        () if window.is_invalid() || system::is_ours(window) => Some(At::Ours),
        () if is_passed_through(window) => Some(At::Passage),
        () => None,
    }
}

/// Navi's own, the taskbar, the desktop, the Start menu: people go through them to get somewhere, and where
/// that is matters, not the way.
pub(super) fn is_passed_through(window: HWND) -> bool {
    const SHELL: &[&str] =
        &["searchhost", "startmenuexperiencehost", "shellexperiencehost", "shellhost", "searchapp", "textinputhost"];
    system::is_ours(window)
        || system::is_shell(window)
        || system::program_of(window).is_some_and(|app| SHELL.contains(&app.to_lowercase().as_str()))
}

/// Something was pressed, and nobody can say what.
pub(super) fn nameless(around: bool) -> At {
    let thing = Thing { kind: "Custom".to_owned(), ..Thing::default() };
    At::Thing { thing, writes: false, text: None, read: Instant::now(), around }
}

/// And not an empty place, which may be only that the page is still coming. The box of the address needs no name.
pub(super) fn is_something(at: &At) -> bool {
    matches!(at, At::Thing { thing, .. } if !thing.name.is_empty() || thing.kind == ADDRESS)
}

pub(super) fn is_near((x, y): (i32, i32), (other_x, other_y): (i32, i32)) -> bool {
    (x - other_x).abs() <= SAME_PLACE && (y - other_y).abs() <= SAME_PLACE
}

/// A menu, a list, a question: a window of its own that belongs to another. A second window of the same program
/// does not.
fn is_opened_from(window: HWND, front: HWND) -> bool {
    // SAFETY: plain questions about windows, that answer with nothing for one that is gone.
    unsafe {
        if !IsWindowVisible(window).as_bool() || system::process_of(window) != system::process_of(front) {
            return false;
        }
        let mut owner = window;
        for _ in 0..4 {
            match GetWindow(owner, GW_OWNER) {
                Ok(next) if next == front => return true,
                Ok(next) if !next.is_invalid() => owner = next,
                _ => break,
            }
        }
    }
    // The old menus say whose they are in no other way.
    system::class_of(window) == "#32768"
}

/// The pages of the other tabs are in the window too, with things of the same name, and nobody sees them. What is
/// of the page in sight, and further down in it, was looked for before.
fn is_of_another_tab(element: &UIElement, front: isize) -> bool {
    system::has_pages(front) && element.is_offscreen().unwrap_or(true)
}

// ---- of one thing ----

pub(super) fn kind_of(element: &UIElement) -> Option<String> {
    element.get_control_type().ok().map(|kind| format!("{kind:?}"))
}

fn short(name: &str) -> String {
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.chars().count() <= LONGEST_NAME { name } else { name.chars().take(LONGEST_NAME).chain(['…']).collect() }
}

/// The box of the address has another name in each language, and is the same one.
pub(super) fn box_of(element: &UIElement, kind: &str) -> Thing {
    let is_address = element.get_classname().is_ok_and(|class| class == OMNIBOX)
        || element.get_automation_id().is_ok_and(|id| id == URLBAR);
    if is_address {
        return Thing { kind: ADDRESS.to_owned(), ..Thing::default() };
    }
    let name = short(&element.get_name().unwrap_or_default());
    let name = if name.is_empty() { short(&element.get_help_text().unwrap_or_default()) } else { name };
    Thing::new(kind, &name)
}

pub(super) fn field_of(element: &UIElement, kind: &str, thing: Thing) -> Field {
    Field {
        id: element.get_runtime_id().map(|id| format!("{id:?}")).unwrap_or_default(),
        text: text_if_told(element, &thing),
        long: kind == "Document" || has_lines(element),
        thing,
    }
}

fn is_pressed(element: &UIElement, kind: &str) -> bool {
    const KINDS: &[&str] = &[
        "Button",
        "SplitButton",
        "Hyperlink",
        "MenuItem",
        "TabItem",
        "ListItem",
        "TreeItem",
        "DataItem",
        "CheckBox",
        "RadioButton",
        "ComboBox",
        "HeaderItem",
    ];
    KINDS.contains(&kind)
        || element.get_pattern::<UIInvokePattern>().is_ok()
        || element.get_pattern::<UITogglePattern>().is_ok()
        || element.get_pattern::<UISelectionItemPattern>().is_ok()
        || (kind != "Document" && element.get_pattern::<UIExpandCollapsePattern>().is_ok())
}

/// A page is a document too, and nobody writes in it.
pub(super) fn is_written_in(element: &UIElement, kind: &str) -> bool {
    let is_open = || {
        element.get_pattern::<UIValuePattern>().and_then(|pattern| pattern.is_readonly()).is_ok_and(|closed| !closed)
    };
    match kind {
        "Edit" => {
            element.is_password().unwrap_or(false) || element.get_pattern::<UIValuePattern>().is_err() || is_open()
        }
        // The box where one looks for things in a site is a list that opens as one writes. A list that only opens
        // has no text to write in.
        "ComboBox" | "Spinner" => is_open() && element.get_pattern::<UITextPattern>().is_ok(),
        "Document" => match element.get_pattern::<UIValuePattern>() {
            Ok(pattern) => pattern.is_readonly().is_ok_and(|closed| !closed),
            // Notepad and Word: a paper, with no value of its own.
            Err(_) => element.get_pattern::<UITextPattern>().is_ok(),
        },
        _ => false,
    }
}

/// What is written in a box. Nothing for a password, a card, a code: what is in it is never asked. One that does
/// not say whether it is one, is one.
pub(super) fn text_if_told(element: &UIElement, thing: &Thing) -> Option<String> {
    let is_only_theirs = element.is_password().unwrap_or(true) || guides::is_secret(&thing.name);
    (!is_only_theirs).then(|| text_of(element).unwrap_or_default())
}

fn text_of(element: &UIElement) -> Option<String> {
    if let Ok(value) = element.get_pattern::<UIValuePattern>().and_then(|pattern| pattern.get_value()) {
        return Some(value);
    }
    let pattern = element.get_pattern::<UITextPattern>().ok()?;
    pattern.get_document_range().ok()?.get_text(LONGEST_TEXT).ok()
}

/// Does Enter make another line in it?
fn has_lines(element: &UIElement) -> bool {
    const ES_MULTILINE: isize = 0x0004;
    let says = |property| {
        element.get_property_value(property).ok().and_then(|value| value.get_string().ok()).unwrap_or_default()
    };
    if says(UIProperty::AriaProperties).contains("multiline=true") {
        return true;
    }
    let Ok(window) = element.get_native_window_handle() else { return false };
    let window: HWND = window.into();
    // SAFETY: a plain question about a window; the bit means this only for the old text boxes.
    !window.is_invalid()
        && system::class_of(window).to_lowercase().contains("edit")
        && unsafe { GetWindowLongPtrW(window, GWL_STYLE) } & ES_MULTILINE != 0
}

pub(super) fn area_of(element: &UIElement) -> Option<Area> {
    let place = element.get_bounding_rectangle().ok()?;
    Some(Area { left: place.get_left(), top: place.get_top(), right: place.get_right(), bottom: place.get_bottom() })
}
