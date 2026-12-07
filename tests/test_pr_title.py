"""scripts/check_pr_title.sh: the PR title rule in CONTRIBUTING.md."""

import subprocess
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().parents[1] / "scripts" / "check_pr_title.sh"


def ok(title: str) -> bool:
    return subprocess.run(["bash", str(SCRIPT), title], capture_output=True).returncode == 0


class PrTitleTest(unittest.TestCase):
    def test_accepts(self):
        valid = [
            "[Fix] recorder: Align track end with duration on stop",
            "[Feat] [Windows] asr: Add Qwen3-ASR and Silero VAD ONNX adapters",
            "[Refactor] core/index: Move FTS sync into tractus-index",
            "[CI] deps: Bump the actions group with 2 updates",
            "[Doc] repo: Add CONTRIBUTING.md (#155)",
            "[Release] v0.7.0",
            'Revert "[Fix] app: Open the Dock menu on click"',
        ]
        for title in valid:
            with self.subTest(title=title):
                self.assertTrue(ok(title))

    def test_rejects(self):
        invalid = [
            "fix: align track end",  # old conventional form
            "[Fix] Align track end",  # no scope
            "[Bugfix] recorder: Align track end",  # unknown type
            "[Fix] Recorder: Align track end",  # scope must be lowercase
            "[Fix] recorder: align track end",  # summary starts lowercase
            "[Fix] recorder: Align track end.",  # trailing period
            "[Release] 0.7.0",
            "[Fix] recorder: " + "A" * 100,
            "",
        ]
        for title in invalid:
            with self.subTest(title=title):
                self.assertFalse(ok(title))

    def test_rejects_korean(self):
        self.assertFalse(ok("[Fix] recorder: 녹음 끝 맞추기"))
        self.assertFalse(ok("[Fix] recorder: Align 녹음 end"))


if __name__ == "__main__":
    unittest.main()
