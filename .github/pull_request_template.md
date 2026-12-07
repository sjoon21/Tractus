<!--
Title: [Type] scope: Summary  — e.g. [Fix] recorder: Align track end with duration on stop
Types: Feat Fix Perf Refactor Doc Test CI Chore Revert, or [Release] vX.Y.Z. Optional [macOS]/[Windows] after the type.
English only. The title becomes the squash commit subject. See CONTRIBUTING.md.
-->

## Motivation

<!-- Why this change? Link the issue: Fixes #123 -->

## Modifications

-

## Results

<!-- Test output, bench/ numbers (metrics only), screenshots for UI changes (light + dark). -->

## Known limitations

-

## Checklist

- [ ] Tests pass: `uv run pytest` / `cargo test --locked --workspace` / `cd app && pnpm test && pnpm build` / `swift test` (CI runs the same)
- [ ] User-facing text changed → `scripts/check_words.sh` prints nothing (WORDS.md §5), English added to `app/src/en/*.ts`
- [ ] New dependency → `uv run python scripts/check_licenses.py` (no copyleft)
- [ ] UI changed → checked `/preview.html` in light and dark at widths 900 · 1280 · 1600
- [ ] Prompt or schema changed → `uv run pytest -m llm` (synthetic meetings only; not run in CI)
- [ ] Model, VAD, diarization, search or live thresholds changed → the matching `bench/` run from CLAUDE.md, numbers above
- [ ] AI-assisted → disclosed here and `Co-Authored-By:` trailer on commits
