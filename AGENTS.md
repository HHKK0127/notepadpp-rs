# notepadpp-rs — AI Agent Guide

This file defines conventions and rules for AI agents working on this project.

## Project Structure

```
notepadpp-rs/
├── crates/
│   ├── npp-core/       # Core types: config, language, lexer, PDF, session, workspace, IPC
│   ├── npp-editor/     # EditorState: text buffer, undo, editing operations
│   ├── npp-plugin/     # Plugin API (built-in + dynamic C ABI)
│   └── npp-ui/         # GPUI application: app, editor_view, text_input, theme, fonts
├── src/ (npp-app)      # Binary entry point (main.rs)
├── docs/               # Documentation, porting plan, localization examples
├── scripts/            # Packaging helpers
└── assets/             # Embedded XML data (langs/stylers model)
```

## Language & Communication

- **Responses**: Japanese (説明・計画・設計判断・タスク分解は日本語)
- **Code**: English (identifiers, comments, commit messages)
- **README**: 英日併記（英語を上・日本語を下）
- **Commit messages**: Conventional Commits (`feat:`, `fix:`, `docs:`, etc.)

## Code Conventions

### Naming
- Rust: `snake_case` for functions/variables, `PascalCase` for types
- Files/dirs: `kebab-case`
- Config keys: `snake_case` (JSON) / `PascalCase` (XML)
- One concept, one spelling (not `orgId` + `organizationId`)

### Style
- Run `cargo fmt --all` before committing
- Enable `cargo clippy --all-targets -- -D warnings` — fix all warnings
- Edition 2024: let-chains are available
- Edition 2024: `use<>` syntax for higher-ranked closure bounds

### GPUI (0.3.0)
- `default-features = false, features = ["wayland"]` on Linux
- `text_size(px(n))` for font size, not `font_size`
- `.occlude()` + `.id()` on modal backdrops
- `.id(...)` required before `.overflow_y_scroll()`
- `KeyBinding::new` / `Keystroke::parse` takes `&'static str`
- `cx.listener` is `Fn` — captured values must be `Clone` or used by move
- `WindowHandle::update(cx, |app, window, cx| { ... })` — 3 args
- `cx.refresh_windows()` for full re-render

### Testing
- `cargo test -p npp-core` / `cargo test -p npp-editor` / `cargo test -p npp-ui`
- Each crate tests independently
- Integration tests in `tests/` directories

## Important Precedents

### Config System
- `npp-core::Config` uses serde JSON (`config.json`) with XML round-trip (`config.xml`)
- `ThemeMode: Light/Dark/System` — adapt_syntax_color for dark mode
- IPC via Unix domain socket at `<config>/notepadpp-rs.sock`

### Lexer Architecture
- 5 tokenizer families: CLike / Python / Hash / Markup / Markdown
- Language-specific overrides in `npp-core::lexer::langs.rs`
- 85/97 languages covered

### Plugin System
- Built-in: Whitespace, Sort, Case, Line Tools, Statistics, Encode/Decode, Join/Split
- Dynamic: C ABI via `libloading` + `NppPluginVtable`
- Menu grouped by plugin name

### Print
- PDF generation in `npp-core::pdf` (no external deps)
- PrintSettings: PaperSize, margins, font_size

## Tooling

```shell
# Build & test
cargo build
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt --all

# Run (WSLg)
XDG_RUNTIME_DIR=/mnt/wslg/runtime-dir \
  WAYLAND_DISPLAY=wayland-0 \
  XDG_CONFIG_HOME=/tmp/opencode/cfg \
  ./target/debug/notepadpp-rs [FILE...]

# Release build
cargo build --release
scripts/package-tarball.sh
```

## MCP Server (`npp-mcp`)

A JSON-RPC/stdio MCP server that edits files directly. Arguments travel as
JSON, so backticks, quotes and backslashes need **no shell escaping** — use it
instead of `python3 - <<'PY' ... s.replace(...)` when a string would be awkward
to pass through a shell.

### When to use

Use `npp-mcp` (via `tools` on the `mcpproxy` MCP connection) when:

- editing or inspecting files in the **Windows environment** (for example `C:\...`
  paths, Windows app config, or files opened by the Windows GUI) instead of
  WSL-local paths;
- an exact replacement involves backticks, quotes, backslashes, escapes, or
  multi-line text where shell/python quoting would be error-prone;
- you need structured JSON arguments for exact-match editing (`edit`,
  `replace_string`, `replace_lines`, `replace_range`, `insert_at`), searching
  (`search`), reading (`read_file`), or listing directories (`list_dir`);
- you want to open a file in the running Windows GUI editor with `open_file`
  (IPC to the installed `notepadpp-rs.exe`; the GUI may or may not be running
  for the file-only tools).

Prefer OpenCode's native `read` / `edit` / `write` / `glob` / `grep` tools for
normal WSL repository work. Prefer the shell / `fastsh` for cargo, git, process,
and build tasks—not `npp-mcp`. The Windows build is installed at
`C:\Users\hiroki.kogarumai\AppData\Local\Programs\notepadpp-rs\npp-mcp.exe`
and registered as the `npp-mcp` upstream in `~/.mcpproxy/mcp_config.json`
(mcpproxy invokes it as `/mnt/c/Users/hiroki.kogarumai/AppData/Local/Programs/notepadpp-rs/npp-mcp.exe`).
If calling through `mcpproxy`, use a tool name such as `npp-mcp:read_file`
(e.g. `mcpproxy call tool-read --tool-name=npp-mcp:read_file --json_args='...'`).

Build and run:

```shell
cargo build -p npp-mcp
./target/debug/npp-mcp        # speaks JSON-RPC on stdin/stdout, one line per request
```

Tools (all operate on files, with or without the GUI running):

| Tool | Purpose |
|------|---------|
| `read_file` | Read UTF-8 text (`line_numbers: true` to prefix line numbers) |
| `write_file` | Overwrite a file |
| `edit` | Exact edit with OpenCode-compatible matching (unique match, `replaceAll`, typographic/line fallbacks, EOL preservation) |
| `replace_string` | Exact substring replace (no regex, no escaping); returns count |
| `replace_lines` | Replace 1-based inclusive line range `start_line..=end_line` |
| `replace_range` | Replace 0-based character range `[start, end)` |
| `insert_at` | Insert at 1-based `line` / 0-based `column` |
| `search` | Find text (`regex: true` for regex); returns `line:col: text` |
| `list_dir` | List directory entries |
| `open_file` | Open a file in the running GUI editor via IPC |

Example (replacing a backtick-containing token without escaping pain):

```shell
echo '{"id":1,"method":"tools/call","params":{"name":"replace_string","arguments":{"path":"src/lib.rs","old":"'\''`'\''","new":"\"tick\""}}}' | ./target/debug/npp-mcp
```

When an `edit`-style tool fails on whitespace/unicode mismatches, use
`read_file` with `line_numbers: true` to see the exact current content, then
`replace_lines` / `replace_string` to make the change.