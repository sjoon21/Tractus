<a id="readme-top"></a>

<div align="center">

<img src="docs/images/icon.png" alt="Tractus" width="112" height="112">

# Tractus

**A local-first, pure-Rust AI notes app for macOS that turns recordings and memos into searchable, citable memory — for you and for your AI agents.**

Speech recognition, speaker detection, and search run natively on your Mac (Rust + Apple Silicon MLX, no bundled Python). Audio never leaves the device, and every note is a plain file you own.

[![Release][release-shield]][release-url] [![CI][ci-shield]][ci-url] [![License][license-shield]][license-url] [![macOS][macos-shield]][setup-url] [![Local-first][local-shield]][how-url]

**English** · [한국어](README.ko.md)

[**Download**](https://github.com/sjoon21/Tractus/releases/latest) · [Website](https://sjoon21.github.io/Tractus/) · [Setup](docs/en/setup.md) · [Usage](docs/en/usage.md) · [How it works](docs/en/how-it-works.md) · [Roadmap](docs/roadmap.md)

<br>

<img src="docs/images/demo-en.gif" alt="Demo: in a recorded note, Enhance turns my rough memo into a full note backed by the transcript; then Claude Code answers a question about the same meeting, citing the note title and time" width="100%">

<sub>Recorded note → <b>Enhance</b> (my memo + transcript) → <b>ask Claude Code about the meeting</b> (sample data)</sub>

</div>

## Why Tractus

- 🔒 **Everything heavy runs locally.** Recording, transcription, speaker detection, and smart search run natively on-device with Rust and Apple MLX. No audio is uploaded, and recording, transcription, and search work without any API key.
- ⚡ **Native Rust core, zero Python runtime.** Core storage, indexing, LLM streaming, MCP server, and local ML inference (`mlx-c` on macOS, `ort` on Windows) run in-process in Rust — fast startup and a ~70 MB DMG.
- 🤖 **Meeting memory for AI agents.** A built-in MCP server and a one-line Claude Code plugin let Claude Code, Codex, and other agents search your notes and answer with citations like `[Weekly dev sync 00:02:11]`.
- 🧾 **Every claim points back to the audio.** Each summary item, to-do, and AI answer links to the exact moment in the recording — click to listen.
- 📁 **Plain files you own.** Notes live in `~/Tractus/meetings/` as audio, JSON, Markdown, and subtitles. Send any note to Obsidian with one click.
- 🎯 **Measured, not guessed.** Benchmarked on real meetings: Qwen3-ASR-1.7B made 36% fewer character errors than Whisper-large-v3-turbo on Korean meetings (CER 9.49 vs 14.92) and fewer word errors on English meetings (AMI WER 9.50 vs 14.28), transcribing an hour of audio in 8.2 minutes on an M3 ([benchmark](docs/benchmark.md)).

## Features

- **Record anything** — in-person (microphone) or video calls (microphone + system audio), pause/resume, memos and bookmarks while recording, quick recording from the menu bar
- **On-device transcription** — Qwen3-ASR and Whisper on Apple MLX (`mlx-c`) with automatic language detection (Korean, English, and more); drop in audio or video files
- **Speakers** — automatic speaker detection (Nemotron-3-Diarization + FluidAudio for 9+ speakers), rename speakers, and optional CAM++ voice profiles that suggest names in later recordings
- **Word sync** — the spoken word highlights during playback (Qwen3-ForcedAligner); click any word to jump there
- **Enhanced notes** — write rough memos while recording, and Tractus fills in the details from the transcript
- **Summaries** — meeting minutes, brief, to-dos, lecture, interview, ideas, or your own instructions
- **Tact** — ask one note or all of your notes; answers cite the lines they're based on
- **Smart search** — hybrid keyword (SQLite FTS5) plus vector similarity (`sqlite-vec`) search across every note (⌘K)
- **Organize and export** — favorites, tags, folders; TXT, Markdown, SRT, VTT, CSV, DOCX, PDF, full backup (ZIP), and Send to Obsidian
- **Calendar** — upcoming events from macOS Calendar appear on Home; record with the event title, and attendee names help recognition
- **Native feel** — light and dark mode, English and Korean UI, in-app updates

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

1. Download `Tractus-…-arm64.dmg` from [Releases](https://github.com/sjoon21/Tractus/releases/latest) and drag `Tractus.app` into `Applications`.
2. Install ffmpeg:
   ```bash
   brew install ffmpeg
   ```
3. Open the app. The **setup check** walks you through downloading the on-device models and (optionally) adding an AI provider key for summaries and Tact.

> [!NOTE]
> This build isn't signed or notarized by Apple yet. If macOS says the developer can't be verified, go to System Settings › Privacy & Security and click `Open Anyway`. Building from source and troubleshooting are covered in [Setup](docs/en/setup.md).

**Requirements:** Apple Silicon (M1 or later), macOS 14.4+, 16 GB memory recommended (8 GB works with the lite models).

### Ask Claude Code about your meetings

With the app installed, add one plugin to Claude Code — no paths or environment variables to set up:

```
/plugin install tractus --marketplace sjoon21/Tractus
```

```text
> When did we decide to ship the release?
The release moved to October 22 — a week later than planned, because of the payment
API issue and too little QA time. [Weekly dev sync 00:02:11]
```

The plugin bundles the MCP tools (search, transcripts, summaries, to-dos), a meeting-memory skill, and `/tractus:recap last week` for a period recap. Your notes stay on your Mac; only what Claude reads is sent to Claude. See [Agents (MCP)](docs/en/mcp.md).

## Privacy

| Data | Where it goes |
| --- | --- |
| Audio, speaker voice profiles | Stays on your Mac. Never uploaded. |
| Notes, metadata, search data | Local files (`~/Tractus/meetings/`) and a local SQLite database |
| Summaries and questions to Tact | Only the needed text is sent to the AI provider you choose (Upstage, OpenAI, Claude, Gemini, or any OpenAI-compatible API — including one running on your Mac) |

Without any AI key you can still record, transcribe, detect speakers, search, and export. Details: [How it works](docs/en/how-it-works.md).

## FAQ

<details><summary><strong>macOS says the developer can't be verified. Is that safe?</strong></summary>

<br>

> Tractus is a personal open-source project and isn't signed or notarized by Apple (that needs a paid developer account). The DMG on Releases is built from this repository, and each release lists its SHA-256 checksum. To open it the first time, go to System Settings › Privacy & Security and click `Open Anyway`, or run `xattr -dr com.apple.quarantine /Applications/Tractus.app`. In-app updates are signed with the project's own update key and checked before installing.

</details>

<details><summary><strong>Does it work offline, or without an AI key?</strong></summary>

<br>

> Yes. Recording, transcription, speaker detection, word sync, search, and export run on your Mac and work offline once the models are downloaded. Only summaries, minutes, enhanced notes, and Tact need an AI provider, and you can point those at a model running on your own Mac (any OpenAI-compatible server such as Ollama or LM Studio).

</details>

<details><summary><strong>How much does it download, and how much memory does it need?</strong></summary>

<br>

> The lite setup is about 1.2 GB of models and runs on 8 GB of memory. The standard setup (best transcription, speakers, word sync, smart search) is about 4.6 GB and wants 16 GB of memory. Everything is about 5.7 GB. The app itself is a ~70 MB DMG (pure Rust core, no bundled Python runtime). You can start with one transcription engine and add the rest later from the Models screen.

</details>

<details><summary><strong>Does Tractus join my meeting?</strong></summary>

<br>

> No bot joins. Tractus records your microphone, and for video calls also the sound playing on your Mac (system audio). Please let the other people know you're recording.

</details>

<details><summary><strong>Where are my notes and recordings?</strong></summary>

<br>

> In `~/Tractus/meetings/`, one folder per note: compressed audio, `transcript.json`, Markdown, subtitles, and summaries. Models live in the app's settings folder (`~/Library/Application Support/dev.tractus.app/models`) unless you choose another place. API keys are kept in per-provider files there with `0600` permissions, never in your notes folder.

</details>

<details><summary><strong>What can AI agents (MCP) see and do?</strong></summary>

<br>

> The MCP server and Claude Code plugin run on your Mac and read only your notes folder. Six tools only read (status, search, list, transcript, summaries, to-dos); one, `save_summary`, writes a summary after validating it. The MCP server never calls an AI model itself and never gets your API keys. Whatever the agent reads may be sent to that agent's own AI provider.

</details>

<details><summary><strong>Which languages does it understand?</strong></summary>

<br>

> The transcription engine detects the language by itself and handles Korean, English, and mixed speech well; it also covers Chinese, Japanese, and other languages Qwen3-ASR supports. Add product names and people's names to the Dictionary to improve recognition. The app's screens are in English and Korean.

</details>

<details><summary><strong>Windows or Intel Macs?</strong></summary>

<br>

> Windows: a **preview** installer (`Tractus_…_x64-setup.exe`, Windows 11 x64, 16 GB of memory recommended) is on [Releases](https://github.com/sjoon21/Tractus/releases/latest) using the native Rust core and ONNX Runtime (`ort`, no Python bundled). Recording, transcription, summaries, Tact, search, and export work; speaker detection, word sync, voice profiles, live transcription, smart search, calendar, and call detection are locked for now. See [Setup › Windows preview](docs/en/setup.md#11-windows-preview). Intel Macs: no, the macOS on-device models require Apple Silicon (MLX).

</details>

## Tech stack & workspace

[![Rust][rust-badge]][rust-url] [![MLX][mlx-badge]][mlx-url] [![ONNX Runtime][ort-badge]][ort-url] [![Tauri][tauri-badge]][tauri-url] [![React][react-badge]][react-url] [![Tailwind][tailwind-badge]][tailwind-url] [![Swift][swift-badge]][swift-url] [![SQLite][sqlite-badge]][sqlite-url] [![MCP][mcp-badge]][mcp-url]

Tractus is a pure-Rust workspace + Tauri 2 desktop app with no bundled Python runtime:

| Component | Role |
| --- | --- |
| `crates/tractus-core` | Note storage, file locking, audio/DSP front-end, prompts, templates, export (DOCX/MD/SRT/VTT/CSV/ZIP), Obsidian sync, model registry |
| `crates/tractus-index` | SQLite FTS5 syllable-bigram + `sqlite-vec` hybrid search and incremental indexing |
| `crates/tractus-llm` | OpenAI-compatible HTTP/SSE LLM client, AI workflows, Upstage embeddings, resumable model downloader |
| `crates/tractus-mlx` | macOS Apple Silicon local inference via dynamic `mlx-c` FFI (Silero VAD, Qwen3-ASR/Embedding/Aligner, Whisper, Nemotron Diarization, CAM++) |
| `crates/tractus-onnx` | Cross-platform / Windows ONNX Runtime (`ort`) local inference (Silero VAD, Qwen3-ASR, CAM++) |
| `crates/tractus-cli` | Single native `tractus` binary for CLI workflows and the stdio JSON-RPC MCP server |
| `app/` | Tauri 2 desktop shell (in-process Rust core) + React 19 + TypeScript + Tailwind CSS v4 |
| `recorder/` | macOS Swift audio capture (`tractus-rec`) & 9+ speaker helper (`tractus-diar`); `recorder/win/` Rust WASAPI recorder |

## Documentation

User guides are in English; developer and architecture docs are primarily in Korean.

| Doc | What's in it |
| --- | --- |
| [Setup](docs/en/setup.md) | Installer, building from source, permissions, updates, troubleshooting |
| [Usage](docs/en/usage.md) | Creating notes, speakers and editing, summaries and Tact, shortcuts |
| [AI providers and keys](docs/en/ai-services.md) | Configuring AI providers, default models, smart search options |
| [Agents (MCP)](docs/en/mcp.md) | Claude Code plugin, Codex and other agents, the 7 MCP tools |
| [How it works](docs/en/how-it-works.md) | Architecture, what stays local and what leaves your Mac |
| [Rust core design](docs/design/rust-core.md) (Korean) | Pure Rust workspace architecture, MLX/ONNX backends, and bundle sizing |
| [Models and licenses](docs/models.md) (Korean) | Model downloads, registry, licenses, and selection rationale |
| [CLI](docs/cli.md) (Korean) | The `tractus` command line: transcribe, summarize, ask, search, export |
| [Speech recognition benchmark](docs/benchmark.md) (Korean) | Qwen3-ASR vs Whisper vs Nemotron on Korean and English meetings |
| [Architecture](ARCHITECTURE.md) (Korean) | Design decisions, change log, benchmark results |
| [Roadmap](docs/roadmap.md) (Korean) | What's done, what's next, known limits |
| [Contributing](CONTRIBUTING.md) | Dev setup, tests, Clippy/CI rules, commit and PR conventions |

## Contributing

Bug reports and feature ideas are welcome in [GitHub Issues](https://github.com/sjoon21/Tractus/issues). For code contributions, read [CONTRIBUTING.md](CONTRIBUTING.md) and our [Code of Conduct](CODE_OF_CONDUCT.md). To report a security issue privately, see [SECURITY.md](SECURITY.md).

## License

[Apache License 2.0](LICENSE). Each bundled or downloaded model has its own license — see [NOTICE](NOTICE) and [Models and licenses](docs/models.md).

<p align="right"><a href="#readme-top">Back to top ↑</a></p>

[release-shield]: https://img.shields.io/github/v/release/sjoon21/Tractus?style=for-the-badge&color=blue
[release-url]: https://github.com/sjoon21/Tractus/releases/latest
[ci-shield]: https://img.shields.io/github/actions/workflow/status/sjoon21/Tractus/ci.yml?branch=main&style=for-the-badge&label=CI
[ci-url]: https://github.com/sjoon21/Tractus/actions/workflows/ci.yml
[license-shield]: https://img.shields.io/badge/license-Apache--2.0-blue?style=for-the-badge
[license-url]: LICENSE
[macos-shield]: https://img.shields.io/badge/macOS-Apple_Silicon-000000?style=for-the-badge&logo=apple&logoColor=white
[setup-url]: docs/en/setup.md
[local-shield]: https://img.shields.io/badge/local--first-audio_stays_on_Mac-2ea44f?style=for-the-badge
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
