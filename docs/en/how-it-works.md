# How it works

[한국어](../how-it-works.md) · **English**

Your notes live as plain files on your device, and recording, transcription, semantic smart search, and (on macOS) speaker detection run locally in pure Rust. Only when you request a summary, enhance a note, or ask Tact a question does the required text go to the AI provider you selected. The source of truth for design decisions and change history is [ARCHITECTURE.md](../../ARCHITECTURE.md) (Korean) and [docs/design/rust-core.md](../design/rust-core.md) (Korean).

## Components

```mermaid
flowchart TB
    subgraph Local["Local device (macOS & Windows)"]
        App["Tauri app<br/>React UI + Pure-Rust backend"]
        Rec["Recorder<br/>macOS Swift · Windows WASAPI"]
        Core["Pure-Rust core<br/>tractus-core · tractus-index · tractus-llm"]
        ML["On-device ML<br/>macOS MLX · Windows ONNX"]
        Files[("Notes folder<br/>~/Tractus/meetings")]
        DB[("SQLite<br/>FTS5 + sqlite-vec")]
        MCP["MCP server<br/>tractus mcp"]
    end
    LLM["LLM API<br/>(OpenAI-compatible · local supported)"]
    Agents["Claude Code · Codex · MCP clients"]

    App -- "subprocess" --> Rec
    App -- "in-process /<br/>long-running CLI jobs" --> Core
    Core --> ML
    Core --> Files
    Core --> DB
    MCP --> DB
    MCP --> Files
    Agents -- "stdio JSON-RPC" --> MCP
    Core -. "only for summaries, enhance & Tact<br/>the text they need" .-> LLM
```

- The Tauri Rust backend calls storage editing, hybrid search, AI workflows, and model management directly in-process, spawning external processes only for native audio recording (`tractus-rec` / `tractus-rec.exe`) and long-running transcription jobs (plus the macOS 9+ speaker helper `tractus-diar` in `recorder/diar/`).
- Apple Silicon Macs run local inference through `tractus-mlx` (`mlx-c`); Windows x64 runs local inference through `tractus-onnx` (`onnxruntime.dll`). No Python runtime is bundled or executed.

## What stays on your device and what leaves

| Data | Where it's processed | Does it leave your device? |
| --- | --- | --- |
| Audio | Recording, transcription, speaker detection (macOS), and word sync (macOS) all on your device | No |
| Transcripts, notes, memos | `~/Tractus/meetings/` | Only required text during summaries, Enhance, or Tact questions (below) |
| Smart search index & vectors | Local SQLite (`~/Tractus/.tractus/index.sqlite`) | No. Both macOS and Windows compute 1024-dim vectors locally via `KURE-v3` (with `Qwen3-Embedding 0.6B` optional on macOS) |
| Speaker voice profiles (macOS) | `~/Tractus/voices.json` (`0600`) | No. Not used for search, summaries, or Tact either |
| Summary & Enhance requests | The AI provider you chose | Note title, speaker names, transcript (including memos), and summary instructions |
| Questions to Tact | The AI provider you chose | Your question, recent chat history, and supporting lines (current note, or top 8 hybrid search hits across notes). If nothing matches, no LLM call is made |
| Model & app downloads | Hugging Face / GitHub Releases | Uses the internet only while downloading |

- API keys are stored only in the app's settings directory (macOS `~/Library/Application Support/dev.tractus.app/` `0600`, Windows `%APPDATA%\dev.tractus.app\`) or `.env.local` — never inside your notes folder, logs, commits, or the MCP server.
- Setting `TRACTUS_LOCAL_ONLY=1` (`--local-only`) blocks remote LLM calls and restricts requests to loopback endpoints (`localhost`, `127.0.0.1`, `::1`).
