# Contributing to Tractus

Issues and pull requests are welcome. For a large change, open an issue first so we can agree on the approach.

All commit messages, PR titles and PR descriptions are written in **English**. In-repo docs and UI text follow their own rules (`CLAUDE.md`, `WORDS.md`).

## Repository layout

```text
ARCHITECTURE.md   Design backbone (decisions, change log, roadmap, Phase 0 results)
CLAUDE.md         Working rules for agents and contributors (model and pipeline defaults, data rules)
WORDS.md          Glossary for user-facing text and the banned-word check
crates/           Pure Rust core: tractus-core, -index, -llm, -onnx, -mlx, -cli (docs/design/rust-core.md)
src/tractus/      Legacy Python core, kept for parity fixtures (scripts/gen_parity_fixtures.py)
app/              Tauri 2 desktop app (Rust + React + TypeScript + Tailwind v4). UI rules: app/DESIGN.md
recorder/         Swift recorder tractus-rec (diar/: helper tractus-diar); recorder/win/: Windows recorder (Rust)
scripts/          bootstrap.sh, install.sh, update.sh, clean.sh, build_app_bundle.sh, make_dmg.sh, release.sh
docs/             setup, usage, cli, mcp, how-it-works, models, ai-services, desktop contract, roadmap, releases/
tests/            pytest (synthetic meeting fixtures)
bench/            Benchmarks and evaluations (only metric summaries and reports are committed)
plugins/tractus/  Claude Code plugin (MCP)
```

```bash
uv run pytest                          # unit and CLI tests (no models or API keys)
cargo test --locked --workspace        # Rust core crates
uv run pytest -m slow                  # real-model tests (needs models/)
uv run pytest -m llm                   # real LLM API smoke tests (providers with a key only)
cd app && pnpm install && pnpm test && pnpm build   # app: vitest, tsc, vite
cd app/src-tauri && cargo test                      # app Rust tests
(cd recorder && swift build -c release && swift test)       # recorder (Swift 5.10+)
(cd recorder/diar && swift build -c release && swift test)  # 9+ speaker helper (Swift 6.2+)
cd app && pnpm tauri dev               # run the app (browser preview: http://localhost:1420/preview.html, fake data)
scripts/check_words.sh                 # banned-word check for user-facing text (no output = pass)
uv run python scripts/check_licenses.py   # copyleft check (Python, npm, Rust)
scripts/check_pr_title.sh "<title>"    # PR title check (same as CI)
```

## Workflow

1. Branch from `main` (fork first if you are not a maintainer): `git checkout -b fix/recorder-track-end`.
   Branch names are `<type>/<short-kebab-name>` with a lowercase type from the table below.
2. Write the change and its tests together. Run the checks above that touch your change.
3. Open a pull request. Fill in the template. CI runs on Apple Silicon macOS and must pass before merge:
   - core `pytest` (no slow, llm or network tests) and the copyleft check
   - app `pnpm test`, `pnpm build`, `cargo test`
   - recorder `swift test`
   - banned-word check `scripts/check_words.sh`
   - PR title check (`.github/workflows/pr-title.yml`)
4. PRs are **squash-merged**. The PR title becomes the commit subject on `main` with ` (#N)` appended, so the title is what matters most.

## Commit and PR titles

```text
[Type] scope: Summary
[Type] [Platform] scope: Summary
```

Examples:

```text
[Fix] recorder: Align track end with duration on stop
[Feat] [Windows] asr: Add Qwen3-ASR and Silero VAD ONNX adapters
[Refactor] core/index: Move FTS sync into tractus-index
[Perf] live: Cut first-caption latency by pre-warming the 0.6B model
[Doc] repo: Add contribution guide and PR title check
[Release] v0.7.0
Revert "[Fix] app: Open the Dock menu on click"
```

**Type** (exactly one):

| Type | Use for |
| --- | --- |
| `Feat` | New user-facing capability |
| `Fix` | Bug fix |
| `Perf` | Faster or smaller, same behavior |
| `Refactor` | Code change with no behavior change |
| `Doc` | Documentation only |
| `Test` | Tests only |
| `CI` | Workflows, build scripts, dependency bumps |
| `Chore` | Anything else (tooling, cleanup) |
| `Release` | Version bump and release notes only: `[Release] vX.Y.Z`, no scope. Ship fixes in their own PR first |
| `Revert` | Use GitHub's default `Revert "<original title>"` |

**Platform** (optional): `[macOS]` or `[Windows]`, only when the change affects that platform alone.

**Scope** (required): the area that changed, lowercase. Use `/` for a sub-area (`core/index`). Prefer one of:

| Scope | Area |
| --- | --- |
| `core` | Core crates and shared core code (`crates/`, `src/tractus/`) |
| `asr`, `vad`, `diar`, `align`, `voices`, `live`, `itn` | Speech pipeline stages |
| `search`, `mcp` | Index, embeddings, MCP server |
| `llm`, `summary`, `minutes`, `ask`, `polish` | AI features and providers |
| `note`, `export`, `obsidian`, `calendar` | Notes, organizing, export |
| `models` | Model registry, download, install |
| `app` | Desktop app (UI and Tauri shell) |
| `recorder` | `tractus-rec`, `tractus-diar`, `recorder/win/` |
| `bundle` | App bundle, installer, updater, release scripts |
| `plugin` | Claude Code plugin |
| `bench` | Benchmarks and evaluations |
| `deps` | Dependency updates |
| `repo` | Repo-wide docs, templates, workflows |

**Summary**: English, imperative mood ("Add", "Fix", not "Added", "Fixes"), starts with a capital letter, no trailing period, the whole title at most 100 characters. Say what changes for the user or the code, not how you got there.

One PR, one topic. If the title needs "and" to cover two unrelated changes, split the PR.

## Commit messages

Commits on a branch follow the same title rule. The body is optional, in English, wrapped at 72 columns, and explains **why**:

```text
[Fix] recorder: Align track end with duration on stop

The last buffer of each track was written after `duration` was
computed, so short recordings sometimes failed the length check.
Trim every track to `duration` before closing the files.

Fixes #128
Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>
```

- Reference issues with `Fixes #N` / `Refs #N` in the body, not the title.
- **AI-assisted changes are disclosed**: say so in the PR description and add a `Co-Authored-By:` trailer naming the tool.
- Never commit secrets, API keys, `models/`, `data/` or `bench/results/raw/`.

## Pull request description

The template (`.github/pull_request_template.md`) has four sections and a checklist:

- **Motivation**: why the change is needed; link the issue.
- **Modifications**: what changed, as a short list.
- **Results**: test output, `bench/` numbers (metrics only), screenshots for UI changes in light and dark.
- **Known limitations**: what is not covered or still risky.

## Project rules

The full rules are in [CLAUDE.md](CLAUDE.md). The ones contributors hit most:

- To change a design decision, update [ARCHITECTURE.md](ARCHITECTURE.md) first. Do not change or add a registered ASR model without a new benchmark (`bench/`).
- User-facing text follows [WORDS.md](WORDS.md) and goes through `t()` with an English entry in `app/src/en/*.ts`.
- Display text is read with `store.seg_text(s)`. The original `text` is never changed.
- Do not commit `models/`, `data/`, `bench/results/raw/` or API keys. AI Hub data and its transcripts must not be redistributed or sent to a remote LLM.
- No copyleft dependencies (GPL, LGPL, AGPL). `scripts/check_licenses.py` checks Python, npm and Rust.
- Report security issues privately as described in [SECURITY.md](SECURITY.md), not in a public issue.
