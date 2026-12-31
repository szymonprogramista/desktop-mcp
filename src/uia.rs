//! Windows and controls through UI Automation. Properties of the whole tree arrive in one request (CacheRequest)
//! instead of one COM call per property.
use std::{fmt, thread::sleep, time::Duration};

use windows::{
    Win32::{
        Foundation::{E_FAIL, HWND, POINT, RECT},
        System::{
            Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
            Variant::VARIANT,
        },
        UI::{Accessibility::*, WindowsAndMessaging::*},
    },
    core::BSTR,
};

use crate::view::{self, is_empty, middle};

/// A larger screenshot may be scaled down on the model's side, and the coordinates would no longer match.
pub const MAX_W: f64 = 1280.0;

/// Control type names in the order of UIA identifiers, starting at 50000.
const TYPES: [&str; 41] = [
    "Button",
    "Calendar",
    "CheckBox",
    "ComboBox",
    "Edit",
    "Hyperlink",
    "Image",
    "ListItem",
    "List",
    "Menu",
    "MenuBar",
    "MenuItem",
    "ProgressBar",
    "RadioButton",
    "ScrollBar",
    "Slider",
    "Spinner",
    "StatusBar",
    "Tab",
    "TabItem",
    "Text",
    "ToolBar",
    "ToolTip",
    "Tree",
    "TreeItem",
    "Custom",
    "Group",
    "Thumb",
    "DataGrid",
    "DataItem",
    "Document",
    "SplitButton",
    "Window",
    "Pane",
    "Header",
    "HeaderItem",
    "Table",
    "TitleBar",
    "Separator",
    "SemanticZoom",
    "AppBar",
];

#[derive(Debug)]
pub enum Fail {
    /// The window or control is not there (yet); wait_for_element keeps trying.
    Missing(String),
    Timeout(String),
    Other(String),
}

pub type Res<T> = Result<T, Fail>;

impl fmt::Display for Fail {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let (Fail::Missing(s) | Fail::Timeout(s) | Fail::Other(s)) = self;
        f.write_str(s)
    }
}

impl From<windows::core::Error> for Fail {
    fn from(e: windows::core::Error) -> Self {
        // the control vanished or the app is briefly not responding; other errors must not be swallowed silently
        match e.code().0 as u32 {
            UIA_E_ELEMENTNOTAVAILABLE | UIA_E_TIMEOUT => Fail::Missing(e.to_string()),
            _ => Fail::Other(e.to_string()),
        }
    }
}

pub fn fail<T>(msg: impl Into<String>) -> Res<T> {
    Err(Fail::Other(msg.into()))
}

pub struct Win {
    el: IUIAutomationElement,
    pub hwnd: HWND,
    pub title: String,
}

/// Control state at the time the tree was read.
#[derive(Clone, Default)]
pub struct Control {
    el: Option<IUIAutomationElement>, // None only in tests
    pub kind: String,
    pub name: String,
    pub id: String,
    pub value: String,
    pub rect: RECT,
    pub visible: bool,
    pub enabled: bool,
    pub toggle: Option<i32>,
    pub selected: Option<bool>,
    depth: usize,
    lies_offscreen: bool,
}

/// Screenshot coordinate frame: the rectangle on screen and the scale.
#[derive(Clone, Copy)]
pub struct Frame {
    pub rect: RECT,
    pub scale: f64,
}

impl Frame {
    pub fn new(rect: RECT) -> Self {
        Frame { rect, scale: (f64::from(rect.right - rect.left) / MAX_W).max(1.0) }
    }

    pub fn screen() -> Self {
        // computed each time, the resolution may change
        // known limit: without `window` only the main monitor; more monitors need an offset and monitor selection
        let (right, bottom) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
        Frame::new(RECT { left: 0, top: 0, right, bottom })
    }

    pub fn of(w: &Win) -> Res<Self> {
        let mut r = RECT::default();
        unsafe { GetWindowRect(w.hwnd, &mut r)? }; // in Qt, UIA gives the rectangle without the title bar
        Ok(Frame::new(r))
    }

