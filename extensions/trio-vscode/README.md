# Trio VS Code Bridge (`trio-vscode`)

Lightweight bridge connecting VS Code / Code-OSS (and all VS Code extensions) directly to a local **Trio** room server.

## Features
- **Activity Bar TreeView (`Room & Harness`)**: Live room status, running agents, spend/cache-hit summary, active PR/CI checks, holds, and constraints.
- **Status Bar**: Shows room cost and prompt-cache hit ratio; click to open Harness Analytics (`#harness`).
- **Commands**:
  - `Trio: Refresh Room`
  - `Trio: Open Room in Browser`
  - `Trio: Open Harness Analytics`
  - `Trio: Post Message to Room`
  - `Trio: Interrupt Running Agent` (with optional steering note)
  - `Trio: Preview Trait Context Routing`

## MCP Integration
Copy `mcp-config.example.json` into `.vscode/mcp.json` to expose Trio's read-only and bounded steering tools (`trio mcp <room-dir>`) to Copilot / VS Code MCP clients.

## Build
```sh
cd extensions/trio-vscode
npm install
npm run compile
```
