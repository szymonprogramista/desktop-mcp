"""Benchmark on the script's own WinForms and Edge windows. TAKES OVER THE MOUSE AND KEYBOARD for about a minute.
Measures target/release/desktop-mcp.exe by default; pass another server command as arguments.
Times are measured by the client, so they include JSON-RPC over stdio."""

import asyncio
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path

import psutil
from mcp import ClientSession, StdioServerParameters
from mcp.client.stdio import stdio_client

ROOT = Path(__file__).parent.parent
SERVER = sys.argv[1:] or [str(ROOT / "target/release/desktop-mcp.exe")]
PARAMS = StdioServerParameters(command=SERVER[0], args=SERVER[1:])
EDGE = r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe"
FORM, PAGE = "RustMcpTest", "BenchEdge"
LINKS = 500
MB = 1024 * 1024


def row(what, times):
    times = sorted(t * 1000 for t in times)
    print(f"| {what} | {statistics.median(times):.0f} ms | {times[0]:.0f}-{times[-1]:.0f} ms | {len(times)} |")


def start(folder, page):
    form = ROOT / "tests/windows/actions_winforms.ps1"
    powershell = ["powershell", "-NoProfile", "-ExecutionPolicy", "Bypass", "-WindowStyle", "Hidden", "-File"]
    edge = [EDGE, f"--user-data-dir={folder}", "--no-first-run", "--window-size=1200,800", "--app=" + page.as_uri()]
    return [subprocess.Popen([*powershell, str(form)]), subprocess.Popen(edge, stderr=subprocess.DEVNULL)]


def stop(processes):
    for p in processes:
        subprocess.run(["taskkill", "/PID", str(p.pid), "/T", "/F"], capture_output=True, check=False)


async def startup():
    start = time.perf_counter()
    async with stdio_client(PARAMS) as (r, w), ClientSession(r, w) as s:
        await s.initialize()
        return time.perf_counter() - start


def memory(tree):
    info = [p.memory_info() for p in tree]
    total = [sum(getattr(i, key) for i in info) / MB for key in ("rss", "private", "peak_wset")]
    return "working set {:.1f} MB, private {:.1f} MB, peak working set {:.1f} MB".format(*total)


def cpu(tree):
    return sum(sum(p.cpu_times()[:2]) for p in tree)


async def measure(s, tree):
    async def call(tool, **args):
        start = time.perf_counter()
        result = await s.call_tool(tool, args)
        took = time.perf_counter() - start
        text = result.content[0].text if result.content[0].type == "text" else ""
        assert not result.isError, (tool, text)
        return took, text

    print("after start:", memory(tree))
    before = cpu(tree)
    await asyncio.sleep(10)
    print(f"CPU while idle for 10 s: {(cpu(tree) - before) * 1000:.0f} ms\n")

    await call("wait_for_element", window=FORM, name="Save", timeout=30)
    await call("wait_for_element", window=PAGE, name=f"Link {LINKS}.", control_type="Hyperlink", timeout=30)
    _, form = await call("ui_tree", window=FORM)
    _, page = await call("ui_tree", window=PAGE, max_items=5000)
    form, page = len(form.splitlines()), len(page.splitlines())

    print("| operation | median | min-max | runs |\n|---|---|---|---|")
    before = cpu(tree)
    for what, runs, tool, args in (
        ("list_windows", 20, "list_windows", {}),
        (f"ui_tree, WinForms form ({form} lines)", 20, "ui_tree", {"window": FORM}),
        (f"ui_tree, Edge page ({page} lines)", 10, "ui_tree", {"window": PAGE, "max_items": 5000}),
        ("screenshot, full screen", 10, "screenshot", {}),
        ("screenshot, one window", 10, "screenshot", {"window": FORM}),
        ("click_element", 10, "click_element", {"window": FORM, "automation_id": "agree"}),
        (
            "set_value, 11 characters",
            10,
            "set_value",
            {"window": FORM, "automation_id": "field", "text": "hello world"},
        ),
    ):
        row(what, [(await call(tool, **args))[0] for _ in range(runs)])
    print(f"\nCPU for all calls above: {cpu(tree) - before:.1f} s")
    print("after the calls:", memory(tree))


async def main():
    print("server:", Path(SERVER[-1]).name)
    row("startup to initialized", [await startup() for _ in range(10)])
    links = "".join(f"<p><a href='#'>Link {i}.</a></p>" for i in range(1, LINKS + 1))
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as folder:
        page = Path(folder) / "page.html"
        # columns keep every link inside the window: ui_tree lists only visible controls
        style = "<style>body{columns:20;font-size:8px;margin:4px}p{margin:0}</style>"
        page.write_text(f"<meta charset=utf-8><title>{PAGE}</title>{style}{links}", encoding="utf-8")
        async with stdio_client(PARAMS) as (r, w), ClientSession(r, w) as s:
            await s.initialize()
            tree = psutil.Process().children(recursive=True)  # before the test windows start
            windows = start(folder, page)
            try:
                await measure(s, tree)
            finally:
                stop(windows)


asyncio.run(main())