    /// Screenshot point to screen pixels; outside the window/screen it is an error, so we never click another window.
    pub fn px(&self, x: i32, y: i32) -> Res<(i32, i32)> {
        let RECT { left, top, right, bottom } = self.rect;
        let at = |start: i32, v: i32| (f64::from(start) + f64::from(v) * self.scale).round_ties_even() as i32;
        let (px, py) = (at(left, x), at(top, y));
        if (left..right).contains(&px) && (top..bottom).contains(&py) {
            return Ok((px, py));
        }
        let max = |size: i32| (f64::from(size) / self.scale) as i32 - 1;
        fail(format!(
            "Point ({x}, {y}) is outside the screenshot, range x 0..{}, y 0..{}",
            max(right - left),
            max(bottom - top)
        ))
    }
}

pub fn automation() -> Res<IUIAutomation> {
    thread_local!(static UIA: std::cell::OnceCell<IUIAutomation> = const { std::cell::OnceCell::new() });
    UIA.with(|cell| {
        if cell.get().is_none() {
            // version 8 also gives ids of title bar buttons and desktop icons, which the old CUIAutomation does not
            let uia = unsafe { CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)? };
            let _ = cell.set(uia);
        }
        Ok(cell.get().expect("set above").clone())
    })
}

pub fn windows() -> Res<Vec<Win>> {
    let uia = automation()?;
    unsafe {
        let cache = uia.CreateCacheRequest()?;
        cache.AddProperty(UIA_NamePropertyId)?;
        cache.AddProperty(UIA_NativeWindowHandlePropertyId)?;
        let found = uia.GetRootElement()?.FindAllBuildCache(TreeScope_Children, &uia.CreateTrueCondition()?, &cache)?;
        (0..found.Length()?)
            .map(|i| {
                let el = found.GetElement(i)?;
                let hwnd = el.CachedNativeWindowHandle()?;
                // a minimized Qt window reports the program name in UIA instead of its title
                let title = if IsIconic(hwnd).as_bool() {
                    win32_title(hwnd)
                } else {
                    el.CachedName().map(|s| s.display().to_string()).unwrap_or_default()
                };
                Ok(Win { hwnd, title, el })
            })
            .collect()
    }
}

fn list<'a>(wins: impl IntoIterator<Item = &'a Win>) -> String {
    let lines: Vec<_> = wins.into_iter().map(|w| format!("{}  (hwnd:{})", w.title, w.hwnd.0 as usize)).collect();
    lines.join("\n")
}

pub fn list_windows() -> Res<String> {
    Ok(list(windows()?.iter().filter(|w| !w.title.is_empty())))
}

/// Window by part of its title or 'hwnd:123' from list_windows. Several matches are an error unless one has
/// exactly this title.
pub fn window(query: &str) -> Res<Win> {
    let (mut found, rest): (Vec<_>, Vec<_>) = windows()?.into_iter().partition(|w| match query.strip_prefix("hwnd:") {
        Some(hwnd) => (w.hwnd.0 as usize).to_string() == hwnd,
        None => w.title.contains(query),
    });
    if found.iter().any(|w| w.title == query) {
        found.retain(|w| w.title == query);
    }
    match found.len() {
        0 => Err(Fail::Missing(format!(
            "No window '{query}'. Open windows:\n{}",
            list(rest.iter().filter(|w| !w.title.is_empty()))
        ))),
        1 => Ok(found.remove(0)),
        _ => fail(format!("Several windows match '{query}', use hwnd:\n{}", list(&found))),
    }
}

fn win32_title(hwnd: HWND) -> String {
    let mut buf = [0u16; 512];
    let len = unsafe { GetWindowTextW(hwnd, &mut buf) };
    String::from_utf16_lossy(&buf[..len as usize])
}

pub fn foreground_title() -> String {
    win32_title(unsafe { GetForegroundWindow() })
}

impl Win {
    /// Brings the window to the front; SetFocus can fail silently, so we check that the window is really active.
    pub fn activate(&self) -> Res<()> {
        unsafe {
            if IsIconic(self.hwnd).as_bool() {
                let _ = ShowWindow(self.hwnd, SW_RESTORE);
            }
            let _ = self.el.SetFocus();
            for _ in 0..10 {
                if GetForegroundWindow() == self.hwnd {
                    return Ok(());
                }
                sleep(Duration::from_millis(50));
            }
        }
        fail(format!("Could not activate window '{}' (active: '{}'), nothing was sent", self.title, foreground_title()))
    }

