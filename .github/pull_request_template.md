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

<!-- Test output, performance metrics if relevant, screenshots for UI changes (light + dark). -->

## Known limitations

-

## Checklist

- [ ] Tests pass: `cargo test --locked --workspace` / `python3 -m unittest discover -s tests -v` / `cd app && pnpm test && pnpm build` / `swift test` (CI runs the same)
- [ ] User-facing text changed → `scripts/check_words.sh` prints nothing (WORDS.md §5), English added to `app/src/en/*.ts`
- [ ] New dependency → `python3 scripts/check_licenses.py` (no copyleft)
- [ ] UI changed → checked `/preview.html` in light and dark at widths 900 · 1280 · 1600
- [ ] AI-assisted → disclosed here and `Co-Authored-By:` trailer on commits
