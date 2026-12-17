# Claude Code, Codex and Antigravity (MCP)

[한국어](../mcp.md) · **English**

Agent CLIs connect to Tractus via the Model Context Protocol (MCP) to search past notes, cite exact moments like `[Weekly dev sync 00:05:31]`, and save structured summaries. **The MCP server never calls an LLM or receives API keys.** Reasoning happens inside your CLI client using its own subscription or credentials.

## Connect from the app (easiest)

In the app, open Settings › `Connect AI apps` and press `Connect` next to Claude Code, Codex or Claude (the desktop app). Tractus shows the file it is about to change and only edits it after you confirm. It works the same way on macOS and Windows.

| AI app | File that changes | After connecting |
| --- | --- | --- |
| Claude Code | `~/.claude.json` (`claude mcp add`) | Start it again |
| Codex | `~/.codex/config.toml` (`codex mcp add`) | Start it again |
| Claude desktop app | `claude_desktop_config.json` (only adds `mcpServers.tractus`) | Quit it completely, then reopen |

The registered command is `<tractus inside the app> mcp --app`. `--app` follows the data folder, models folder and smart search engine from the app's settings, and never reads `.env` from the project you are working in. If you move the data folder, you don't need to reconnect.

## Claude Code plugin (macOS)

With the macOS app installed, one command wires up the MCP server and skills — no manual paths required:

```text
/plugin install tractus --marketplace sjoon21/Tractus
```

From a shell: `claude plugin marketplace add sjoon21/Tractus && claude plugin install tractus@tractus` (Claude Code 2.1.275+ supports `--marketplace` in one step).

- **Lookup order** (`plugins/tractus/bin/tractus-mcp`):
  - `tractus`: `TRACTUS_BIN` → path configured in app Settings → `/Applications/Tractus.app` or `~/Applications/Tractus.app` (`Contents/Resources/runtime/bin/tractus`) → `~/.local/bin` / `/opt/homebrew/bin` → `PATH`
  - Data directory: `TRACTUS_HOME` → app Settings → `~/Tractus`
  - Models directory: `TRACTUS_MODELS_DIR` → app Settings → core default
- **Manual override:** If auto-detection misses a custom location, set `tractus executable` and `Tractus data folder` under `/plugin` › Installed › tractus › Configure options, or pass `--config tractus_bin=/path --config tractus_home=/path`.
- **Included:** `tractus` MCP server (`mcp__plugin_tractus_tractus__search_meetings`, etc.), `meetings` skill, and `/tractus:recap [period]`.
- **Security boundary:** The server changes directory into `TRACTUS_HOME` so it won't pick up `.env` files from your active coding workspace, and restricts note access to inside `TRACTUS_HOME`.
- **Windows users:** The plugin wrapper `bin/tractus-mcp` is a bash script, so on Windows use **Connect from the app** above.

## Connecting directly (Antigravity, or CLI only)

With the app installed, you can drop `TRACTUS_HOME` from the commands below and add `--app` after `mcp`.

Opening the desktop app automatically updates your search index. If you run CLI-only without opening the app, index your notes locally once first (`KURE-v3` or `Qwen3-Embedding`):

```bash
tractus index
```

Point your MCP client to the native `tractus` binary:
- **Packaged app:** macOS `/Applications/Tractus.app/Contents/Resources/runtime/bin/tractus` · Windows `%LOCALAPPDATA%\Tractus\runtime\tractus.exe`
- **Source build:** `app/src-tauri/target/release/tractus` (or `tractus.exe` on Windows)

**Claude Code** — place the server name before `-e`:

```bash
# macOS (packaged app example)
claude mcp add -s user tractus -e TRACTUS_HOME=$HOME/Tractus \
  -- /Applications/Tractus.app/Contents/Resources/runtime/bin/tractus mcp
```

```powershell
# Windows (PowerShell example)
claude mcp add -s user tractus -e TRACTUS_HOME=$env:USERPROFILE\Tractus `
  -- "$env:LOCALAPPDATA\Tractus\runtime\tractus.exe" mcp
```

**Codex CLI** — Codex doesn't inherit shell environment variables, so declare `env` explicitly in `~/.codex/config.toml`:

```toml
[mcp_servers.tractus]
command = "/Applications/Tractus.app/Contents/Resources/runtime/bin/tractus"
args = ["mcp"]
env = { TRACTUS_HOME = "/Users/me/Tractus" }
# Read tools are auto-approved. Uncomment below to also auto-approve saving validated summaries:
# tools.save_summary.approval_mode = "approve"
```

**Antigravity CLI (`agy`)**

```bash
agy mcp add --env TRACTUS_HOME=$HOME/Tractus \
  tractus /Applications/Tractus.app/Contents/Resources/runtime/bin/tractus mcp
```

For headless runs (`agy -p`), allow `"mcp(tractus/*)"` under `permissions.allow` in `~/.gemini/antigravity-cli/settings.json`. Pass `TRACTUS_MODELS_DIR` if your models live outside the default app directory.

## Available MCP tools (8)

| Tool | What it does |
| --- | --- |
| `status` | Data directory, index status, vector count (check first if results look empty) |
| `search_meetings` | Local hybrid search (`KURE-v3`/`Qwen3` + FTS5) with date, note, tag, and folder filters plus segment/memo citations |
| `list_meetings` | List notes in a date range |
| `get_transcript` | Paged transcript and memo lines with user edits applied |
| `get_summary` / `list_action_items` | Read saved summaries (`template`) and recent action items |
| `get_live_transcript` | Finished lines of the conversation being recorded (`after` returns only new lines). Only when turned on in Settings |
| `save_summary` | Schema-validated summary write tool (the only write operation) |

### Note links

Search results, note lists, action items and transcripts include a `link` (`tractus://note/<note id>?line=<line id>`). Opening it shows that line in the Tractus app. Some AI apps may not make these links clickable.

### Reading the conversation while recording (macOS)

This is off by default. Turn on both live transcription and `Read the conversation while recording` in Settings, and `get_live_transcript` works from your next recording. Finished lines are kept in `$TRACTUS_HOME/recordings/.live-<recording id>.jsonl` (POSIX `0600`) only while recording, then deleted.

Example: `claude -p "Find in my notes how last quarter's GPU server purchase decision changed, and cite sources"`

Do not connect a `TRACTUS_HOME` directory containing transcripts from non-redistributable datasets (such as AI Hub). Any note text read by an MCP client is sent to that client's LLM provider.