    pub fn controls(&self, kind: Option<&str>) -> Res<Vec<Control>> {
        if let Some(kind) = kind.filter(|k| !TYPES.contains(k)) {
            return fail(format!("Unknown control_type '{kind}', allowed: {}", TYPES.join(", ")));
        }
        let all = read(&self.el)?;
        Ok(all.into_iter().filter(|c| c.depth > 0 && kind.is_none_or(|k| c.kind == k)).collect())
    }

    /// Controls of the window's visible documents (pages).
    pub fn page(&self) -> Res<Vec<Control>> {
        let found = documents(self.controls(None)?);
        if found.is_empty() {
            return Err(Fail::Missing(
                "No visible Document control in the window, use ui_tree without document".into(),
            ));
        }
        Ok(found)
    }
}

fn inside(o: &RECT, r: &RECT) -> bool {
    o.left <= r.left && o.top <= r.top && r.right <= o.right && r.bottom <= o.bottom
}

fn cache(uia: &IUIAutomation) -> windows::core::Result<IUIAutomationCacheRequest> {
    unsafe {
        let cache = uia.CreateCacheRequest()?;
        for property in [
            UIA_NamePropertyId,
            UIA_ControlTypePropertyId,
            UIA_AutomationIdPropertyId,
            UIA_BoundingRectanglePropertyId,
            UIA_IsOffscreenPropertyId,
            UIA_IsEnabledPropertyId,
            UIA_ValueValuePropertyId,
            UIA_LegacyIAccessibleValuePropertyId,
            UIA_ToggleToggleStatePropertyId,
            UIA_SelectionItemIsSelectedPropertyId,
            UIA_FrameworkIdPropertyId,
        ] {
            cache.AddProperty(property)?;
        }
        Ok(cache)
    }
}

/// Controls of a subtree including the root, parents before children. The whole tree arrives in one request.
fn read(root: &IUIAutomationElement) -> Res<Vec<Control>> {
    fn walk(el: IUIAutomationElement, depth: usize, view: Option<RECT>, out: &mut Vec<Control>) {
        let children = unsafe { el.GetCachedChildren() };
        let mut c = Control::cached(el);
        c.depth = depth;
        let parent = out[..].iter().rev().find(|p| p.depth < depth).map_or("", |p| &p.kind);
        let inner = view::clip(view, parent, &c.kind, &c.rect);
        c.visible &= !c.lies_offscreen || inner.is_none_or(|v| view::contains(&v, &c.rect));
        out.push(c);
        let Ok(children) = children else { return }; // having no children is also an error
        for i in 0..unsafe { children.Length() }.unwrap_or(0) {
            if let Ok(child) = unsafe { children.GetElement(i) } {
                walk(child, depth + 1, inner, out);
            }
        }
    }
    let mut out = Vec::new();
    unsafe {
        let uia = automation()?;
        let whole = cache(&uia)?;
        whole.SetTreeScope(TreeScope_Subtree)?;
        match root.BuildUpdatedCache(&whole) {
            Ok(el) => walk(el, 0, None, &mut out),
            // an open WinForms dropdown reports a cyclic tree; a flat list works, but without knowing the ancestors
            Err(e) if e.code() == E_FAIL => {
                let found =
                    root.FindAllBuildCache(TreeScope_Descendants, &uia.CreateTrueCondition()?, &cache(&uia)?)?;
                for i in 0..found.Length()? {
                    out.push(Control { depth: 1, ..Control::cached(found.GetElement(i)?) });
                }
            }
            Err(e) => return Err(e.into()),
        }
    }
    Ok(out)
}

/// Visible documents with their content; a document inside another one (iframe) is already part of it.
fn documents(controls: Vec<Control>) -> Vec<Control> {
    let mut inside = None;
    let keep = |c: &Control| {
        if inside.is_some_and(|depth| c.depth <= depth) {
            inside = None;
        }
        if inside.is_none() && c.kind == "Document" && c.shown() {
            inside = Some(c.depth);
        }
        inside.is_some()
    };
    controls.into_iter().filter(keep).collect()
}

