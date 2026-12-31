"""Action tests on the script's own WinForms, Qt and Edge windows. TAKES OVER THE MOUSE AND KEYBOARD for about a minute.
Tests target/release/desktop-mcp.exe by default; pass another file as an argument."""

import asyncio
import importlib.util
import re
import subprocess
import sys
import tempfile
from pathlib import Path

import win32con
import win32gui
from mcp import ClientSession, StdioServerParameters
from mcp.client.stdio import stdio_client

ROOT = Path(__file__).parent.parent
SERVER = Path(sys.argv[1] if len(sys.argv) > 1 else ROOT / "target/release/desktop-mcp.exe").resolve()
WINDOWS = ROOT / "tests/windows"
EDGE = Path(r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe")
POWERSHELL = [
    "powershell",
    "-NoProfile",
    "-ExecutionPolicy",
    "Bypass",
    "-WindowStyle",
    "Hidden",
    "-File",
]
bad = []


def check(what, got, *want, without=None):
    ok = all(w in got for w in want) and (without is None or without not in got)
    print(
        "OK  " if ok else "FAIL",
        what,
        "" if ok else "-> " + got[:300].replace("\n", " / "),
    )
    if not ok:
        bad.append(what)


def page(folder):
    """Page with 60 links; a click writes the link name into a fixed label."""
    script = "document.getElementById('l').textContent='Click '+this.textContent;return false"
    links = "".join(f"<p style='height:40px'><a href='#' onclick=\"{script}\">Item {i}.</a></p>" for i in range(1, 61))
    # a menu sticking out of its parent: the browser itself knows it is visible
    menu = (
        "<div style='position:fixed;right:150px;top:9px;height:10px;width:60px'>"
        "<button style='position:absolute;top:60px'>Overhang</button></div>"
    )
    path = Path(folder) / "page.html"
    label = "<div id=l style='position:fixed;right:9px;top:9px'>empty</div>"
    path.write_text(
        f"<meta charset=utf-8><title>ScrollEdge</title>{label}{menu}{links}",
        encoding="utf-8",
    )
    return path.as_uri()


async def actions(call):
    window = "RustMcpTest"

    async def tree(**kwargs):
        return (await call("ui_tree", window=window, **kwargs)).replace("\r", "")

    async def label():
        await asyncio.sleep(0.2)
        return await tree(contains="id=result")

    async def at(control):
        return map(
            int,
            re.search(rf"id={control} @ \((-?\d+), (-?\d+)\)", await tree()).groups(),
        )

    form = subprocess.list2cmdline([*POWERSHELL, str(WINDOWS / "actions_winforms.ps1")])
    check("launch", await call("launch", command=form), "pid ")
    check(
        "launch bad path",
        await call("launch", command=r"C:\not\there.exe"),
        "WMI code 9",
    )
    found = await call("wait_for_element", window=window, name="Save", enabled=True, timeout=20)
    check("wait window", found, "Button")
    late = await call("wait_for_element", window=window, name="Unavailable", enabled=True, timeout=0.5)
    check("wait disabled", late, "ERROR Window/control not found after 0.5s", "disabled")

    text = "Zażółć 😀 {x}+^%"
    check(
        "set_value",
        await call("set_value", window=window, automation_id="field", text=text),
        f"'{text}'",
    )
    check(
        "set_value overwrites",
        await call("set_value", window=window, name="Field", text="abc"),
        "value: 'abc'",
    )
    saved = await call("click_element", window=window, name="save", wait_for="Saved: abc")
    check("click_element", saved, "appeared: ")
    again = await call("click_element", window=window, automation_id="save", wait_for="Saved")
    check("marker already visible", again, "Not clicked")
    later = await call("click_element", window=window, name="Save as", wait_for="Done")
    check("wait_for late", later, "Done later")
    never = await call(
        "click_element",
        window=window,
        name="Save as",
        wait_for="Never",
        wait_timeout=0.3,
    )
    check("wait_for no effect", never, "ERROR Clicked, but")
    check(
        "submit",
        await call("set_value", window=window, automation_id="field", text="q", submit=True),
        "'q'",
    )
    check("submit effect", await label(), "Enter")
    x, y = await at("field")
    check(
        "set_value x,y",
        await call("set_value", window=window, x=x, y=y, text="by point"),
        "'by point'",
    )

    hwnd = win32gui.FindWindow(None, window)
    win32gui.ShowWindow(hwnd, win32con.SW_MINIMIZE)
    await asyncio.sleep(0.5)
    check(
        "minimized: click",
        await call("click_element", window=window, automation_id="agree"),
        "ok;",
    )
    check("minimized: effect", await tree(name="Agree"), "[x]")
    win32gui.ShowWindow(hwnd, win32con.SW_MINIMIZE)
    await asyncio.sleep(0.5)
    typed = await call("set_value", window=window, automation_id="field", text="from taskbar")
    check("minimized: set_value", typed, "'from taskbar'")

    x, y = await at("board")
    shot = await call("click", window=window, x=x, y=y, clicks=2, screenshot_after=True)
    check("double click and screenshot", shot, "<image>")
    check("double click effect", await label(), "Double Left")
    await call("click", window=window, x=x, y=y, button="right")
    check("right click", await label(), "Click Right")
    await call("drag", window=window, x1=x - 60, y1=y, x2=x + 60, y2=y)
    check("drag", await label(), "Drag 120")
    await call("scroll", window=window, x=x, y=y, amount=-2)
    check("scroll", await label(), "Wheel -240")
    check(
        "point outside window",
        await call("click", window=window, x=5000, y=5),
        "outside the screenshot",
    )

    await call("click_element", window=window, automation_id="multi")
    await call("type_text", window=window, text="a\tb\r\nżółw ({[~]})")
    check("type_text", await tree(), "a\tb\nżółw ({[~]})")
    for keys in ("ctrl+end", "shift+left", "delete"):
        await call("press", window=window, keys=keys)
    check("shift+arrow", await tree(), "żółw ({[~]}'")
    check(
        "ambiguous",
        await call("click_element", window=window, control_type="Button", name=""),
        "Several",
    )
    check(
        "bad type",
        await call("click_element", window=window, control_type="Knob", name="x"),
        "Unknown",
    )
    check("alt+f4", await call("press", window=window, keys="alt+f4"), "ok")
    await asyncio.sleep(0.5)
    check("window closed", await call("focus_window", title=window), "No window")


def start(command):
    return subprocess.Popen(command, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


def stop(process):
    subprocess.run(
        ["taskkill", "/PID", str(process.pid), "/T", "/F"],
        capture_output=True,
        check=False,
    )


async def scrolling(call, window, command):
    process = start(command)
    try:
        found = await call("wait_for_element", window=window, name="Item 1.", timeout=15)
        check(f"{window}: start", found, "Item 1.")
        tree = await call("ui_tree", window=window, name="Item")
        check(
            f"{window}: ui_tree without scrolled-out",
            tree,
            "Item 1.",
            without="Item 50.",
        )
        win32gui.ShowWindow(win32gui.FindWindow(None, window), win32con.SW_MINIMIZE)
        await asyncio.sleep(0.7)
        restored = await call(
            "click_element",
            window=window,
            name="Item 2.",
            wait_for="Click Item 2.",
        )
        check(f"{window}: click in minimized", restored, "appeared")
        for tool, extra in (
            ("click_element", {}),
            ("wait_for_element", {"timeout": 0.3}),
        ):
            hint = await call(tool, window=window, name="Item 50.", **extra)
            check(
                f"{window}: {tool} gives a hint",
                hint,
                "ERROR",
                "out of view",
                "scroll_to_element",
            )
        link = {"control_type": "Hyperlink"} if window == "ScrollEdge" else {}
        for name in ("Item 50.", "Item 3."):
            check(
                f"{window}: scroll to {name}",
                await call("scroll_to_element", window=window, name=name),
                "ok, in view",
                name,
            )
            clicked = await call(
                "click_element",
                window=window,
                name=name,
                wait_for="Click " + name,
                **link,
            )
            check(f"{window}: click {name}", clicked, "appeared")
        check(
            f"{window}: missing",
            await call("scroll_to_element", window=window, name="Not there"),
            "ERROR No control",
        )
        check(
            f"{window}: several",
            await call("scroll_to_element", window=window, name="Item 1"),
            "Several",
            "more",
        )
        if window == "ScrollEdge":
            check(
                f"{window}: overhang",
                await call("click_element", window=window, name="Overhang"),
                "ok;",
            )
        else:
            await call("click_element", window=window, control_type="ComboBox", name="")
            check(
                f"{window}: dropdown",
                await call("ui_tree", window=window, name="Beta"),
                "ListItem 'Beta'",
            )
        if window == "ScrollQt":  # WinForms reports the same item many times, so it cannot be singled out
            picked = await call("click_element", window=window, name="Beta", control_type="ListItem")
            check(f"{window}: pick from list", picked, "ok;")
            check(
                f"{window}: picked",
                await call("ui_tree", window=window, contains="ComboBox"),
                "'Beta'",
            )
    finally:
        stop(process)


async def main():
    params = StdioServerParameters(command=str(SERVER))
    async with stdio_client(params) as (r, w), ClientSession(r, w) as session:
        await session.initialize()

        async def call(tool, **args):
            result = await session.call_tool(tool, args)
            text = " | ".join(getattr(c, "text", "<image>") for c in result.content)
            return ("ERROR " if result.isError else "") + text

        await actions(call)
        await scrolling(call, "ScrollWinForms", [*POWERSHELL, str(WINDOWS / "scroll_winforms.ps1")])
        if importlib.util.find_spec("PySide6"):
            await scrolling(call, "ScrollQt", [sys.executable, str(WINDOWS / "scroll_qt.py")])
        else:
            print("SKIPPED Qt: no PySide6")
        if EDGE.exists():
            with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as folder:
                options = [
                    f"--user-data-dir={folder}",
                    "--no-first-run",
                    "--window-size=700,600",
                ]
                await scrolling(call, "ScrollEdge", [str(EDGE), *options, "--app=" + page(folder)])
        else:
            print("SKIPPED Edge: not installed")
    print("FAILED: " + ", ".join(bad) if bad else "OK: all actions")


sys.stdout.reconfigure(encoding="utf-8")
asyncio.run(asyncio.wait_for(main(), 150))
sys.exit(bool(bad))
