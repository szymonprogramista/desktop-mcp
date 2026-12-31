# desktop-mcp

An [MCP](https://modelcontextprotocol.io) server that lets AI agents see and control Windows desktop apps. Use it for testing desktop applications or for general computer use.

It reads windows through UI Automation, so an agent works with named controls ("click button *Save*") instead of guessing pixels from a screenshot. Screenshots and raw mouse input are there for everything else.

- One 3 MB executable, with no Python or Node.js needed at runtime
- Starts in about 20 ms, uses about 15 MB of RAM after start and no measurable CPU while idle
- Reports ambiguity as an error with a list of candidates instead of clicking the wrong thing
- Tested on WinForms, Qt and Edge windows, including controls scrolled out of view

> [!WARNING]
> This server gives an agent full control of your mouse, keyboard and screen, and lets it start any program with your user's rights. Text shown on screen can contain prompt injections. Keep your client's tool confirmations on, or run it in a virtual machine or a separate account.
>
> **Emergency stop:** move the mouse into any corner of the main screen. Mouse actions and key presses are refused while it is there; `type_text` does not check this.

## Install

### Let your agent do it

Paste this into Claude Code or Codex:

```text
Install the desktop-mcp MCP server on this Windows computer:
1. Download desktop-mcp.exe and SHA256SUMS.txt from
   https://github.com/szymonprogramista/desktop-mcp/releases/latest/download/
   into %LOCALAPPDATA%\Programs\desktop-mcp (create the folder).
2. Compare the SHA-256 of desktop-mcp.exe with SHA256SUMS.txt. If they differ, delete the downloaded files and stop.
3. Register the server under the name "desktop", using the full path to the exe:
   - in Claude Code: claude mcp add --scope user desktop -- "<full path>"
   - in Codex: codex mcp add desktop -- "<full path>"
   If a server named "desktop" already exists, ask me before changing it.
4. Check it with "claude mcp get desktop" or "codex mcp get desktop", then tell me to restart the session.
Do not run the exe as administrator and do not change any other settings.
```

### Do it yourself

Download `desktop-mcp.exe` from [Releases](https://github.com/szymonprogramista/desktop-mcp/releases/latest), then register it with its full path.

**Claude Code**

```powershell
claude mcp add --scope user desktop -- "C:\path\to\desktop-mcp.exe"
```

**Codex**

```powershell
codex mcp add desktop -- "C:\path\to\desktop-mcp.exe"
```

**Other MCP clients**

```json
{
  "mcpServers": {
    "desktop": {
      "command": "C:\\path\\to\\desktop-mcp.exe"
    }
  }
}
```

The exe is not code-signed, so Windows SmartScreen may show a warning.

### Build from source

You need [Rust](https://rustup.rs), with either the MSVC or the GNU toolchain. Developed on Windows 11 with Rust 1.100 (GNU).

```powershell
cargo build --release
```

The server is `target\release\desktop-mcp.exe`. It talks MCP over stdio.

## Tools

| Tool | What it does |
|---|---|
| `list_windows` | Lists visible windows with their handles |
| `focus_window` | Brings a window to the front |
| `launch` | Starts a program that outlives the server |
| `ui_tree` | Lists visible controls: type, name, value, state, id, position |
| `click_element` | Clicks a control by name, type or id; can wait for the expected result |
| `set_value` | Replaces a field's text and reads the value back |
| `scroll_to_element` | Scrolls until a control is in view |
| `wait_for_element` | Waits for a window or control to appear or become enabled |
| `screenshot` | Captures the screen or one window, at most 1280 px wide |
| `click`, `drag`, `scroll` | Mouse actions at screenshot coordinates |
| `type_text`, `press` | Types Unicode text; presses keys and shortcuts |

A `window` argument is part of the window title (case-sensitive) or `hwnd:123` from `list_windows`.

A typical sequence:

```text
launch            command="notepad"
wait_for_element  window="Notepad"
ui_tree           window="Notepad"
type_text         window="Notepad" text="Hello"
```

`ui_tree` returns one line per control:

```text
Edit 'Name' ='Alice' id=name @ (170, 63)
CheckBox 'Agree' [x] id=agree @ (80, 178)
Button 'Save' (disabled) id=save @ (400, 65)
```

## Performance

Measured on a laptop with an Intel Core i5-11400H, 16 GB RAM, a 1920×1080 display at 100% scaling and Windows 11.

| Operation | Median time |
|---|---:|
| Startup until ready | 20 ms |
| `list_windows` | 32 ms |
| `ui_tree`, WinForms form (14 lines) | 54 ms |
| `ui_tree`, Edge page (506 lines) | 95 ms |
| `screenshot`, full screen | 84 ms |
| `screenshot`, one window | 243 ms |
| `click_element` | 561 ms |
| `set_value`, 11 characters | 645 ms |

| Resource | Usage |
|---|---:|
| RAM after start (working set) | 14.9 MB |
| RAM after the benchmark | 28.1 MB |
| Peak RAM | 66.0 MB |
| CPU time, idle for 10 s | 0 ms |
| CPU time, all 90 benchmark calls | 2.5 s |

These are results of one run, with 10 or 20 repetitions per operation. Times are measured by the client and include the MCP round trip.

Actions contain deliberate pauses so that apps can keep up. Capturing one window waits 200 ms for it to repaint. Repeated clicks are spaced by the system double-click time (500 ms by default), which dominates the `click_element` result.

To measure your own machine (this takes over the mouse and keyboard for about a minute and needs Microsoft Edge):

```powershell
pip install -r tests/requirements.txt
python tests/bench.py
```

## Known limitations

- Without `window`, screenshots and coordinates cover only the main monitor.
- Windows blocks input to apps running as administrator unless the server runs as administrator too.
- Some windows, mostly browsers, may capture as black. The server warns about it; use `ui_tree` there.
- `set_value` appends instead of replacing in fields that ignore Ctrl+A, such as a plain .NET Framework WinForms `TextBox`. The returned value shows it.
- An open WinForms `ComboBox` reports its items several times, so `click_element` cannot single one out.

## Development

```powershell
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt --check
python tests/smoke.py     # does not touch the mouse or keyboard
python tests/actions.py   # takes over the mouse and keyboard for about a minute
```

The Python tests need `tests/requirements.txt` and a release build. `actions.py` opens its own WinForms, Qt and Edge windows.

## License

[MIT](LICENSE)