fn text(v: windows::core::Result<VARIANT>) -> String {
    v.and_then(|v| BSTR::try_from(&v)).map(|s| s.display().to_string()).unwrap_or_default()
}

impl Control {
    fn cached(el: IUIAutomationElement) -> Self {
        unsafe {
            // ignoreDefault: without the pattern UIA returns a default, and a guess means false test results
            let state = |id| el.GetCachedPropertyValueEx(id, true);
            let mut value = text(el.GetCachedPropertyValue(UIA_ValueValuePropertyId));
            if value.is_empty() {
                value = text(el.GetCachedPropertyValue(UIA_LegacyIAccessibleValuePropertyId));
            }
            let kind = el.CachedControlType().map_or(-1, |t| t.0 - 50000);
            Control {
                kind: TYPES.get(kind as usize).unwrap_or(&"Unknown").to_string(),
                name: el.CachedName().map(|s| s.display().to_string()).unwrap_or_default(),
                id: el.CachedAutomationId().map(|s| s.display().to_string()).unwrap_or_default(),
                value,
                rect: el.CachedBoundingRectangle().unwrap_or_default(),
                visible: el.CachedIsOffscreen().is_ok_and(|off| !off.as_bool()),
                enabled: el.CachedIsEnabled().is_ok_and(|on| on.as_bool()),
                toggle: state(UIA_ToggleToggleStatePropertyId).and_then(|v| i32::try_from(&v)).ok(),
                selected: state(UIA_SelectionItemIsSelectedPropertyId).and_then(|v| bool::try_from(&v)).ok(),
                depth: 0,
                lies_offscreen: el.CachedFrameworkId().is_ok_and(|f| view::lies_offscreen(&f.display().to_string())),
                el: Some(el),
            }
        }
    }

    fn shown(&self) -> bool {
        self.visible && !is_empty(&self.rect)
    }

    /// Qt puts the whole object path in the id, the last part is enough.
    fn short_id(&self) -> &str {
        self.id.rsplit('.').next().unwrap_or_default()
    }

    /// The ui_tree line, or None for controls that are not visible and empty containers.
    pub fn describe(&self, frame: &Frame) -> Option<String> {
        let empty_box = self.name.is_empty()
            && self.value.is_empty()
            && ["Group", "Custom", "Pane", "TitleBar"].contains(&self.kind.as_str());
        if !self.shown() || empty_box {
            return None; // empty containers only waste the agent's context
        }
        let mid = |a: i32, b: i32, start: i32| {
            ((f64::from(a + b) / 2.0 - f64::from(start)) / frame.scale).round_ties_even() as i32
        };
        let (r, f) = (&self.rect, &frame.rect);
        Some(format!("{} @ ({}, {})", self.label(), mid(r.left, r.right, f.left), mid(r.top, r.bottom, f.top)))
    }

    /// Type, name, value and state without coordinates; also works for controls out of view.
    fn label(&self) -> String {
        let mut line = format!("{} '{}'", self.kind, self.name);
        if !self.value.is_empty() {
            line += &format!(" ='{}'", self.value);
        }
        let state = if self.kind == "RadioButton" { self.selected.map(i32::from) } else { self.toggle };
        if self.kind == "CheckBox" || self.kind == "RadioButton" {
            line += match state {
                Some(0) => " [ ]",
                Some(1) => " [x]",
                Some(2) => " [-]",
                _ => " [?]",
            };
        }
        if !self.enabled {
            line += " (disabled)";
        }
        if !self.id.is_empty() {
            line += &format!(" id={}", self.short_id());
        }
        line
    }

    /// Current center of the control: activation may have moved or restored the window. Qt and WinForms report
    /// scrolled-out controls as visible, so without this check the click would hit something else.
    pub fn center(&self) -> Res<(i32, i32)> {
        let Some(el) = &self.el else { return Ok(middle(&self.rect)) };
        let r = unsafe { el.CurrentBoundingRectangle()? };
        if is_empty(&r) || !view::reachable(el, &r)? {
            return fail(format!("{} is out of view, nothing was clicked. Use scroll_to_element.", self.label()));
        }
        Ok(middle(&r))
    }

