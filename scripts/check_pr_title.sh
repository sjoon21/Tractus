#!/usr/bin/env bash
# Checks a PR title (= the squash commit subject) against CONTRIBUTING.md "Commit and PR titles".
# Usage: scripts/check_pr_title.sh "<title>"   (exit 0 = ok, 1 = rejected with a reason on stderr)
set -euo pipefail

title=${1-}
types='Feat|Fix|Perf|Refactor|Doc|Test|CI|Chore|Revert'
platforms='macOS|Windows'

fail() {
  echo "PR title rejected: $1" >&2
  echo "  got:      $title" >&2
  echo "  expected: [Type] scope: Summary   e.g. [Fix] recorder: Align track end with duration on stop" >&2
  echo "            [Type] [Platform] scope: Summary, [Release] vX.Y.Z, or Revert \"<original title>\"" >&2
  echo "  see CONTRIBUTING.md#commit-and-pr-titles" >&2
  exit 1
}

if perl -CA -e 'exit($ARGV[0] =~ /\p{Hangul}/ ? 0 : 1)' "$title"; then
  fail "write titles in English"
fi

[[ $title =~ ^Revert\ \".+\"$ ]] && exit 0
[[ $title =~ ^\[Release\]\ v[0-9]+\.[0-9]+\.[0-9]+$ ]] && exit 0

re="^\[($types)\] (\[($platforms)\] )?[a-z0-9][a-z0-9_-]*(/[a-z0-9_-]+)*: [A-Z0-9\`\"]"
[[ $title =~ $re ]] || fail "format"
[[ $title == *. ]] && fail "no trailing period"
(( ${#title} <= 100 )) || fail "longer than 100 characters"
exit 0
