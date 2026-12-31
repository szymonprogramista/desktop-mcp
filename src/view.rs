//! Whether a control is in view and how to scroll to it. IsOffscreen alone is not enough.
use std::{thread::sleep, time::Duration};

use windows::Win32::{
    Foundation::{POINT, RECT},
    UI::{Accessibility::*, WindowsAndMessaging::*},
};

use crate::{
    input,
    uia::{Res, automation},
};

pub fn middle(r: &RECT) -> (i32, i32) {
    (r.left + (r.right - r.left) / 2, r.top + (r.bottom - r.top) / 2)
}

pub fn is_empty(r: &RECT) -> bool {
    r.right <= r.left || r.bottom <= r.top
}

/// Intersection; an empty ancestor rectangle carries no information, so it does not narrow the view.
fn intersect(view: &RECT, r: &RECT) -> RECT {
    if is_empty(r) {
        return *view;
    }
    RECT {
        left: view.left.max(r.left),
        top: view.top.max(r.top),
        right: view.right.min(r.right),
        bottom: view.bottom.min(r.bottom),
    }
}

pub fn contains(view: &RECT, r: &RECT) -> bool {
    let (x, y) = middle(r);
    (view.left..view.right).contains(&x) && (view.top..view.bottom).contains(&y)
}

/// These toolkits report scrolled-out controls as visible. We trust the others (browsers, WPF), because there
/// a visible control may stick out of its parent.
pub fn lies_offscreen(framework: &str) -> bool {
    ["Qt", "WinForm"].contains(&framework)
}

/// Visible area for a control's children; dropdowns and menus stick out of their parents, so they start afresh.
pub fn clip(view: Option<RECT>, parent: &str, kind: &str, rect: &RECT) -> Option<RECT> {
    let popup = ["Menu", "ToolTip", "Window"].contains(&kind) || (parent == "ComboBox" && kind != "Button");
    match view {
        Some(view) if !popup => Some(intersect(&view, rect)),
        _ => (!is_empty(rect)).then_some(*rect),
    }
}

/// The visible part of the area that holds the control: the intersection of its ancestors' rectangles.
fn viewport(el: &IUIAutomationElement) -> Res<RECT> {
    unsafe {
        let (left, top) = (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN));
        let (width, height) = (GetSystemMetrics(SM_CXVIRTUALSCREEN), GetSystemMetrics(SM_CYVIRTUALSCREEN));
        let mut view = RECT { left, top, right: left + width, bottom: top + height };
        let walker = automation()?.ControlViewWalker()?;
        let mut next = walker.GetParentElement(el);
        while let Ok(parent) = next {
            view = intersect(&view, &parent.CurrentBoundingRectangle()?);
            next = walker.GetParentElement(&parent);
        }
        Ok(view)
    }
}

/// Whether the control's center is in view. A dropdown sticks out of its ancestors, so check what is under the point.
pub fn reachable(el: &IUIAutomationElement, r: &RECT) -> Res<bool> {
    if contains(&viewport(el)?, r) {
        return Ok(true);
    }
    let (x, y) = middle(r);
    let uia = automation()?;
    unsafe {
        let walker = uia.ControlViewWalker()?;
        let mut hit = uia.ElementFromPoint(POINT { x, y });
        while let Ok(e) = hit {
            if uia.CompareElements(&e, el)?.as_bool() {
                return Ok(true);
            }
            hit = walker.GetParentElement(&e);
        }
    }
    Ok(false)
}

/// How many wheel notches away the control is (positive is up); 0 if its center is already in view.
fn notches(control: &RECT, view: &RECT) -> i32 {
    let y = middle(control).1;
    if (view.top..view.bottom).contains(&y) {
        return 0;
    }
    let far = middle(view).1 - y;
    // a notch is usually 50-150 px; stay careful not to overshoot
    if far > 0 { (far / 200).clamp(1, 10) } else { (far / 200).clamp(-10, -1) }
}

/// Scrolls until the control's center is in view; the caller checks the result.
pub fn scroll_to(el: &IUIAutomationElement) -> Res<()> {
    let rect = || unsafe { el.CurrentBoundingRectangle() };
    let in_view = || -> Res<bool> { Ok(unsafe { !el.CurrentIsOffscreen()?.as_bool() } && reachable(el, &rect()?)?) };
    if in_view()? {
        return Ok(());
    }
    let pattern = unsafe { el.GetCurrentPatternAs::<IUIAutomationScrollItemPattern>(UIA_ScrollItemPatternId) };
    if pattern.and_then(|p| unsafe { p.ScrollIntoView() }).is_ok() {
        let mut last = rect()?;
        for _ in 0..20 {
            sleep(Duration::from_millis(100)); // smooth scrolling: wait until the control stops
            let now = rect()?;
            if now == last && in_view()? {
                return Ok(());
            }
            last = now;
        }
    }
    // Qt, WinForms etc. have no ScrollItem, so turn the wheel over the control's area
    let mut stuck = 0;
    for _ in 0..60 {
        let (before, view) = (rect()?, viewport(el)?);
        let amount = notches(&before, &view);
        if amount == 0 || is_empty(&before) || is_empty(&view) || stuck == 3 {
            break;
        }
        input::scroll(middle(&view), amount)?;
        stuck = if rect()? == before { stuck + 1 } else { 0 };
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const VIEW: RECT = RECT { left: 0, top: 0, right: 100, bottom: 100 };

    fn at(top: i32) -> RECT {
        RECT { left: 0, top, right: 10, bottom: top + 10 }
    }

    #[test]
    fn scrolled_out_control_is_outside_its_ancestors() {
        let content = RECT { left: 0, top: -500, right: 100, bottom: 2000 };
        let view = clip(Some(VIEW), "Pane", "Group", &content).unwrap();
        assert_eq!(view, VIEW);
        assert!(contains(&view, &at(50)));
        assert!(!contains(&view, &at(1500)) && !contains(&view, &at(-300)));
        assert_eq!(clip(Some(VIEW), "Pane", "Group", &RECT::default()), Some(VIEW));
    }

    #[test]
    fn dropdown_is_not_clipped_by_its_field() {
        let list = RECT { left: 0, top: 120, right: 100, bottom: 200 };
        let view = clip(Some(at(105)), "ComboBox", "List", &list).unwrap();
        assert!(contains(&view, &at(150)));
    }

    #[test]
    fn wheel_direction_and_distance() {
        assert_eq!([50, 110, -40, 5000, -900].map(|top| notches(&at(top), &VIEW)), [0, -1, 1, -10, 4]);
    }
}
