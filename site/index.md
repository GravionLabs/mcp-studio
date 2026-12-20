---
title: MCP Studio
template: splash
head:
  - tag: title
    content: MCP Studio
hero:
  actions:
    - text: Get started
      link: /mcp-studio/getting-started/
      variant: primary
    - text: See the features
      link: /mcp-studio/features/
      variant: secondary
    - text: Source on GitHub
      link: https://github.com/GravionLabs/mcp-studio
      variant: minimal
vpHero:
  name: MCP Studio
  text: Postman for MCP
  tagline: A desktop app to register, test, inspect and trace Model Context Protocol servers. Everything runs on your computer; secrets stay in the keyring of your system.
  backdrop: true
  frame: true
features:
  - title: Register
    details: stdio and Streamable HTTP servers, with variables and environments. Secrets are kept in the OS keyring, never in the database.
    link: /mcp-studio/features/#register-servers
  - title: Test
    details: Call tools with a form made from their JSON Schema, read resources and get prompts, with validation, progress and cancellation.
    link: /mcp-studio/features/#test-tools-resources-and-prompts
  - title: Inspect
    details: A live timeline of every JSON-RPC message with durations, sizes and estimated token counts, and a diff between two messages.
    link: /mcp-studio/features/#inspect-the-traffic
  - title: Trace
    details: Every session is a trace and every tool call a span, shown as a waterfall with optional OpenTelemetry export.
    link: /mcp-studio/features/#trace-sessions-and-calls
---

## What is MCP Studio

MCP Studio is a desktop app for macOS, Windows and Linux (Tauri, a Rust core and Angular) for people who build or use [MCP](https://modelcontextprotocol.io) servers. It connects to a server, shows what the server offers, calls it, and records every message. It can also sit between a real client, such as Claude Code or GitHub Copilot, and a server and record their traffic.

- [Getting started](/mcp-studio/getting-started/): install the app and make your first call
- [Features](/mcp-studio/features/): register, test, inspect and trace
- [Source and issues on GitHub](https://github.com/GravionLabs/mcp-studio)
