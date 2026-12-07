[한국어](../setup.md) · **English**

# Install guide

Tractus provides packaged installers for **macOS (Apple Silicon)** and **Windows (x64)** on [GitHub Releases](https://github.com/sjoon21/Tractus/releases), or you can build the pure-Rust workspace directly from source with zero Python runtime.

- **Prebuilt installers:** see [§10](#10-downloading-the-prebuilt-app) for macOS (`.dmg`) and [§11](#11-windows-preview) for Windows (`x64-setup.exe`).
- **Building from source (macOS):** `scripts/bootstrap.sh` installs missing build dependencies via Homebrew, and `scripts/install.sh` builds the Rust core, native recorder, and Tauri app. Nothing uses `sudo` or pipes remote install scripts.
- **Requirements:**
  - macOS: Apple Silicon (M1+), macOS 14.4+, 15 GB free disk space, 16 GB RAM recommended (8 GB works with lite models)
  - Windows: Windows 10/11 (x64), 8+ GB free disk space, 16 GB RAM recommended ([§11](#11-windows-preview))

## 1. Quick install (macOS from source)

```bash
git clone https://github.com/sjoon21/Tractus.git && cd Tractus
scripts/bootstrap.sh      # installs missing build tools from Brewfile
scripts/install.sh        # builds Rust CLI core, Swift recorder, and Tauri app
```

| Command | What it does | Notes |
| --- | --- | --- |
| `scripts/bootstrap.sh` | Checks Xcode Command Line Tools and Homebrew, installs missing tools from [Brewfile](../../Brewfile) (`rust`, `mlx`, `mlx-c`, `node`, `pnpm`, `ffmpeg`), then runs `install.sh --check` | Finishes in seconds if tools are already present |
| `scripts/install.sh` | Runs `cargo build --release --locked -p tractus-cli`, `swift build`, `pnpm install`, and `pnpm tauri build`, then prints `tractus doctor` | Supports `--models standard --copy-app`, `--with-fluid`, `--check` |
| Model download | From the in-app **Setup check** or `tractus models download --preset standard` ([§2](#2-first-launch)) | Depends on connection speed |

- **No new terminal needed** unless you just installed Xcode Command Line Tools (`xcode-select --install`) or Homebrew for the first time (follow the printed `brew shellenv` instructions and reopen your shell).
- **Useful options:**
  - `scripts/bootstrap.sh --check` / `scripts/install.sh --check` — read-only diagnostics
  - `scripts/bootstrap.sh --yes --with-install` — unattended tools setup + build
  - `scripts/install.sh --models standard --copy-app` — download standard models and copy `Tractus.app` to `~/Applications`
- Update an existing source checkout with `scripts/update.sh`, or remove build outputs with `scripts/clean.sh` ([§7](#7-updating), [Disk usage](#disk-usage)).

> **Do not move the repository after building from source.** Source builds locate `app/src-tauri/target/release/tractus` and `recorder/.build/release/tractus-rec` relative to the checkout. If you move the folder, run `scripts/install.sh` again from the new path.

## 2. First launch

```bash
open app/src-tauri/target/release/bundle/macos/Tractus.app    # or ~/Applications/Tractus.app
```

If macOS shows an "unidentified developer" prompt, see [§5](#5-permissions). Setup flows in order: **Setup check → Download models → API key (optional)**. Recording, transcription, and smart search work without an API key.

### Setup check

The **Setup check** opens on first launch and stays accessible from Settings and Home.

| Section | What it checks |
| --- | --- |
| System | Apple Silicon · macOS 14.4+ (Windows: x64 · Windows 10/11), RAM, free disk space |
| Tools | `ffmpeg` (`brew install ffmpeg` on macOS; bundled on Windows), native recorder, `tractus` binary |
| Models | Installed state for required/recommended/optional models plus preset install buttons |
| Permissions | Microphone and system audio (macOS Calendar access is requested only when connected) |
| AI summaries & questions | Whether at least one LLM provider key is configured |

Run the same check from the CLI:

```bash
tractus doctor            # human-readable report
tractus doctor --json     # machine-readable JSON
```

### Downloading models

Models download to `~/Library/Application Support/dev.tractus.app/models` on macOS and `%LOCALAPPDATA%\dev.tractus.app\models` on Windows (existing `~/Tractus/models` directories continue to be used). Move them via `Change location…` in the `Models` screen, `tractus models move <folder>`, or `TRACTUS_MODELS_DIR`. Clean up removed model folders with `Clean up` in UI or `tractus models prune`.

```bash
tractus models list                          # install status & disk usage
tractus models download --preset standard    # download recommended set
tractus models download diarizer aligner     # specific model IDs
tractus models remove aligner                # remove one model
```

Interrupted downloads resume cleanly when re-run.

#### Model reference

**macOS (Apple Silicon · MLX)**

| ID | Name | Size | Level | Unavailable without it |
| --- | --- | --- | --- | --- |
| `vad` | Speech detection (`Silero VAD v6`) | 1.2 MB | Required | Transcription, live preview |
| `asr-std` | Standard ASR (`Qwen3-ASR 1.7B 8-bit`) | 2.5 GB | Required (one of) | Transcription |
| `asr-lite` | Lite ASR (`Qwen3-ASR 0.6B 8-bit`) | 1.0 GB | Required (one of) | Transcription, **live preview (required even if `asr-std` is present)** |
| `asr-ko-mix` | Korean-English ASR (`BuzzASR Korean`) | 1.7 GB | Required (one of) | Transcription (Whisper family, no custom vocabulary) |
| `asr-ko-univa` | Korean fine-tuned ASR (`TeamUNIVA Qwen3-ASR 1.7B Korean`) | 2.5 GB | Required (one of) | Transcription (custom vocabulary supported) |
| `diarizer` | Speaker detection (`Nemotron 3 Diarization`) | 199 MB | Recommended | Automatic speaker labels (up to 8 speakers) |
| `aligner` | Word sync (`Qwen3-ForcedAligner 0.6B`) | 1.3 GB | Optional | Word-level timestamps & playback highlighting |
| `embedding` | Smart search default (`KURE-v3 MLX 8-bit`) | 1.2 GB | Optional | Semantic smart search (keyword match always works) |
| `embedding-qwen` | Smart search lite (`Qwen3-Embedding 0.6B 8-bit`) | 649 MB | Optional | Optional lightweight/multilingual search model |
| `voices` | Speaker voices (`3D-Speaker CAM++`) | 28 MB | Optional | Speaker voice registration & name suggestions |
| `fluid` | 9+ speaker detection (`FluidAudio`) | 22 MB + helper | Optional | Speaker detection for 9+ speakers (needs `--with-fluid`) |

**Windows (x64 · ONNX Runtime)**

| ID | Name | Size | Level | Unavailable without it |
| --- | --- | --- | --- | --- |
| `vad` | Speech detection (`Silero VAD v6 ONNX`) | 1.3 MB | Required | Transcription |
| `asr-std` | Standard ASR (`Qwen3-ASR 1.7B ONNX`) | 4.4 GB | Required | Transcription |
| `embedding` | Smart search (`KURE-v3 ONNX INT8`) | 1.5 GB | Optional | Semantic smart search (keyword match always works) |

- **`Required (any one engine)`**: You only need one ASR engine on macOS. Live transcription preview requires `16 GB+` RAM and `asr-lite` (`0.6B`).
- **Smart search**: Both macOS and Windows default to **local `KURE-v3` (Matryoshka 1024-dim)**. On macOS you can also download `embedding-qwen` (`Qwen3-Embedding 0.6B`) and switch in Settings › `Smart search engine`.
- Model licenses are documented in [NOTICE](../../NOTICE) and [Models and licenses](../models.md).

#### Recommended sets

| Set | macOS included models & size | Windows included models & size | Target |
| --- | --- | --- | --- |
| Standard (`--preset standard`) | `vad`, `asr-std`, `diarizer`, `aligner`, `embedding`, `voices` (~5.2 GB) | `vad`, `asr-std`, `embedding` (~5.9 GB) | 16 GB+ RAM recommended |
| Lite (`--preset lite`) | `vad`, `asr-lite`, `diarizer` (~1.2 GB) | Not supported (macOS only) | 8 GB Macs |
| Required only (`--preset required`) | `vad` + recommended ASR engine (1.0–2.5 GB) | `vad` + `asr-std` (~4.4 GB) | Minimal capture → transcribe → summarize |
| All (`--preset all`) | Every macOS model (`~11.0 GB`) | Same as Standard (`~5.9 GB`) | All built-in models for the OS |

### Adding an API key

Summaries, Enhance, and Tact call an OpenAI-compatible LLM API (audio never leaves your device, and semantic search stays local).

- **In the app:** Open Settings › `AI summaries and questions`, choose a provider (Upstage, OpenAI, Claude, Gemini, or Custom), enter your key, and click `Test connection`. Local endpoints (`localhost` such as Ollama/vLLM) work without a key.
- **CLI:** Add keys to `.env.local` and run `tractus llm test` ([AI providers and keys](ai-services.md#summaries-decisions-and-to-dos)).

Without an API key, recording, transcription, smart search, and exports all work offline.

---

## 3. Requirements and tools

| Item | macOS Minimum / Recommended | Windows Minimum / Recommended |
| --- | --- | --- |
| CPU / Chip | Apple Silicon (M1+) / M1 Pro+ (no Intel Macs) | x64 (`AMD64`) (no Arm Windows) |
| OS | macOS 14.4+ | Windows 10 (2004+) / Windows 11 x64 |
| Memory | 8 GB (`lite`) / 16 GB+ | 8 GB (warning) / 16 GB+ recommended |
| Free disk space | 15+ GB (source build) / 8+ GB (prebuilt) | 8+ GB (app + ~5.9 GB ONNX models + notes) |

### Disk usage

- Packaged macOS Pure-Rust bundle (`v0.7.0+`): `Tractus.app` is **~211 MB**, DMG is **~70 MB** (no bundled Python runtime).
- During Rust development, `[profile.dev] debug = "line-tables-only"` in `Cargo.toml` reduces `target/` bloat, and `scripts/clean.sh` cleans rebuildable artifacts ([§4](#scriptscleansh)).

### macOS build tools

`scripts/bootstrap.sh` checks and installs missing formulas from [Brewfile](../../Brewfile):

| Tool | Role | Install | Required |
| --- | --- | --- | --- |
| Xcode Command Line Tools (Swift 5.10+) | Build native recorder (`tractus-rec`) | `xcode-select --install` | Required |
| Swift 6.2+ (Xcode 26) | Build 9+ speaker helper (`tractus-diar`) | Update Xcode | `--with-fluid` only |
| Rust (`cargo`) | Build pure-Rust crates & Tauri backend | `brew install rust` (existing rustup works) | Required |
| `mlx`, `mlx-c` | Apple Silicon Metal GPU backend (`tractus-mlx`) | `brew install mlx mlx-c` | Required |
| Node.js 22.12+ & `pnpm` | Build React frontend | `brew install node pnpm` | Required |
| `ffmpeg` | Audio decoding & file import | `brew install ffmpeg` | Required for transcription |

---

## 4. Install scripts (macOS)

### `scripts/bootstrap.sh`

| Option | Effect |
| --- | --- |
| `--check` | Prints tool status and `brew bundle check` without installing |
| `--yes` | Non-interactive install |
| `--with-install` | Runs `scripts/install.sh` immediately after setup |

### `scripts/install.sh`

Safe to re-run; executes four steps in order:

| Step | Command | Output |
| --- | --- | --- |
| 1 | `cargo build --release --locked -p tractus-cli` | `app/src-tauri/target/release/tractus` |
| 2 | `swift build -c release` (`recorder/`) | `recorder/.build/release/tractus-rec` (+ `tractus-diar` with `--with-fluid`) |
| 3 | `pnpm install --frozen-lockfile` | Frontend packages |
| 4 | `pnpm tauri build --bundles app` | `app/src-tauri/target/release/bundle/macos/Tractus.app` |

- Options: `--with-fluid`, `--models <required|standard|lite|all>`, `--copy-app`, `--check`.

### `scripts/update.sh`

```bash
scripts/update.sh --check                  # inspect incoming commits
scripts/update.sh [install.sh options]     # git pull --ff-only → scripts/install.sh → check
```

### `scripts/clean.sh`

Reports artifact sizes and deletes only rebuildable build caches (never touches `models/`, `data/`, `TRACTUS_HOME`, or source files).

| Option | Effect |
| --- | --- |
| (none) | Deletes `app/src-tauri/target`, `recorder/.build`, `recorder/diar/.build` |
| `--all` | Also deletes `app/node_modules` |
| `--yes` / `--force` | Non-interactive / delete even while running |

---

## 5. Permissions

(macOS settings shown below. On Windows, microphone access is controlled under Windows Settings › Privacy & security › Microphone.)

| Permission | Prompt trigger | If denied |
| --- | --- | --- |
| Microphone | First recording | System Settings › Privacy & Security › Microphone |
| System audio | First call / system-audio recording | System Settings › Privacy & Security › Screen & System Audio Recording |
| Calendar (optional) | Clicking `Connect calendar` in Settings | System Settings › Privacy & Security › Calendars |

### "Unidentified developer" warning

Release and local macOS builds use ad-hoc signing without Apple notarization:
- macOS 15+: try opening once, then **System Settings › Privacy & Security › Open Anyway**
- macOS 14: right-click › `Open`
- Terminal: `xattr -dr com.apple.quarantine /Applications/Tractus.app`

---

## 6. Folders

| Item | macOS path | Windows path |
| --- | --- | --- |
| Notes (audio, JSON, Markdown, summaries) | `~/Tractus/meetings/` (`TRACTUS_HOME`) | `%USERPROFILE%\Tractus\meetings\` |
| Custom vocabulary, voice profiles | `~/Tractus/glossary.md`, `voices.json` | `%USERPROFILE%\Tractus\glossary.md` |
| Search index | `~/Tractus/.tractus/index.sqlite` | `%USERPROFILE%\Tractus\.tractus\index.sqlite` |
| Models | `~/Library/Application Support/dev.tractus.app/models/` (`TRACTUS_MODELS_DIR`) | `%LOCALAPPDATA%\dev.tractus.app\models\` |
| App settings & API keys | `~/Library/Application Support/dev.tractus.app/` | `%APPDATA%\dev.tractus.app\` |

Avoid putting `~/Tractus` inside iCloud Drive, Dropbox, OneDrive, Google Drive, or an Obsidian vault so large audio recordings aren't continuously synced.

---

## 7. Updating

- **Source builds (macOS):** Quit the app and run `scripts/update.sh` ([§4](#scriptsupdatesh)).
- **Prebuilt macOS `.dmg`:** Update inside `Settings › Updates` ([§10](#data-and-updates)).
- **Upgrading to `KURE-v3` (`PR #163`):** Download the new `embedding` model (`KURE-v3`, ~1.2 GB macOS / ~1.5 GB Windows) and run `tractus index` (or let the open app refresh automatically) to rebuild search vectors locally. Remove unused `embedding-qwen` or legacy folders with `tractus models remove` / `tractus models prune`.

---

## 8. Troubleshooting

| Symptom | Check & fix |
| --- | --- |
| Missing `ffmpeg` | Run `brew install ffmpeg` on macOS, then click `Check again` (Windows installers bundle `ffmpeg.exe`) |
| Transcribe button disabled | Missing `vad` or an ASR engine — click `Install models` in Setup check |
| `Partially downloaded` / `Damaged` model | Run `tractus models remove <ID>` then `tractus models download <ID>` (or `Download again` in UI) |
| TLS errors on corporate proxies | Ensure the corporate root CA is trusted in macOS System Keychain or Windows Certificate Store |
| Out of memory on 8 GB Mac | Switch to `lite` (`asr-lite` 0.6B) and turn off live transcription preview |
| Binary path broken after moving repo | Re-run `scripts/install.sh` and reset binary path in Settings to `Automatic` |
| Stale model directories taking space | Run `tractus models list` then `tractus models prune` |

---

## 9. Uninstalling (macOS)

```bash
rm -rf /Applications/Tractus.app ~/Applications/Tractus.app
rm -rf "$HOME/Library/Application Support/dev.tractus.app"   # settings, API keys, models
rm -rf ~/Tractus/models                                      # legacy models folder if present
tccutil reset All dev.tractus.app                            # reset permissions (optional)
```

`~/Tractus/meetings/` is excluded intentionally so you don't lose your notes.

---

## 10. Downloading the prebuilt app

Run `Tractus.app` without cloning or installing developer tools. Since `v0.7.0`, the bundle is pure Rust + MLX (`~211 MB` app, `~70 MB` DMG, zero Python). Install `ffmpeg` separately via Homebrew.

### Installing

1. Download `Tractus-<version>-arm64.dmg` from [GitHub Releases](https://github.com/sjoon21/Tractus/releases/latest) and drag `Tractus.app` into `Applications` (does not include the optional `tractus-diar` helper; supports up to 8 speakers).
2. Dismiss the unnotarized gatekeeper check via **System Settings › Privacy & Security › Open Anyway** or `xattr -dr com.apple.quarantine /Applications/Tractus.app`.
3. Launch Tractus to complete **Setup check → Download models → API key**, and install `brew install ffmpeg`.

### Data and updates

Notes, models, and settings live outside `.app` ([§6](#6-folders)) and persist across updates.

- Prebuilt DMGs (v0.1.1+) support signed in-app updates under `Settings › Updates` against official non-prerelease GitHub Releases (`latest.json`, ~70 MB download).
- Source builds update via `scripts/update.sh` ([§7](#7-updating)).

### Building it yourself

```bash
scripts/build_app_bundle.sh [--out dist/bundle.noindex] [--with-fluid]
scripts/make_dmg.sh dist/bundle.noindex/Tractus.app
```

- `build_app_bundle.sh` builds `tractus`, stages `libmlxc.dylib`, `libmlx.dylib`, and `mlx.metallib` into `Contents/Resources/runtime/`, rewrites library load paths to `@loader_path`, compiles `tractus-rec`, validates minimum macOS deployment target `<= 14.4`, and ad-hoc signs all Mach-O binaries.
- Full signed updater releases (`Tractus.app.tar.gz`, `.sig`, `latest.json`, `.dmg`, `.sha256`) are generated with `scripts/release.sh [--publish]` using `~/.tauri/tractus.key`. Keep `app/src-tauri/tauri.conf.json`, `app/src-tauri/Cargo.toml`, and `app/package.json` version numbers in sync.

---

## 11. Windows preview

Pure-Rust + ONNX Runtime (`ort`) installer guide for Windows x64.

### Installing

1. Download `Tractus_<version>_x64-setup.exe` from [GitHub Releases](https://github.com/sjoon21/Tractus/releases) (or build the latest Pure-Rust + `KURE-v3` installer from source below). Verify checksums with `Get-FileHash <file>`.
2. Because the NSIS installer is unsigned, click `More info` → `Run anyway` if Windows SmartScreen prompts.
3. Installs per-user into `%LOCALAPPDATA%\Tractus\` with zero admin elevation and zero Python runtime. Includes pure-Rust `tractus.exe`, pinned `onnxruntime.dll`, WASAPI `tractus-rec.exe`, and a minimal LGPL `bin\ffmpeg.exe` build (`licenses\ffmpeg\`).
4. On launch, open **Setup check** to download the ONNX models (`vad` + `Qwen3-ASR 1.7B ONNX` ~4.4 GB, plus `KURE-v3 ONNX INT8` smart search ~1.5 GB = ~5.9 GB total).

### What works and what's locked

- **Works:** microphone + WASAPI loopback recording, file import, local transcription (`Qwen3-ASR 1.7B ONNX`), **local smart search (`KURE-v3 ONNX INT8`)**, memo notes, custom vocabulary, summaries, minutes, Enhance, Tact, Smart fix, exports, Obsidian sync, and `tractus.exe mcp`.
- **Planned / locked:** speaker detection, word sync, voice profiles, live transcription, Calendar, call detection, and the bash-based Claude Code plugin ([Windows status](../windows/README.md)).

### Requirements and expectations

- Windows 10 (2004+) or Windows 11 **x64** (Arm Windows unsupported); **16 GB RAM recommended** (ONNX 1.7B uses ~7–9 GB CPU memory during transcription).
- CPU inference runs slower than Apple Silicon Metal; transcription waits until recording finishes before starting.

### Folders, updates and uninstalling

- Notes live in `~\Tractus`, app settings & API keys in `%APPDATA%\dev.tractus.app\`, models in `%LOCALAPPDATA%\dev.tractus.app\models`, and logs in `%APPDATA%\dev.tractus.app\logs\app.log`.
- **No in-app auto-updater on Windows yet:** install the newer `.exe` installer in place (notes, models, and settings are preserved). Uninstall via Windows Settings › Apps or `uninstall.exe`.

### Building it from the repository

On Windows (Git Bash), run `scripts/build_windows_bundle.sh [--ffmpeg <dir>]` to produce `dist/windows/Tractus_<version>_x64-setup.exe` (building minimal LGPL `ffmpeg.exe` via `scripts/build_ffmpeg_windows.sh` on Linux). See [docs/windows/README.md](../windows/README.md).
