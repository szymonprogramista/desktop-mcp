//! Mouse and keyboard through SendInput.
use std::{
    sync::Mutex,
    thread::sleep,
    time::{Duration, Instant},
};

use windows::Win32::{
    Foundation::POINT,
    UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

use crate::uia::{Res, fail};

/// Pause after every action so the app can keep up.
const PAUSE: Duration = Duration::from_millis(100);

#[derive(Clone, Copy, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Button {
    Left,
    Right,
    Middle,
}

fn send(inputs: &[INPUT]) -> Res<()> {
    let sent = unsafe { SendInput(inputs, size_of::<INPUT>() as i32) };
    if sent as usize != inputs.len() {
        return fail(format!("Windows accepted {sent} of {} input events (locked desktop?)", inputs.len()));
    }
    Ok(())
}

fn mouse(flags: MOUSE_EVENT_FLAGS, data: i32) -> INPUT {
    let mi = MOUSEINPUT { dwFlags: flags, mouseData: data as _, ..Default::default() };
    INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi } }
}

fn key(vk: u16, scan: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    let ki = KEYBDINPUT { wVk: VIRTUAL_KEY(vk), wScan: scan, dwFlags: flags, ..Default::default() };
    INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki } }
}

/// The mouse in a corner of the main screen is the user's emergency stop.
fn failsafe() -> Res<()> {
    let mut p = POINT::default();
    let (w, h) = unsafe {
        GetCursorPos(&mut p)?;
        (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN))
    };
    if (p.x == 0 || p.x == w - 1) && (p.y == 0 || p.y == h - 1) {
        return fail("Aborted: the mouse is in a screen corner (emergency stop). Move it away to continue.");
    }
    Ok(())
}

fn move_to((x, y): (i32, i32)) -> Res<()> {
    unsafe { SetCursorPos(x, y)? };
    Ok(())
}

pub fn click(at: (i32, i32), button: Button, clicks: u32) -> Res<()> {
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    failsafe()?;
    // Windows would take two separate clicks in quick succession for a double click
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(t) = *last {
        let double = Duration::from_millis(unsafe { GetDoubleClickTime() }.into());
        sleep(double.saturating_sub(t.elapsed()));
    }
    let swapped = unsafe { GetSystemMetrics(SM_SWAPBUTTON) } != 0;
    let (down, up) = match (button, swapped) {
        (Button::Left, false) | (Button::Right, true) => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
        (Button::Right, false) | (Button::Left, true) => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
        (Button::Middle, _) => (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP),
    };
    move_to(at)?;
    sleep(Duration::from_millis(10));
    for _ in 0..clicks {
        send(&[mouse(down, 0), mouse(up, 0)])?;
        sleep(Duration::from_millis(50));
    }
    *last = Some(Instant::now());
    sleep(PAUSE);
    Ok(())
}

pub fn drag(from: (i32, i32), to: (i32, i32)) -> Res<()> {
    const STEPS: i32 = 15;
    let swapped = unsafe { GetSystemMetrics(SM_SWAPBUTTON) } != 0;
    let (down, up) =
        if swapped { (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP) } else { (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP) };
    failsafe()?;
    move_to(from)?;
    sleep(PAUSE);
    send(&[mouse(down, 0)])?;
    let moved = (1..=STEPS).try_for_each(|i| {
        sleep(Duration::from_millis(20));
        if i > 1 {
            failsafe()?; // before the first step the cursor is at the start point, which may be a corner
        }
        move_to((from.0 + (to.0 - from.0) * i / STEPS, from.1 + (to.1 - from.1) * i / STEPS))
    });
    let released = send(&[mouse(up, 0)]); // release the button even after an abort
    sleep(PAUSE);
    moved.and(released)
}

/// amount in wheel notches, positive is up.
pub fn scroll(at: (i32, i32), amount: i32) -> Res<()> {
    failsafe()?;
    move_to(at)?;
    sleep(PAUSE);
    send(&[mouse(MOUSEEVENTF_WHEEL, amount.saturating_mul(120))])?;
    sleep(PAUSE);
    Ok(())
}

