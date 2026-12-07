"""scripts/check_pr_title.sh: the PR title rule in CONTRIBUTING.md."""

import subprocess
from pathlib import Path

import pytest

SCRIPT = Path(__file__).resolve().parents[1] / "scripts" / "check_pr_title.sh"


def ok(title: str) -> bool:
    return subprocess.run(["bash", str(SCRIPT), title], capture_output=True).returncode == 0


@pytest.mark.parametrize(
    "title",
    [
        "[Fix] recorder: Align track end with duration on stop",
        "[Feat] [Windows] asr: Add Qwen3-ASR and Silero VAD ONNX adapters",
        "[Refactor] core/index: Move FTS sync into tractus-index",
        "[CI] deps: Bump the actions group with 2 updates",
        "[Doc] repo: Add CONTRIBUTING.md (#155)",
        "[Release] v0.7.0",
        'Revert "[Fix] app: Open the Dock menu on click"',
    ],
)
def test_accepts(title):
    assert ok(title)


@pytest.mark.parametrize(
    "title",
    [
        "fix: align track end",  # old conventional form
        "[Fix] Align track end",  # no scope
        "[Bugfix] recorder: Align track end",  # unknown type
        "[Fix] Recorder: Align track end",  # scope must be lowercase
        "[Fix] recorder: align track end",  # summary starts lowercase
        "[Fix] recorder: Align track end.",  # trailing period
        "[Release] 0.7.0",
        "[Fix] recorder: " + "A" * 100,
        "",
    ],
)
def test_rejects(title):
    assert not ok(title)


def test_rejects_korean():
    assert not ok("[Fix] recorder: 녹음 끝 맞추기")
    assert not ok("[Fix] recorder: Align 녹음 end")
