# Tractus

Tractus is a local-first notes and recording app for macOS (Apple Silicon, MLX) and Windows (x64, ONNX Runtime). Notes are the core; recording, transcription, summaries, questions and search extend them. Everything runs on the device in pure Rust except summaries, note completion and Tact, which call the AI provider the user chose.

Code is the source of truth. This file holds only binding rules. Read the linked docs when your task touches that area.

## Guardrails

These bind every agent and person working in this repository.

### Forbidden

- Committing secrets, `.env*`, `models/` or `data/`. AI Hub transcripts must never be committed, logged or sent to a remote LLM.
- Writing API keys to `$TRACTUS_HOME`, `settings.json`, the webview, logs or error messages.
- Sending note content anywhere except the AI provider the user selected. Search and indexing stay on the device. MCP answers only the client the user connected, and never receives an LLM key.
- Permanently deleting notes. Notes move to the Trash, from the app UI only: no `tractus delete` and no MCP delete tool.
- Overwriting the original transcript `text`. Edits go to `corrected_text`.
- Adding GPL, LGPL or AGPL dependencies. The one exception is the separately executed LGPL `ffmpeg.exe` on Windows.
- Changing `LICENSE`, rewriting published git history, or weakening a test to make it pass.

### Ask first

- A new runtime dependency or a new AI connection method.
- Adding or replacing a registered speech or embedding model. Measure it on the `bench/` metrics first.
- A change to the note file format, the MCP tool list, or privacy behavior.
- Merging a pull request, publishing a release, or uploading anything public.

### Required before a pull request

Run the checks that cover your change. CI runs the same ones.

| Change | Check |
| --- | --- |
| Rust | `cargo test --locked --workspace` and `cargo clippy --locked --workspace --all-targets -- -D warnings` |
| Frontend | `pnpm --dir app test` and `pnpm --dir app build` |
| Recorder | `(cd recorder && swift build -c release && swift test)` |
| Windows code | `cargo check --locked -p tractus-core -p tractus-onnx --tests --target x86_64-pc-windows-msvc` |
| Scripts, plugin, release notes | `python3 -m unittest discover -s tests -v` |
| Any source file | `node scripts/check_comments.mjs` |
| User-facing text | `scripts/check_words.sh` prints nothing |
| Dependencies | `python3 scripts/check_licenses.py` |

Report a failed or skipped check with its real output. Never list a command you did not run.

## No code comments

Do not write comments in source code: no explanations, docblocks, section banners, dates, version numbers, change history or `TODO` notes. Use clear names, small functions and types. Put reasons and history in the commit message or pull request, and lasting design context in `docs/`.

Only these are allowed:

- Directives a tool reads: `#[allow]`, `@ts-expect-error`, `words-ok`, `i18n-ok`, shebangs, version comments on pinned actions.
- `// SAFETY:` on `unsafe` code.
- `// Source:` with the origin and license of ported code.
- `// Quirk:` with one line about an operating system, driver or model behaviour that the code cannot show.

Even these never contain dates, Tractus release versions, issue numbers or the history of a change.

This covers application code, tests, scripts, styles and workflows. `node scripts/check_comments.mjs` checks it in CI, and `--fix` removes what is not allowed.

## Tests

- Assert what a machine consumes: parsed values, error codes, file formats, state changes, command arguments.
- Do not assert documentation, prompt or README wording. A prose-only change needs no test.
- Do not depend on timing. Wait for the event or state with a time limit.
- `scripts/check_words.sh` and `app/src/i18n.test.ts` cover UI wording. Do not add other wording tests.

## Working safely

- Test with a temporary `TRACTUS_HOME`. Never run development commands against the user's real `~/Tractus`.
- Stop only processes you started.
- Stage files by path. Never use `git add .` or `git add -A`.
- Keep unrelated working-tree changes out of your commits.

## Commits and pull requests

- Write commits, pull request titles and descriptions in English: `[Type] scope: Summary`. `scripts/check_pr_title.sh` checks the title; types and scopes are in [CONTRIBUTING.md](CONTRIBUTING.md#commit-and-pr-titles).
- Branches are `<type>/<short-name>`, created from an up-to-date `main`.
- One pull request, one topic. A release pull request contains no features or fixes.
- Disclose AI assistance in the description and with a `Co-Authored-By:` trailer.

## Core invariants

- **Local files are the source of truth.** The SQLite index can always be rebuilt.
- **Locking:** every change to an existing `transcript.json` happens inside `store::note_lock(dir)`. Do slow work outside the lock, then re-read and merge inside it.
- **Displayed text:** always read it through `store::seg_text` and memos through `store::memo_lines` or `store::memo_segments`.
- **Word timing:** when `words` is not null, `words[k].text == seg_text(s).split_whitespace()[k]`.
- **Evidence:** every extracted item needs valid `segment_ids`. Unconfirmed speaker labels never become owners.
- **Voice profiles** stay in `$TRACTUS_HOME/voices.json` and require consent.
- **Settings** are saved only through `patch_settings`.
- **Models and features** are declared once, in `crates/tractus-core/src/models_registry.rs`.
- **macOS and Windows:** a change for one must not change behavior on the other.

Details for every area: [docs/contributing/invariants.md](docs/contributing/invariants.md).

## Where things are

| Path | Contents |
| --- | --- |
| `crates/tractus-core` | Note storage, speech pipeline, prompts, export, model registry |
| `crates/tractus-index` | Keyword and vector search |
| `crates/tractus-llm` | AI provider client, AI workflows, model downloads |
| `crates/tractus-mlx`, `crates/tractus-onnx` | On-device inference for macOS and Windows |
| `crates/tractus-cli` | `tractus` command and MCP server |
| `app/src-tauri`, `app/src` | Desktop backend (Tauri 2) and frontend (React, TypeScript, Tailwind v4) |
| `recorder/`, `recorder/win/` | macOS (Swift) and Windows (Rust) recorders |
| `plugins/tractus` | Claude Code plugin |

| Before you change | Read |
| --- | --- |
| Screens | [app/DESIGN.md](app/DESIGN.md) |
| User-facing text | [WORDS.md](WORDS.md) sections 1, 2 and 5, plus the section for that screen |
| A design decision | [ARCHITECTURE.md](ARCHITECTURE.md) |
| App and recorder contracts | [docs/desktop.md](docs/desktop.md) |
| Windows | [docs/windows/README.md](docs/windows/README.md) |
| Commands and environment | [docs/cli.md](docs/cli.md), `.env.example` |
