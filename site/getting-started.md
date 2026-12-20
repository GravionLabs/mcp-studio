---
title: Getting started
description: Install MCP Studio and make your first tool call.
---

## Install

Download the installer for your system from the [latest release](https://github.com/GravionLabs/mcp-studio/releases/latest):

| System  | File                                                                        |
| ------- | --------------------------------------------------------------------------- |
| macOS   | `.dmg` (`aarch64` for Apple silicon, `x64` for Intel), signed and notarized |
| Windows | `-setup.exe` or `.msi`; they are not code-signed, so Windows may warn you   |
| Linux   | `.AppImage`, `.deb` or `.rpm`                                               |

**Check for updates** in the status bar installs signed updates of the AppImage, Windows and macOS installs; `.deb` and `.rpm` installs are updated through the package manager. Nothing is checked in the background.

To build it from source, follow [CONTRIBUTING.md](https://github.com/GravionLabs/mcp-studio/blob/main/CONTRIBUTING.md).

## First steps

1. Start the app and choose **Try a demo server** on the welcome page. It adds the test server that ships with the app, with tools such as `echo` and `add`.
2. Press **Connect**.
3. Choose a tool, fill in the form and press **Run**. The result is shown below the form.
4. Look at the inspector: every JSON-RPC message of the session is listed there, with its duration and size.
5. Open the **Traces** page to see the session as a waterfall.

## Your own server

Choose **Add a server** and enter a name and either a command (stdio) or a URL (Streamable HTTP). If you already use servers in Claude Desktop or Claude Code, **Import from Claude** takes them over.

## Record a real client

MCP Studio can also record what another client, such as Claude Code, Claude Desktop, GitHub Copilot or OpenCode, sends to your server. The [steps are in the README](https://github.com/GravionLabs/mcp-studio#record-a-real-client).
