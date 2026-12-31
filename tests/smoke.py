"""Smoke test: starts the server over stdio like an MCP client and calls tools that do not touch the mouse or keyboard.
Tests target/release/desktop-mcp.exe by default; pass another file as an argument."""

import asyncio
import base64
import sys
from pathlib import Path

from mcp import ClientSession, StdioServerParameters
from mcp.client.stdio import stdio_client

EXE = Path(__file__).parent.parent / "target/release/desktop-mcp.exe"
TOOLS = {
    "screenshot", "click", "drag", "scroll", "scroll_to_element", "type_text", "press", "launch", "set_value",
    "list_windows", "focus_window", "ui_tree", "click_element", "wait_for_element",
}  # fmt: skip


async def main():
    params = StdioServerParameters(command=sys.argv[1] if len(sys.argv) > 1 else str(EXE))
    async with stdio_client(params) as (r, w), ClientSession(r, w) as s:
        await s.initialize()
        tools = (await s.list_tools()).tools
        assert {t.name for t in tools} == TOOLS, tools
        assert all(t.description for t in tools)

        shot = (await s.call_tool("screenshot", {})).content[0]
        png = base64.b64decode(shot.data)
        width = int.from_bytes(png[16:20], "big")
        assert shot.mimeType == "image/png" and 0 < width <= 1280, (shot.mimeType, width)

        windows = (await s.call_tool("list_windows", {})).content[0].text
        assert "(hwnd:" in windows

        bad = await s.call_tool("press", {"keys": "ctrl+nosuchkey"})
        assert bad.isError, "an unknown key should be an error"
    print(f"OK: {len(tools)} tools")


asyncio.run(main())