    pub fn into_field(self) -> Option<Field> {
        self.el.map(Field)
    }
}

/// A field whose value is read live.
pub struct Field(IUIAutomationElement);

impl Field {
    pub fn at(x: i32, y: i32) -> Res<Option<Self>> {
        match unsafe { automation()?.ElementFromPoint(POINT { x, y }) } {
            Ok(el) => Ok(Some(Field(el))),
            Err(e) if e.code().0 as u32 == UIA_E_ELEMENTNOTAVAILABLE => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    pub fn value(&self) -> String {
        let get = |id| text(unsafe { self.0.GetCurrentPropertyValue(id) });
        let value = get(UIA_ValueValuePropertyId);
        if value.is_empty() { get(UIA_LegacyIAccessibleValuePropertyId) } else { value }
    }
}

/// Control search criteria.
#[derive(Clone, Copy, Default)]
pub struct Query<'a> {
    pub name: Option<&'a str>,
    pub kind: Option<&'a str>,
    pub id: Option<&'a str>,
}

impl Query<'_> {
    pub fn find(&self, w: &Win) -> Res<Vec<Control>> {
        Ok(self.split(w.controls(self.kind)?).0)
    }

    /// Matching controls: the visible ones and, separately, those out of view or hidden.
    fn split(&self, controls: Vec<Control>) -> (Vec<Control>, Vec<Control>) {
        let (shown, hidden) = controls.into_iter().partition(Control::shown);
        (self.pick(shown), self.pick(hidden))
    }

    /// Visible controls or, if there are none, an error that says whether the control is out of view.
    pub fn visible(&self, w: &Win) -> Res<Vec<Control>> {
        let (shown, hidden) = self.split(w.controls(self.kind)?);
        if !shown.is_empty() {
            return Ok(shown);
        }
        Err(Fail::Missing(if hidden.is_empty() {
            format!("No control {self} in window '{}'. Check ui_tree.", w.title)
        } else {
            format!(
                "Control {self} is in window '{}', but out of view or hidden. Use scroll_to_element:\n{}",
                w.title,
                labels(&hidden)
            )
        }))
    }

    /// Controls that match all criteria; name is a case-insensitive part of the name, but a better match wins;
    /// id is the full one or the short one from ui_tree.
    fn pick(&self, controls: Vec<Control>) -> Vec<Control> {
        let id = self.id.unwrap_or_default();
        let lower = self.name.unwrap_or_default().to_lowercase();
        let mut found: Vec<_> = controls
            .into_iter()
            .filter(|c| c.name.to_lowercase().contains(&lower))
            .filter(|c| id.is_empty() || id == c.id || id == c.short_id())
            .collect();
        if let Some(name) = self.name {
            let better: [&dyn Fn(&Control) -> bool; 3] =
                [&|c| c.name == name, &|c| c.name.to_lowercase() == lower, &|c| c.name.contains(name)];
            if let Some(best) = better.iter().find(|test| found.iter().any(test)) {
                found.retain(best);
            }
        }
        found
    }

    fn check(&self) -> Res<()> {
        if self.name.is_none() && self.id.unwrap_or_default().is_empty() {
            return fail("Provide name or automation_id");
        }
        Ok(())
    }

    /// Exactly one visible control; none or several matches are an error instead of a guess.
    pub fn one(&self, w: &Win) -> Res<Control> {
        self.check()?;
        let mut found = self.visible(w)?;
        if found.len() > 1 {
            let frame = Frame::of(w)?;
            let lines: Vec<_> = found.iter().filter_map(|c| c.describe(&frame)).collect();
            return fail(format!(
                "Several controls match, narrow it down with control_type/automation_id or use x, y:\n{}",
                lines.join("\n")
            ));
        }
        Ok(found.remove(0))
    }

