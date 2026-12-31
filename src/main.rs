//! A small MCP server that controls the Windows desktop: desktop app testing and computer use for agents.
mod input;
mod launch;
mod screen;
mod uia;
mod view;

use std::{
    thread::sleep,
    time::{Duration, Instant},
};

use base64::{Engine, prelude::BASE64_STANDARD};
use input::Button;
use rmcp::{
    ServerHandler, ServiceExt,
    handler::server::wrapper::Parameters,
    model::{CallToolResult, ContentBlock, IntoContents},
    tool, tool_handler, tool_router,
};
use schemars::JsonSchema;
use serde::Deserialize;
use uia::{Control, Fail, Field, Frame, Query, Res, Win, fail};
use windows::Win32::{
    System::Com::{COINIT_MULTITHREADED, CoInitializeEx},
    UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext},
};

const MAX_WAIT: f64 = 300.0;

type Output = Result<CallToolResult, Fail>;

impl IntoContents for Fail {
    fn into_contents(self) -> Vec<ContentBlock> {
        vec![ContentBlock::text(self.to_string())]
    }
}

fn left() -> Button {
    Button::Left
}
fn one() -> u32 {
    1
}
fn ten() -> f64 {
    10.0
}
fn max_items() -> usize {
    300
}

#[derive(Deserialize, JsonSchema)]
struct ScreenshotArgs {
    window: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct ClickArgs {
    x: i32,
    y: i32,
    #[serde(default = "left")]
    button: Button,
    #[serde(default = "one")]
    clicks: u32,
    window: Option<String>,
    #[serde(default)]
    screenshot_after: bool,
}

#[derive(Deserialize, JsonSchema)]
struct DragArgs {
    x1: i32,
    y1: i32,
    x2: i32,
    y2: i32,
    window: Option<String>,
    #[serde(default)]
    screenshot_after: bool,
}

#[derive(Deserialize, JsonSchema)]
struct ScrollArgs {
    x: i32,
    y: i32,
    amount: i32,
    window: Option<String>,
    #[serde(default)]
    screenshot_after: bool,
}

#[derive(Deserialize, JsonSchema)]
struct TypeArgs {
    text: String,
    window: Option<String>,
    #[serde(default)]
    screenshot_after: bool,
}

#[derive(Deserialize, JsonSchema)]
struct SetValueArgs {
    window: String,
    text: String,
    name: Option<String>,
    control_type: Option<String>,
    automation_id: Option<String>,
    x: Option<i32>,
    y: Option<i32>,
    #[serde(default)]
    submit: bool,
    #[serde(default)]
    screenshot_after: bool,
}

#[derive(Deserialize, JsonSchema)]
struct PressArgs {
    keys: String,
    window: Option<String>,
    #[serde(default)]
    screenshot_after: bool,
}

#[derive(Deserialize, JsonSchema)]
struct LaunchArgs {
    command: String,
    cwd: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct FocusArgs {
    title: String,
}

#[derive(Deserialize, JsonSchema)]
struct TreeArgs {
    window: String,
    #[serde(default = "max_items")]
    max_items: usize,
    contains: Option<String>,
    name: Option<String>,
    #[serde(default)]
    document: bool,
}

#[derive(Deserialize, JsonSchema)]
struct ClickElementArgs {
    window: String,
    name: Option<String>,
    control_type: Option<String>,
    automation_id: Option<String>,
    wait_for: Option<String>,
    #[serde(default = "ten")]
    wait_timeout: f64,
    #[serde(default)]
    screenshot_after: bool,
}

#[derive(Deserialize, JsonSchema)]
struct ScrollToArgs {
    window: String,
    name: Option<String>,
    control_type: Option<String>,
    automation_id: Option<String>,
    #[serde(default)]
    screenshot_after: bool,
}

#[derive(Deserialize, JsonSchema)]
struct WaitArgs {
    window: String,
    name: Option<String>,
    control_type: Option<String>,
    automation_id: Option<String>,
    #[serde(default)]
    enabled: bool,
    #[serde(default = "ten")]
    timeout: f64,
}

/// Brings the window to the front and returns it with its coordinate frame; without `window`, the whole screen.
/// A missing window is an error before anything is clicked or typed.
fn target(window: Option<&str>) -> Res<(Option<Win>, Frame)> {
    match window.filter(|w| !w.is_empty()) {
        None => Ok((None, Frame::screen())),
        Some(query) => {
            let w = uia::window(query)?;
            w.activate()?;
            let frame = Frame::of(&w)?;
            Ok((Some(w), frame))
        }
    }
}

/// Brings the window to the front, then finds the control and returns a verified point to click. In this order,
/// because a minimized window reports its controls as not visible.
fn aim(window: &str, query: Query) -> Res<(Win, Control, (i32, i32))> {
    let w = uia::window(window)?;
    w.activate()?;
    let control = query.one(&w)?;
    let at = control.center()?;
    Ok((w, control, at))
}

fn shot(w: Option<&Win>) -> Res<Vec<ContentBlock>> {
    let frame = match w {
        None => Frame::screen(),
        Some(w) => {
            w.activate()?;
            sleep(Duration::from_millis(200)); // the window has to repaint after coming to the front
            Frame::of(w)?
        }
    };
    let (png, black) = screen::png(&frame)?;
    let mut out = vec![ContentBlock::image(BASE64_STANDARD.encode(png), "image/png")];
    if black {
        out.push(ContentBlock::text(
            "WARNING: the screenshot is black, the window may not be capturable. Use ui_tree.",
        ));
    }
    Ok(out)
}

/// Action result with the title of the active window (in a browser that is the active tab, so it shows whether the
/// action landed in the right place), optionally with a screenshot of the same window to save a separate call.
fn done(w: Option<&Win>, screenshot_after: bool, text: &str) -> Output {
    sleep(Duration::from_millis(100)); // a new tab/window updates the title with a delay
    let mut text = format!("{text}; active window: '{}'", uia::foreground_title());
    let mut images = Vec::new();
    if screenshot_after {
        sleep(Duration::from_millis(300)); // the app needs time to react to the action
        match shot(w) {
            Ok(shot) => images = shot,
            // the action was already sent (it may have closed the window); an error would make the agent repeat it
            Err(e) => text += &format!("; screenshot failed: {e}"),
        }
    }
    images.insert(0, ContentBlock::text(text));
    Ok(CallToolResult::success(images))
}

fn check_timeout(timeout: f64) -> Res<()> {
    if (0.0..=MAX_WAIT).contains(&timeout) {
        Ok(())
    } else {
        fail(format!("timeout must be a number in 0..{MAX_WAIT}"))
    }
}

/// One wait_for_element attempt: describes the window or control that was found.
fn seen(window: &str, query: Query, enabled: bool) -> Res<String> {
    let w = uia::window(window)?;
    if query.name.is_none() && query.kind.is_none() && query.id.unwrap_or_default().is_empty() {
        return Ok(w.title);
    }
    match query.visible(&w)?.iter().find(|c| !enabled || c.enabled) {
        Some(c) => Ok(c.describe(&Frame::of(&w)?).unwrap_or("ok".into())),
        None => Err(Fail::Missing("The control is visible but disabled.".into())),
    }
}

async fn wait(window: &str, query: Query<'_>, enabled: bool, timeout: f64) -> Res<String> {
    check_timeout(timeout)?;
    let end = Instant::now() + Duration::from_secs_f64(timeout);
    loop {
        match seen(window, query, enabled) {
            Err(Fail::Missing(_)) if Instant::now() <= end => {}
            Err(Fail::Missing(why)) => {
                return Err(Fail::Timeout(format!(
                    "Window/control not found after {timeout}s: window='{window}' {query} enabled={enabled}. {why}"
                )));
            }
            // ambiguity fails right away, waiting will not resolve it
            result => return result,
        }
        // known limit: the UIA check itself still blocks the server, only the pause between attempts is async
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

/// Clicks a control and returns the window's hwnd: a click often changes the title, and COM objects must not be
/// held across an await.
fn click_control(window: &str, query: Query, wait_for: Option<&str>, wait_timeout: f64) -> Res<String> {
    let (w, _, at) = aim(window, query)?;
    if let Some(name) = wait_for {
        check_timeout(wait_timeout)?;
        if !(Query { name: Some(name), ..Default::default() }).find(&w)?.is_empty() {
            return fail(format!(
                "'{name}' is already visible before the click, so it cannot confirm the effect. Not clicked."
            ));
        }
    }
    input::click(at, Button::Left, 1)?;
    Ok(format!("hwnd:{}", w.hwnd.0 as usize))
}

struct Desktop;

#[tool_router]
impl Desktop {
    /// Screenshot of the whole screen or of one window (window: part of its title), which is sharper, smaller and free
    /// of other windows.
    /// Coordinates in click/drag/scroll refer to the screenshot with the same window (without window: full screen).
    /// A black screenshot (happens with browsers) comes with a warning; read the window with ui_tree then.
    #[tool]
    async fn screenshot(&self, Parameters(a): Parameters<ScreenshotArgs>) -> Output {
        let w = a.window.as_deref().filter(|w| !w.is_empty()).map(uia::window).transpose()?;
        Ok(CallToolResult::success(shot(w.as_ref())?))
    }

    /// Clicks point (x, y) of the screenshot. button: left / right / middle, clicks=2 is a double click.
    /// If the element has a name (button, link, browser tab), use click_element: coordinates from an old screenshot
    /// stop matching when the window changes (e.g. a new tab opens).
    /// window: the window is brought to the front first and (x, y) is relative to its screenshot; if there is no such
    /// window or the point is outside it, nothing happens.
    /// screenshot_after=true appends a screenshot of the window (without window: the screen) after the action.
    #[tool]
    async fn click(&self, Parameters(a): Parameters<ClickArgs>) -> Output {
        let (w, frame) = target(a.window.as_deref())?;
        input::click(frame.px(a.x, a.y)?, a.button, a.clicks)?;
        done(w.as_ref(), a.screenshot_after, "ok")
    }

    /// Drags with the left button from (x1, y1) to (x2, y2). window: as in click.
    /// screenshot_after=true appends a screenshot of the window (without window: the screen) after the action.
    #[tool]
    async fn drag(&self, Parameters(a): Parameters<DragArgs>) -> Output {
        let (w, frame) = target(a.window.as_deref())?;
        input::drag(frame.px(a.x1, a.y1)?, frame.px(a.x2, a.y2)?)?;
        done(w.as_ref(), a.screenshot_after, "ok")
    }

    /// Mouse wheel over (x, y). amount > 0 is up, < 0 is down, in notches. window: as in click.
    /// screenshot_after=true appends a screenshot of the window (without window: the screen) after the action.
    #[tool]
    async fn scroll(&self, Parameters(a): Parameters<ScrollArgs>) -> Output {
        let (w, frame) = target(a.window.as_deref())?;
        input::scroll(frame.px(a.x, a.y)?, a.amount)?;
        done(w.as_ref(), a.screenshot_after, "ok")
    }

    /// Scrolls the window to an off-view control, matched as in click_element, and returns its ui_tree line with new
    /// coordinates. Use it when another tool reports that a control is out of view. The window is brought to the front;
    /// if the app cannot scroll by itself, the mouse wheel is used (vertical only).
    /// screenshot_after=true appends a screenshot of the window after the action.
    #[tool]
    async fn scroll_to_element(&self, Parameters(a): Parameters<ScrollToArgs>) -> Output {
        let (name, kind, id) = (a.name.as_deref(), a.control_type.as_deref(), a.automation_id.as_deref());
        let w = uia::window(&a.window)?;
        w.activate()?;
        let line = Query { name, kind, id }.scroll_to(&w)?;
        done(Some(&w), a.screenshot_after, &format!("ok, in view: {line}"))
    }

    /// Types text into the focused field. Supports any Unicode text, emoji, tabs and new lines.
    /// window: part of the title of the window to bring to the front first; if there is none, nothing is typed.
    /// screenshot_after=true appends a screenshot of the window (without window: the screen) after the action.
    #[tool]
    async fn type_text(&self, Parameters(a): Parameters<TypeArgs>) -> Output {
        let (w, _) = target(a.window.as_deref())?;
        input::type_text(&a.text)?;
        done(w.as_ref(), a.screenshot_after, "ok")
    }

    /// Sets a field the way a user would, in one call: clicks the field (name/control_type/automation_id from ui_tree
    /// as in click_element, or x, y from the window screenshot), ctrl+a, delete, types text, and Enter if submit=true.
    /// Returns the value read back from the field, so you can see at once whether the field accepted it.
    /// screenshot_after=true appends a screenshot of the window (without window: the screen) after the action.
    #[tool]
    async fn set_value(&self, Parameters(a): Parameters<SetValueArgs>) -> Output {
        let (w, at, control) = match (a.x, a.y) {
            (Some(x), Some(y)) => {
                let (w, frame) = target(Some(&a.window))?;
                (w, frame.px(x, y)?, None)
            }
            (None, None) => {
                let (name, kind, id) = (a.name.as_deref(), a.control_type.as_deref(), a.automation_id.as_deref());
                let (w, control, at) = aim(&a.window, Query { name, kind, id })?;
                (Some(w), at, Some(control))
            }
            _ => return fail("Provide both x and y"),
        };
        input::click(at, Button::Left, 1)?;
        let field = match control {
            Some(control) => control.into_field(),
            None => Field::at(at.0, at.1)?,
        };
        input::press(&input::parse_keys("ctrl+a")?)?;
        input::press(&input::parse_keys("delete")?)?;
        input::type_text(&a.text)?;
        // the app processes the key queue with a delay; without waiting we would read half of the text
        let end = Instant::now() + Duration::from_secs(2);
        while field.as_ref().is_some_and(|f| f.value() != a.text) && Instant::now() < end {
            sleep(Duration::from_millis(50));
        }
        if a.submit {
            input::press(&input::parse_keys("enter")?)?;
            sleep(Duration::from_millis(200));
        }
        let text = match field {
            Some(f) => format!("field value: '{}'", f.value()),
            None => "ok, the value cannot be read".into(),
        };
        done(w.as_ref(), a.screenshot_after, &text)
    }

    /// A key or shortcut, e.g. 'enter', 'esc', 'tab', 'ctrl+s', 'alt+f4', 'win+r'.
    /// window: part of the title of the window to bring to the front first; if there is none, nothing is pressed.
    /// screenshot_after=true appends a screenshot of the window (without window: the screen) after the action.
    #[tool]
    async fn press(&self, Parameters(a): Parameters<PressArgs>) -> Output {
        let codes = input::parse_keys(&a.keys)?;
        let (w, _) = target(a.window.as_deref())?;
        input::press(&codes)?;
        done(w.as_ref(), a.screenshot_after, "ok")
    }

    /// Starts a program without waiting, e.g. 'notepad' or '"C:\app\app.exe" --arg'. Returns the PID.
    /// The default working directory is the program's folder. The program keeps running after the server exits.
    /// Wait for its window with wait_for_element(window=...).
    #[tool]
    async fn launch(&self, Parameters(a): Parameters<LaunchArgs>) -> Res<String> {
        Ok(format!("pid {}", launch::launch(&a.command, a.cwd)?))
    }

    /// Titles of visible top-level windows with their hwnd; 'hwnd:123' can be passed as window to the other tools.
    #[tool]
    async fn list_windows(&self) -> Res<String> {
        uia::list_windows()
    }

    /// Brings to the front the window whose title contains the given text (or 'hwnd:123').
    #[tool]
    async fn focus_window(&self, Parameters(a): Parameters<FocusArgs>) -> Res<String> {
        let w = uia::window(&a.title)?;
        w.activate()?;
        Ok(w.title)
    }

    /// Visible controls of a window: type, name, =value, [x]/[ ]/[-] check state ([?] if unknown), (disabled), id
    /// and the center in this window's screenshot coordinates, for click/drag/scroll with the same window.
    /// More reliable than looking for elements in a screenshot, and lets tests check field state. Read text and numbers
    /// from here instead of from a screenshot. contains: only lines with this text (case-insensitive),
    /// including id and value, e.g. a link address. name: like contains, but looks only at the control name.
    /// document=true: only the page content in a browser, without tabs, bookmarks and toolbars.
    #[tool]
    async fn ui_tree(&self, Parameters(a): Parameters<TreeArgs>) -> Res<String> {
        let w = uia::window(&a.window)?;
        let controls = if a.document { w.page()? } else { w.controls(None)? };
        let (contains, name) = (a.contains.unwrap_or_default(), a.name.unwrap_or_default());
        Ok(uia::tree(&controls, &Frame::of(&w)?, a.max_items, &contains, &name))
    }

    /// Clicks a visible control by name (e.g. button 'OK', a browser tab), type and/or id from ui_tree.
    /// Prefer it over click: it does not depend on an old screenshot. The window is brought to the front first.
    /// name: part of the name, case-insensitive, an exact name wins. If several controls match,
    /// returns an error with a list. A bare 'ok' only means the click was sent. wait_for: part of the name of a control
    /// that should appear in this window after the click (e.g. 'Saved'); if it does not within wait_timeout s, that is an error.
    /// screenshot_after=true appends a screenshot of the window (without window: the screen) after the action.
    #[tool]
    async fn click_element(&self, Parameters(a): Parameters<ClickElementArgs>) -> Output {
        let (name, kind, id) = (a.name.as_deref(), a.control_type.as_deref(), a.automation_id.as_deref());
        let wait_for = a.wait_for.as_deref().filter(|n| !n.is_empty());
        let hwnd = click_control(&a.window, Query { name, kind, id }, wait_for, a.wait_timeout)?;
        let text = match wait_for {
            None => "ok".into(),
            Some(name) => {
                let query = Query { name: Some(name), ..Default::default() };
                match wait(&hwnd, query, false, a.wait_timeout).await {
                    Ok(seen) => format!("ok, appeared: {seen}"),
                    Err(Fail::Timeout(why)) => {
                        return Err(Fail::Timeout(format!(
                            "Clicked, but after {}s '{name}' did not appear. \
                             Check the state with ui_tree before clicking again. {why}",
                            a.wait_timeout
                        )));
                    }
                    Err(e) => return Err(e),
                }
            }
        };
        // the click may have closed the window; the screenshot then covers the whole screen
        done(uia::window(&hwnd).ok().as_ref(), a.screenshot_after, &text)
    }

    /// Waits until a window appears and, if name/automation_id/control_type is given, a visible control in it.
    /// name: part of the name as in click_element; returns the control that was found.
    /// enabled=true also waits until the control is enabled. timeout in seconds, 0..300.
    /// Useful after launch and after switching views.
    #[tool]
    async fn wait_for_element(&self, Parameters(a): Parameters<WaitArgs>) -> Res<String> {
        let (name, kind, id) = (a.name.as_deref(), a.control_type.as_deref(), a.automation_id.as_deref());
        wait(&a.window, Query { name, kind, id }, a.enabled, a.timeout).await
    }
}

#[tool_handler(name = "desktop")]
impl ServerHandler for Desktop {}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    unsafe {
        // physical pixels, otherwise clicks miss at 125%+ display scaling
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)?;
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
    }
    // single thread: COM objects, and mouse and keyboard actions stay in order
    tokio::runtime::Builder::new_current_thread().enable_time().build()?.block_on(async {
        Desktop.serve(rmcp::transport::stdio()).await?.waiting().await?;
        Ok(())
    })
}
