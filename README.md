<a id="readme-top"></a>

<div align="center">

<img src="docs/images/icon.png" alt="Tractus" width="112" height="112">

# Tractus

**A local AI notes app that turns recordings and memos into searchable, citable notes.**

Record and write AI-powered meeting notes right on your device — with on-device speech recognition, semantic search, and local note storage across **macOS (Apple Silicon · MLX)** and **Windows (x64 · ONNX Runtime)**.

[![Release][release-shield]][release-url] [![CI][ci-shield]][ci-url] [![License][license-shield]][license-url] [![Platform][platform-shield]][setup-url] [![Local-first][local-shield]][how-url]

**English** · [한국어](README.ko.md)

[**Download**](https://github.com/sjoon21/Tractus/releases/latest) · [Website](https://sjoon21.github.io/Tractus/) · [Setup](docs/en/setup.md) · [Usage](docs/en/usage.md) · [How it works](docs/en/how-it-works.md) · [Roadmap](docs/roadmap.md)

<br>

<img src="docs/images/demo-en.gif" alt="Demo: in a recorded note, Enhance turns a rough memo into a full note backed by the transcript; then Claude Code answers a question about the same meeting, citing the note title and timestamp" width="100%">

<sub>Recorded note → <b>Enhance</b> (memo + transcript) → <b>Ask Claude Code about the meeting</b> (sample data)</sub>

</div>

## Why Tractus

- 🔒 **Everything runs locally.** Audio capture, transcription, and semantic search (`KURE-v3` on MLX / ONNX Runtime) execute on-device without uploading audio or notes. Recording, transcription, and smart search work without any API key.
- ⚡ **Pure-Rust core.** Note storage, hybrid SQLite indexing, LLM HTTP/SSE streaming, the MCP server, and local ML inference (`mlx-c` on macOS, `ort` on Windows) run in-process in Rust — fast startup and a ~70 MB macOS DMG.
- 🤖 **Meeting memory storage for AI agents.** An in-process stdio MCP server (`tractus mcp`) and a one-line Claude Code plugin let Claude Code, Codex, and other MCP clients search notes and cite exact lines like `[Weekly dev sync 00:02:11]`.
- 🧾 **Every summary links back to audio.** Every summary item, action item, and answer carries line/timestamp citations so you can jump straight to that moment in the recording.
- 📁 **Easy file sharing.** Notes live in `~/Tractus/meetings/` as compressed audio, JSON transcripts, Markdown, subtitles, and summaries. Export to Word/PDF/ZIP or send to Obsidian in one click.
- 🎯 **Measured on real meetings.** Measured on Korean and English meeting recordings: `Qwen3-ASR-1.7B` achieved 36% lower character error rate than Whisper-large-v3-turbo on Korean meetings (CER 9.49 vs 14.92) and lower English WER (AMI 9.50 vs 14.28), processing 1 hour of audio in 8.2 minutes on Apple M3 ([benchmark](docs/benchmark.md)).

## Features

- **Recording** — in-person (microphone) or video calls (microphone + system audio), pause/resume, timestamped memos & bookmarks, tray quick recording
- **On-device speech-to-text** — `Qwen3-ASR` (and Whisper on macOS) with automatic language detection (Korean, English, mixed speech, and more), custom vocabulary boosting, plus drag-and-drop audio/video import
- **Local semantic search** — hybrid keyword (`SQLite FTS5` syllable bigram) + vector similarity (`sqlite-vec`) powered on-device by `KURE-v3` (1024-dim, default on macOS & Windows) or `Qwen3-Embedding 0.6B` (macOS optional), accessed anytime via `⌘K` / `Ctrl+K`
- **Enhanced notes & summaries** — turn rough memos into full notes grounded in the transcript; generate meeting minutes, briefs, to-dos, lecture notes, interviews, ideas, or custom instructions
- **AI (LLM)** — ask questions across a single note or all notes; every answer links back to supporting transcript or memo lines
- **Speakers & word sync (macOS)** — automatic speaker diarization (`Nemotron-3` up to 8 speakers, `FluidAudio` 9+), CAM++ voice profile name suggestions, and word-level playback highlighting (`Qwen3-ForcedAligner`)
- **Live preview & calendar (macOS)** — real-time transcript preview during recording, macOS Calendar upcoming events, and automatic call-app detection
- **Organize & export** — favorites, tags, nested folders; TXT, Markdown, SRT, VTT, CSV, DOCX, PDF, full ZIP backup, and Send to Obsidian

### Platform support

| Capability | macOS (Apple Silicon · MLX) | Windows (x64 · ONNX Runtime) |
| --- | --- | --- |
| Recording (mic + system audio) | ✅ `tractus-rec` (ScreenCaptureKit) | ✅ `tractus-rec.exe` (WASAPI) |
| On-device transcription (ASR) | ✅ Qwen3-ASR 1.7B/0.6B, Korean ASR, Whisper | ✅ Qwen3-ASR 1.7B ONNX INT4 |
| Local smart search (vectors) | ✅ `KURE-v3` (8-bit) / `Qwen3-Embedding 0.6B` | ✅ `KURE-v3` ONNX INT8 |
| Memo notes, Enhance, Summaries, Tact | ✅ All AI providers & local OpenAI-compatible APIs | ✅ All AI providers & local OpenAI-compatible APIs |
| Hybrid search, Folders, Exports, Obsidian | ✅ Full | ✅ Full |
| MCP server (`tractus mcp`) | ✅ CLI binary + Claude Code plugin | ✅ `tractus.exe mcp` |
| Speaker detection, Word sync, Voice profiles | ✅ Built-in | ⏳ Planned ([Windows roadmap](docs/windows/README.md)) |
| Live transcription, Calendar, Call detection | ✅ Built-in | ⏳ Planned ([Windows roadmap](docs/windows/README.md)) |

## Screenshots

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/en/note-dark.png">
  <img src="docs/images/en/note-light.png" alt="Note: transcript by speaker, and a summary whose items link to the moments they came from" width="100%">
</picture>

<table>
  <tr>
    <td width="50%">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/images/en/home-dark.png">
        <img src="docs/images/en/home-light.png" alt="Home: upcoming event, this week and recent notes">
      </picture>
      <p align="center"><b>Home</b> — upcoming event, this week, recent notes</p>
    </td>
    <td width="50%">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/images/en/ask-dark.png">
        <img src="docs/images/en/ask-light.png" alt="Tact: answers cite the lines they come from">
      </picture>
      <p align="center"><b>Tact</b> — every answer cites the transcript</p>
    </td>
  </tr>
  <tr>
    <td width="50%">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/images/en/record-dark.png">
        <img src="docs/images/en/record-light.png" alt="Recording screen">
      </picture>
      <p align="center"><b>Record</b> — live waveform, bookmarks, timestamped memos</p>
    </td>
    <td width="50%">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/images/en/settings-dark.png">
        <img src="docs/images/en/settings-light.png" alt="Settings screen">
      </picture>
      <p align="center"><b>Settings</b> — appearance and language, recording, AI providers, models</p>
    </td>
  </tr>
</table>

> Screenshots use made-up sample data.

## Quick start

### macOS (Apple Silicon)

1. Download `Tractus-…-arm64.dmg` from [Releases](https://github.com/sjoon21/Tractus/releases/latest) and drag `Tractus.app` into `Applications`.
2. Install `ffmpeg`:
   ```bash
   brew install ffmpeg
   ```
3. Launch Tractus. The **Setup check** guides you through downloading on-device models and optionally adding an AI provider key for summaries and Tact.

> [!NOTE]
> Release DMGs use an ad-hoc signature without Apple notarization. On first launch, open **System Settings › Privacy & Security** and click `Open Anyway` (or run `xattr -dr com.apple.quarantine /Applications/Tractus.app`). Requirements: Apple Silicon (M1+), macOS 14.4+, 16 GB RAM recommended (8 GB works with lite models).

### Windows (x64)

1. Download `Tractus_…_x64-setup.exe` from [Releases](https://github.com/sjoon21/Tractus/releases) (or build the latest Pure-Rust + ONNX installer directly with `scripts/build_windows_bundle.sh` — `onnxruntime.dll` and LGPL `ffmpeg.exe` are bundled automatically).
2. Run the per-user installer. If Windows SmartScreen prompts on first launch, click `More info` › `Run anyway`.
3. Launch Tractus and download the ONNX models from the **Setup check** screen.

**Requirements:** Windows 10/11 (x64), 16 GB RAM recommended, 6+ GB free disk space. See [Setup › Windows](docs/en/setup.md#11-windows-preview).

### Build from source

Requires the Rust toolchain (`cargo`), Node.js 20+ / `pnpm`, and CMake/platform build tools (no Python runtime needed).

```bash
git clone https://github.com/sjoon21/Tractus.git
cd Tractus
scripts/bootstrap.sh && scripts/install.sh   # macOS (or cargo build --release on Windows)
```

Full build instructions, environment variables, and troubleshooting: [Setup guide](docs/en/setup.md).

### Ask AI agents about your meetings (MCP)

Add the built-in plugin to Claude Code on macOS (or connect `tractus mcp` / `tractus.exe mcp` on any MCP client):

```text
/plugin install tractus --marketplace sjoon21/Tractus
```

```text
> When did we decide to ship the release?
The release moved to October 22 — a week later than planned, because of the payment
API issue and too little QA time. [Weekly dev sync 00:02:11]
```

Connect Claude Code, Codex or the Claude desktop app from Settings › `Connect AI apps`. The MCP server exposes 7 read-only tools (status, search, list, transcript, live transcript, summaries, to-dos) plus validated `save_summary`. Your notes stay local; only text returned to the agent is visible to that agent's model. See [Agents (MCP)](docs/en/mcp.md).

## Privacy

| Data | Where it goes |
| --- | --- |
| Audio & speaker voice profiles | Stays on your device. Never uploaded. |
| Notes, metadata & search vectors (`KURE-v3` / `Qwen3-Embedding`) | Stored locally in `~/Tractus/meetings/` and `~/Tractus/.tractus/index.sqlite`. Never sent externally. |
| Summaries, Enhance & Tact Q&A | Sends only the needed note text/segments to the LLM provider you configure (Upstage, OpenAI, Claude, Gemini, or any OpenAI-compatible local endpoint such as Ollama, vLLM, or LM Studio) |

Everything outside AI generation works offline with no API key. Enable `TRACTUS_LOCAL_ONLY=1` (`--local-only`) to restrict LLM requests strictly to loopback hosts (`localhost` / `127.0.0.1` / `::1`). Details: [How it works](docs/en/how-it-works.md).

## FAQ

<details><summary><strong>Why does macOS or Windows show an unverified-app warning on first launch?</strong></summary>

<br>

> Tractus is an independent open-source project and isn't signed with paid Apple Developer notarization or an Authenticode certificate. Release binaries are built directly from this repository with published SHA-256 checksums. On macOS, click `Open Anyway` in **System Settings › Privacy & Security** (or run `xattr -dr com.apple.quarantine /Applications/Tractus.app`); in-app updates on macOS are still verified against the project's signing key. On Windows SmartScreen, click `More info` › `Run anyway`.

</details>

<details><summary><strong>Does it work offline, or without an API key?</strong></summary>

<br>

> Yes. Once models are downloaded, recording, transcription, smart semantic search (`KURE-v3` / `Qwen3-Embedding`), speaker detection (macOS), word sync (macOS), and export run offline on your device. Summaries, Enhanced notes, and Tact Q&A require an LLM endpoint — which can also be a local OpenAI-compatible server like Ollama, vLLM, or LM Studio with `TRACTUS_LOCAL_ONLY=1`.

</details>

<details><summary><strong>How much disk space and memory do the models need?</strong></summary>

<br>

> - **macOS (Apple Silicon · MLX):** Required minimum is `~1.0 GB` (0.6B ASR, 8 GB RAM) or `~2.5 GB` (1.7B ASR, 16 GB RAM). Lite preset is `~1.2 GB`; standard preset (ASR 1.7B, speaker detection, word sync, `KURE-v3` search, voice profiles) is `~5.2 GB`. The app DMG itself is `~70 MB`.
> - **Windows (x64 · ONNX):** Required minimum is `~4.4 GB` (`Silero VAD` + `Qwen3-ASR 1.7B ONNX`); adding `KURE-v3 ONNX INT8` smart search brings standard setup to `~5.9 GB`. Memory: 16 GB recommended.

</details>

<details><summary><strong>Which local embedding model does smart search use?</strong></summary>

<br>

> Both macOS and Windows default to **KURE-v3** (Matryoshka 1024-dim — `voyagar/KURE-v3-mlx-8bit` on macOS, `voyagar/KURE-v3-onnx-int8` on Windows) for strong Korean + cross-lingual retrieval completely on-device. On macOS, you can also switch in **Settings › Smart search engine** (or `TRACTUS_EMBED=qwen`) to **Qwen3-Embedding 0.6B 8-bit** (~650 MB) for a smaller footprint or broader multilingual coverage; Tractus automatically rebuilds search vectors on switch.

</details>

<details><summary><strong>Does Tractus join my meetings as a bot?</strong></summary>

<br>

> No bots join your calls. Tractus captures your microphone and local system audio playback directly on your device (`ScreenCaptureKit` on macOS, `WASAPI` loopback on Windows). Please inform call participants when recording.

</details>

<details><summary><strong>Where are notes, models, and API keys stored?</strong></summary>

<br>

> - **Notes & index:** `~/Tractus/meetings/` (one folder per note: Opus audio, `transcript.json`, Markdown, subtitles, summaries) and `~/Tractus/.tractus/index.sqlite`. Override with `TRACTUS_HOME`.
> - **Models:** `~/Library/Application Support/dev.tractus.app/models/` on macOS; `%LOCALAPPDATA%\dev.tractus.app\models\` on Windows. Override with `TRACTUS_MODELS_DIR`.
> - **API keys:** Stored in the app config directory (`~/Library/Application Support/dev.tractus.app/` with `0600` permissions on macOS; `%APPDATA%\dev.tractus.app\` on Windows), never inside your notes folder.

</details>

<details><summary><strong>What can MCP AI agents see and do?</strong></summary>

<br>

> The local `tractus mcp` server only accesses your configured `TRACTUS_HOME` notes folder. Seven tools are read-only (`status`, `search_meetings`, `list_meetings`, `get_transcript`, `get_live_transcript`, `get_summary`, `list_action_items`), and only `save_summary` writes validated structured summaries. The MCP server never reads your LLM API keys and makes no LLM calls itself.

</details>

<details><summary><strong>Which languages and hardware platforms are supported?</strong></summary>

<br>

> Speech recognition automatically detects Korean, English, Korean–English code-switching, Chinese, Japanese, and other languages supported by Qwen3-ASR. The desktop UI supports English and Korean. Supported platforms are **macOS 14.4+ (Apple Silicon M1+)** and **Windows 10/11 (x64)**; Intel Macs are not supported because the macOS backend targets Apple Silicon MLX.

</details>

## Tech stack & workspace

[![Rust][rust-badge]][rust-url] [![MLX][mlx-badge]][mlx-url] [![ONNX Runtime][ort-badge]][ort-url] [![Tauri][tauri-badge]][tauri-url] [![React][react-badge]][react-url] [![Tailwind][tailwind-badge]][tailwind-url] [![Swift][swift-badge]][swift-url] [![SQLite][sqlite-badge]][sqlite-url] [![MCP][mcp-badge]][mcp-url]

Tractus is a pure-Rust workspace + Tauri 2 desktop application with no bundled Python runtime:

| Component | Role |
| --- | --- |
| `crates/tractus-core` | Note store, file locking, audio/DSP front-end, prompts, templates, DOCX/MD/SRT/VTT/CSV/ZIP export, Obsidian sync, model/capability registry |
| `crates/tractus-index` | SQLite FTS5 syllable-bigram + `sqlite-vec` (1024-dim) hybrid search & incremental indexing |
| `crates/tractus-llm` | OpenAI-compatible HTTP/SSE LLM client, AI workflows (summarize/minutes/enhance/polish/ask), resumable HF/URL model downloader |
| `crates/tractus-mlx` | macOS Apple Silicon inference via dynamic `mlx-c` FFI (Silero VAD, Qwen3-ASR/ForcedAligner/Embedding, KURE-v3, Whisper, Nemotron Diarization, CAM++) |
| `crates/tractus-onnx` | Cross-platform & Windows ONNX Runtime (`ort`) inference (Silero VAD, Qwen3-ASR, KURE-v3 INT8, CAM++) |
| `crates/tractus-cli` | Single native `tractus` binary for CLI workflows and the stdio JSON-RPC MCP server |
| `app/` | Tauri 2 desktop shell (in-process Rust core) + React 19 + TypeScript + Tailwind CSS v4 |
| `recorder/` | macOS Swift audio capture (`tractus-rec`) & 9+ speaker helper (`tractus-diar`); `recorder/win/` Rust WASAPI recorder (`tractus-rec.exe`) |

## Documentation

User guides are available in English and Korean; developer and architecture docs are primarily in Korean.

| Doc | What's in it |
| --- | --- |
| [Setup](docs/en/setup.md) ([한국어](docs/setup.md)) | Installers, building from source, permissions, updates, Windows guide, troubleshooting |
| [Usage](docs/en/usage.md) ([한국어](docs/usage.md)) | Recording, memo notes, speakers & editing, summaries, Tact, shortcuts |
| [AI providers and keys](docs/en/ai-services.md) ([한국어](docs/ai-services.md)) | LLM provider setup, local LLMs (Ollama/vLLM), `KURE-v3` vs `Qwen3-Embedding` smart search |
| [Agents (MCP)](docs/en/mcp.md) ([한국어](docs/mcp.md)) | Claude Code plugin, Codex / Antigravity / desktop MCP config, the 8 MCP tools |
| [How it works](docs/en/how-it-works.md) ([한국어](docs/how-it-works.md)) | Pure-Rust architecture, data flow, and privacy boundaries |
| [Rust core design](docs/design/rust-core.md) (Korean) | 6-crate workspace architecture, MLX/ONNX backends, and bundle sizing |
| [Models and licenses](docs/models.md) (Korean) | Model registry (`macOS` & `Windows`), presets, sizes, and licenses |
| [CLI](docs/cli.md) (Korean) | `tractus` terminal commands (transcribe, summarize, ask, index, search, export, mcp) |
| [Speech recognition benchmark](docs/benchmark.md) (Korean) | Qwen3-ASR vs Whisper vs Nemotron benchmarks on Korean & English meetings |
| [Architecture](ARCHITECTURE.md) (Korean) | Current structure and design decisions ([history](docs/history/README.md)) |
| [Roadmap](docs/roadmap.md) (Korean) | Completed milestones, active roadmap, and known limits |
| [Contributing](CONTRIBUTING.md) | Dev environment, Cargo/Vitest checks, Clippy/CI gates, commit & PR format |

## Contributing

Bug reports and feature requests are welcome in [GitHub Issues](https://github.com/sjoon21/Tractus/issues). Before opening a pull request, read [CONTRIBUTING.md](CONTRIBUTING.md) and our [Code of Conduct](CODE_OF_CONDUCT.md). To report a security issue privately, see [SECURITY.md](SECURITY.md).

## License

[GNU AGPL v3](LICENSE) (`AGPL-3.0-only`). Releases up to v0.7.2 were published under Apache-2.0. Bundled and downloaded models have their own licenses — see [NOTICE](NOTICE) and [Models and licenses](docs/models.md).

<p align="right"><a href="#readme-top">Back to top ↑</a></p>

[release-shield]: https://img.shields.io/github/v/release/sjoon21/Tractus?style=for-the-badge&color=blue
[release-url]: https://github.com/sjoon21/Tractus/releases/latest
[ci-shield]: https://img.shields.io/github/actions/workflow/status/sjoon21/Tractus/ci.yml?branch=main&style=for-the-badge&label=CI
[ci-url]: https://github.com/sjoon21/Tractus/actions/workflows/ci.yml
[license-shield]: https://img.shields.io/badge/license-AGPL--3.0-blue?style=for-the-badge
[license-url]: LICENSE
[platform-shield]: https://img.shields.io/badge/platform-macOS_%7C_Windows-000000?style=for-the-badge
[setup-url]: docs/en/setup.md
[local-shield]: https://img.shields.io/badge/local--first-audio_%26_search_on_device-2ea44f?style=for-the-badge
[how-url]: docs/en/how-it-works.md
[rust-badge]: https://img.shields.io/badge/Rust-000000?style=flat&logo=rust&logoColor=white
[rust-url]: https://www.rust-lang.org
[mlx-badge]: https://img.shields.io/badge/MLX-000000?style=flat&logo=apple&logoColor=white
[mlx-url]: https://github.com/ml-explore/mlx
[ort-badge]: https://img.shields.io/badge/ONNX_Runtime-005CED?style=flat&logo=onnx&logoColor=white
[ort-url]: https://onnxruntime.ai
[tauri-badge]: https://img.shields.io/badge/Tauri_2-24C8D8?style=flat&logo=tauri&logoColor=white
[tauri-url]: https://tauri.app
[react-badge]: https://img.shields.io/badge/React-149ECA?style=flat&logo=react&logoColor=white
[react-url]: https://react.dev
[tailwind-badge]: https://img.shields.io/badge/Tailwind_CSS-06B6D4?style=flat&logo=tailwindcss&logoColor=white
[tailwind-url]: https://tailwindcss.com
[swift-badge]: https://img.shields.io/badge/Swift-F05138?style=flat&logo=swift&logoColor=white
[swift-url]: https://www.swift.org
[sqlite-badge]: https://img.shields.io/badge/SQLite-003B57?style=flat&logo=sqlite&logoColor=white
[sqlite-url]: https://www.sqlite.org
[mcp-badge]: https://img.shields.io/badge/MCP-111111?style=flat
[mcp-url]: https://modelcontextprotocol.io