    /// Scrolls to the control and returns its ui_tree line with new coordinates.
    pub fn scroll_to(&self, w: &Win) -> Res<String> {
        self.check()?;
        let found = innermost(self.pick(w.controls(self.kind)?));
        let el = match found.as_slice() {
            [] => {
                return Err(Fail::Missing(format!(
                    "No control {self} in window '{}'. Long lists create rows only after scrolling: \
                     use scroll and check ui_tree.",
                    w.title
                )));
            }
            [Control { el: Some(el), .. }] => el,
            _ => {
                return fail(format!(
                    "Several controls match, narrow it down with name/control_type/automation_id:\n{}",
                    labels(&found)
                ));
            }
        };
        view::scroll_to(el)?;
        let now = unsafe { Control::cached(el.BuildUpdatedCache(&cache(&automation()?)?)?) };
        if !now.shown() {
            return fail(format!(
                "Could not scroll to: {}. It may be in a collapsed section or an inactive tab.",
                now.label()
            ));
        }
        Ok(now.describe(&Frame::of(w)?).unwrap_or_else(|| now.label()))
    }
}

fn labels(controls: &[Control]) -> String {
    let mut lines: Vec<_> = controls.iter().take(10).map(Control::label).collect();
    if controls.len() > 10 {
        lines.push(format!("... and {} more", controls.len() - 10));
    }
    lines.join("\n")
}

/// Drops containers that hold another matching control: a link and its text usually have the same name.
fn innermost(found: Vec<Control>) -> Vec<Control> {
    // the tree lists parents before children, so the content always comes later
    let has_inner = |i: usize| found[i + 1..].iter().any(|o| !is_empty(&o.rect) && inside(&found[i].rect, &o.rect));
    let keep: Vec<_> = (0..found.len()).map(|i| !has_inner(i)).collect();
    found.into_iter().zip(keep).filter_map(|(c, keep)| keep.then_some(c)).collect()
}

impl fmt::Display for Query<'_> {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let show = |v: Option<&str>| v.map_or("none".into(), |v| format!("'{v}'"));
        write!(f, "name={} id={} control_type={}", show(self.name), show(self.id), show(self.kind))
    }
}

