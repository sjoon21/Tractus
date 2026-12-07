"""Every GitHub Action in .github/workflows is pinned to a full commit SHA, with its version in a comment.

A tag like `@v7` can be moved to other code by whoever controls the action; a SHA cannot.
Dependabot (`github-actions`) still updates pinned SHAs and the version comment.
"""

import re
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
USES = re.compile(r"^\s*-?\s*uses:\s*(\S+)(.*)$")
PINNED = re.compile(r"^[\w.-]+/[\w./-]+@[0-9a-f]{40}$")


def unpinned(text: str) -> list[str]:
    bad = []
    for line in text.splitlines():
        m = USES.match(line)
        if not m or m.group(1).startswith("./"):
            continue
        if not PINNED.match(m.group(1)) or not m.group(2).strip().startswith("#"):
            bad.append(line.strip())
    return bad


class ActionsPinnedTest(unittest.TestCase):
    def test_rule(self):
        self.assertEqual(unpinned("- uses: actions/checkout@" + "a" * 40 + " # v7.0.1"), [])
        self.assertEqual(len(unpinned("- uses: actions/checkout@v7")), 1)
        self.assertEqual(len(unpinned("- uses: actions/checkout@" + "a" * 40)), 1)  # no version comment
        self.assertEqual(unpinned("- uses: ./.github/actions/local"), [])

    def test_workflows_pin_every_action(self):
        bad = {}
        for f in sorted((ROOT / ".github/workflows").glob("*.yml")):
            if found := unpinned(f.read_text(encoding="utf-8")):
                bad[f.name] = found
        self.assertEqual(bad, {}, "pin each action to a commit SHA with `# vX.Y.Z` after it")


if __name__ == "__main__":
    unittest.main()