/// Key code and modifiers (VkKeyScan bits: 1 shift, 2 ctrl, 4 alt), or None if Windows does not know the key.
fn parse_key(name: &str) -> Option<(u16, u8)> {
    let mut chars = name.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        let code = unsafe { VkKeyScanW(u16::try_from(u32::from(c)).ok()?) };
        return (code != -1).then_some((code as u16 & 0xFF, (code >> 8) as u8 & 7));
    }
    let number = |prefix: &str| name.strip_prefix(prefix)?.parse::<u16>().ok();
    if let Some(n @ 1..=24) = number("f") {
        return Some((111 + n, 0));
    }
    if let Some(n @ 0..=9) = number("num") {
        return Some((96 + n, 0));
    }
    let vk = match name {
        "backspace" => 8,
        "tab" => 9,
        "clear" => 12,
        "enter" | "return" => 13,
        "shift" => 16,
        "ctrl" => 17,
        "alt" => 18,
        "pause" => 19,
        "capslock" => 20,
        "hangul" | "hanguel" | "kana" => 21,
        "junja" => 23,
        "final" => 24,
        "hanja" | "kanji" => 25,
        "esc" | "escape" => 27,
        "convert" => 28,
        "nonconvert" => 29,
        "accept" => 30,
        "modechange" => 31,
        "space" => 32,
        "pageup" | "pgup" => 33,
        "pagedown" | "pgdn" => 34,
        "end" => 35,
        "home" => 36,
        "left" => 37,
        "up" => 38,
        "right" => 39,
        "down" => 40,
        "select" => 41,
        "print" => 42,
        "execute" => 43,
        "printscreen" | "prntscrn" | "prtsc" | "prtscr" => 44,
        "insert" => 45,
        "delete" | "del" => 46,
        "help" => 47,
        "win" | "winleft" | "super" => 91,
        "winright" => 92,
        "apps" => 93,
        "sleep" => 95,
        "multiply" => 106,
        "add" => 107,
        "separator" => 108,
        "subtract" => 109,
        "decimal" => 110,
        "divide" => 111,
        "numlock" => 144,
        "scrolllock" => 145,
        "shiftleft" => 160,
        "shiftright" => 161,
        "ctrlleft" => 162,
        "ctrlright" => 163,
        "altleft" => 164,
        "altright" => 165,
        "browserback" => 166,
        "browserforward" => 167,
        "browserrefresh" => 168,
        "browserstop" => 169,
        "browsersearch" => 170,
        "browserfavorites" => 171,
        "browserhome" => 172,
        "volumemute" => 173,
        "volumedown" => 174,
        "volumeup" => 175,
        "nexttrack" => 176,
        "prevtrack" => 177,
        "stop" => 178,
        "playpause" => 179,
        "launchmail" => 180,
        "launchmediaselect" => 181,
        "launchapp1" => 182,
        "launchapp2" => 183,
        _ => return None,
    };
    Some((vk, 0))
}

/// A shortcut as a list of codes in press order; an unknown key is an error before anything is sent.
pub fn parse_keys(keys: &str) -> Res<Vec<u16>> {
    let keys = keys.to_lowercase().replace(' ', "");
    let (mut codes, mut bad) = (Vec::new(), Vec::new());
    for name in keys.split('+') {
        let Some((vk, mods)) = parse_key(name) else {
            bad.push(name);
            continue;
        };
        let mods = [(1, 16), (2, 17), (4, 18)].into_iter().filter(|(bit, _)| mods & bit != 0).map(|(_, vk)| vk);
        for code in mods.chain([vk]) {
            if !codes.contains(&code) {
                codes.push(code);
            }
        }
    }
    if bad.is_empty() { Ok(codes) } else { fail(format!("Unknown keys or keys not supported on Windows: {bad:?}")) }
}

/// Presses the codes in order and releases them in reverse, in one batch, so no modifier is left pressed.
pub fn press(codes: &[u16]) -> Res<()> {
    failsafe()?;
    let event = |vk: u16, up: KEYBD_EVENT_FLAGS| {
        let scan = unsafe { MapVirtualKeyW(vk.into(), MAPVK_VK_TO_VSC) } as u16;
        // without this flag arrows etc. are taken for the numeric keypad and shift+arrow does not select
        let extended = matches!(vk, 33..=46 | 91..=93 | 111 | 163 | 165);
        key(vk, scan, if extended { up | KEYEVENTF_EXTENDEDKEY } else { up })
    };
    let down = codes.iter().map(|vk| event(*vk, KEYBD_EVENT_FLAGS(0)));
    let up = codes.iter().rev().map(|vk| event(*vk, KEYEVENTF_KEYUP));
    send(&down.chain(up).collect::<Vec<_>>())?;
    sleep(PAUSE);
    Ok(())
}

/// Character by character as Unicode, regardless of the keyboard layout; emoji go as UTF-16 surrogate pairs.
pub fn type_text(text: &str) -> Res<()> {
    for unit in text.replace("\r\n", "\n").encode_utf16() {
        let (vk, scan, flags) = if unit == 10 { (13, 28, KEYBD_EVENT_FLAGS(0)) } else { (0, unit, KEYEVENTF_UNICODE) };
        send(&[key(vk, scan, flags), key(vk, scan, flags | KEYEVENTF_KEYUP)])?;
        sleep(Duration::from_millis(10));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_keys() {
        assert_eq!(parse_keys("Ctrl + S").unwrap(), [17, 83]);
        assert_eq!(parse_keys("alt+f4").unwrap(), [18, 115]);
        assert_eq!(parse_keys("num0").unwrap(), [96]);
        assert_eq!(parse_keys("ctrl+shift+esc").unwrap(), [17, 16, 27]);
    }

    #[test]
    fn unknown_keys_are_rejected() {
        for keys in ["fn", "command", "ctrl+option", "f25", "num10", "", "ctrl+"] {
            assert!(parse_keys(keys).unwrap_err().to_string().contains("not supported"), "{keys}");
        }
    }
}