/// Filtered ui_tree lines; name looks only at the name, contains at the whole line.
pub fn tree(controls: &[Control], frame: &Frame, max: usize, contains: &str, name: &str) -> String {
    let (contains, name) = (contains.to_lowercase(), name.to_lowercase());
    let mut lines: Vec<_> = controls
        .iter()
        .filter(|c| c.name.to_lowercase().contains(&name))
        .filter_map(|c| c.describe(frame))
        .filter(|line| line.to_lowercase().contains(&contains))
        .take(max)
        .collect();
    if lines.is_empty() {
        return "no controls".into();
    }
    if lines.len() == max {
        lines.push(format!("... cut off after {max}"));
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    const RECT_100: RECT = RECT { left: 0, top: 0, right: 100, bottom: 100 };

    fn control(kind: &str, name: &str) -> Control {
        Control {
            kind: kind.into(),
            name: name.into(),
            rect: RECT { left: 0, top: 0, right: 10, bottom: 10 },
            visible: true,
            enabled: true,
            ..Default::default()
        }
    }

    fn pick(names: &[&str], name: &str) -> Vec<String> {
        let controls = names.iter().map(|n| control("Button", n)).collect();
        Query { name: Some(name), ..Default::default() }.pick(controls).into_iter().map(|c| c.name).collect()
    }

    #[test]
    fn name_prefers_better_match() {
        assert_eq!(pick(&["Server Status", "Other"], "Server"), ["Server Status"]);
        assert_eq!(pick(&["OK", "OK and close"], "OK"), ["OK"]);
        assert_eq!(pick(&["Save", "Save as"], "Sav"), ["Save", "Save as"]);
        assert_eq!(pick(&["włącz ten interfejs API"], "Włącz"), ["włącz ten interfejs API"]);
        assert_eq!(pick(&["SAVE", "Save as"], "save"), ["SAVE"]);
        assert_eq!(pick(&["Save as", "Do not save"], "Save"), ["Save as"]);
    }

    #[test]
    fn pick_skips_hidden_and_accepts_short_id() {
        let mut hidden = control("Edit", "a");
        hidden.visible = false;
        let mut qt = control("Edit", "b");
        qt.id = "Main.panel.field".into();
        let found = |id| Query { id: Some(id), ..Default::default() }.split(vec![hidden.clone(), qt.clone()]).0.len();
        assert_eq!((found("field"), found("Main.panel.field"), found("panel"), found("")), (1, 1, 0, 1));
    }

    #[test]
    fn point_must_be_inside_frame() {
        let frame = Frame::new(RECT { left: 100, top: 50, right: 100 + 2560, bottom: 50 + 1000 });
        assert_eq!(frame.px(10, 10).unwrap(), (120, 70));
        assert!(
            frame.px(1280, 5).unwrap_err().to_string().contains("outside the screenshot, range x 0..1279, y 0..499")
        );
        assert!(frame.px(-1, 5).is_err());
    }

    #[test]
    fn describe_shows_state() {
        let frame = Frame::new(RECT_100);
        let mut c = control("CheckBox", "Agree");
        assert_eq!(c.describe(&frame).unwrap(), "CheckBox 'Agree' [?] @ (5, 5)");
        (c.toggle, c.enabled, c.id, c.value) = (Some(2), false, "a.b".into(), "v".into());
        assert_eq!(c.describe(&frame).unwrap(), "CheckBox 'Agree' ='v' [-] (disabled) id=b @ (5, 5)");
        let mut radio = control("RadioButton", "R");
        radio.selected = Some(true);
        assert_eq!(radio.describe(&frame).unwrap(), "RadioButton 'R' [x] @ (5, 5)");
        assert!(control("Pane", "").describe(&frame).is_none());
    }

    #[test]
    fn tree_filters_and_truncates() {
        let mut menu = control("Button", "Menu");
        menu.id = "cfctest-menu".into();
        let all = [control("Text", "Użytkownicy TESTOWI"), menu, control("Text", "Other")];
        let tree = |max, contains, name| tree(&all, &Frame::new(RECT_100), max, contains, name);
        assert_eq!(tree(9, "test", "").lines().count(), 2);
        assert_eq!(tree(9, "", "test"), "Text 'Użytkownicy TESTOWI' @ (5, 5)");
        assert_eq!(tree(9, "missing", ""), "no controls");
        assert!(tree(2, "", "").ends_with("... cut off after 2"));
    }

    #[test]
    fn page_keeps_only_visible_documents() {
        let at = |kind, name, depth| Control { depth, ..control(kind, name) };
        let mut background = at("Document", "background tab", 1);
        background.visible = false;
        let all = vec![
            at("Button", "Bookmark", 1),
            background,
            at("Text", "background", 2),
            at("Document", "Page", 1),
            at("Document", "iframe", 2),
            at("Text", "in iframe", 3),
            at("Text", "after iframe", 2),
            at("Button", "Toolbar", 1),
        ];
        let names: Vec<_> = documents(all).into_iter().map(|c| c.name).collect();
        assert_eq!(names, ["Page", "iframe", "in iframe", "after iframe"]);
    }

    #[test]
    fn innermost_skips_containers() {
        let mut page = control("Document", "Contact - company");
        page.rect = RECT_100;
        let mut far = control("Text", "Contact 2");
        far.rect = RECT { left: 0, top: 500, right: 10, bottom: 510 };
        let kinds = |c| innermost(c).into_iter().map(|c: Control| c.kind).collect::<Vec<_>>();
        let (link, text) = (control("Hyperlink", "Contact"), control("Text", "Contact"));
        assert_eq!(kinds(vec![page.clone(), link, text.clone()]), ["Text"]);
        assert_eq!(kinds(vec![page, text, far]), ["Text", "Text"]);
    }

    #[test]
    fn only_vanished_or_busy_is_retried() {
        let fail = |code: u32| Fail::from(windows::core::Error::from(windows::core::HRESULT(code as i32)));
        assert!(matches!(fail(UIA_E_ELEMENTNOTAVAILABLE), Fail::Missing(_)));
        assert!(matches!(fail(0x8000_4005), Fail::Other(_)));
    }
}
