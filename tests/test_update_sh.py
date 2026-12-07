"""scripts/update.sh의 git 논리를 임시 저장소(로컬 bare 원격)로 확인한다."""

import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().parent.parent / "scripts" / "update.sh"
STUB_INSTALL = '#!/usr/bin/env bash\necho "$@" >> "$(dirname "$0")/../install.calls"\n'


def git(cwd: Path, *args: str) -> str:
    env = {
        "GIT_AUTHOR_NAME": "t",
        "GIT_AUTHOR_EMAIL": "t@t",
        "GIT_COMMITTER_NAME": "t",
        "GIT_COMMITTER_EMAIL": "t@t",
        "PATH": "/usr/bin:/bin:/usr/local/bin:/opt/homebrew/bin",
    }
    return subprocess.run(["git", *args], cwd=cwd, env=env, check=True, capture_output=True, text=True).stdout


def commit(repo: Path, name: str, text: str = "x") -> None:
    (repo / name).write_text(text)
    git(repo, "add", "-A")
    git(repo, "commit", "-qm", f"change {name}")


def make_repos(tmp_path: Path) -> tuple[Path, Path]:
    """(user, dev): 같은 원격을 쓰는 두 복제본. user는 update.sh가 든 저장소다."""
    git(tmp_path, "init", "-q", "--bare", "-b", "main", "remote.git")
    dev = tmp_path / "dev"
    git(tmp_path, "clone", "-q", "remote.git", "dev")
    (dev / "scripts").mkdir()
    shutil.copy(SCRIPT, dev / "scripts/update.sh")
    (dev / "scripts/install.sh").write_text(STUB_INSTALL)
    (dev / "scripts/install.sh").chmod(0o755)
    (dev / ".gitignore").write_text("install.calls\n")
    git(dev, "add", "-A")
    git(dev, "update-index", "--chmod=+x", "scripts/update.sh", "scripts/install.sh")
    git(dev, "commit", "-qm", "init")
    git(dev, "push", "-q", "origin", "main")
    git(tmp_path, "clone", "-q", "remote.git", "user")
    return tmp_path / "user", dev


def update(user: Path, *args: str) -> subprocess.CompletedProcess:
    return subprocess.run(["bash", str(user / "scripts/update.sh"), *args], capture_output=True, text=True)


def push_two(dev: Path) -> None:
    commit(dev, "a.txt")
    commit(dev, "b.txt")
    git(dev, "push", "-q", "origin", "main")


@unittest.skipUnless(sys.platform == "darwin", "scripts/update.sh is macOS-only")
class UpdateShTest(unittest.TestCase):
    def test_up_to_date_does_nothing_and_check_only_fetches(self):
        with tempfile.TemporaryDirectory() as td:
            user, dev = make_repos(Path(td))
            r = update(user)
            self.assertEqual(r.returncode, 0)
            self.assertIn("이미 최신", r.stdout)
            self.assertFalse((user / "install.calls").exists())
            push_two(dev)
            head = git(user, "rev-parse", "HEAD")
            r = update(user, "--check")
            self.assertEqual(r.returncode, 0)
            self.assertIn("받을 커밋 2개", r.stdout)
            self.assertIn("change a.txt", r.stdout)
            self.assertIn("change b.txt", r.stdout)
            self.assertEqual(git(user, "rev-parse", "HEAD"), head)
            self.assertFalse((user / "install.calls").exists())

    def test_update_pulls_shows_log_passes_args_to_install_and_is_idempotent(self):
        with tempfile.TemporaryDirectory() as td:
            user, dev = make_repos(Path(td))
            push_two(dev)
            r = update(user, "--models", "lite", "--with-fluid")
            self.assertEqual(r.returncode, 0)
            self.assertIn("change a.txt", r.stdout)
            self.assertTrue((user / "a.txt").exists())
            self.assertEqual((user / "install.calls").read_text(encoding="utf-8").strip(), "--models lite --with-fluid")
            self.assertEqual(git(user, "rev-parse", "HEAD"), git(dev, "rev-parse", "HEAD"))
            again = update(user)
            self.assertEqual(again.returncode, 0)
            self.assertIn("이미 최신", again.stdout)
            self.assertEqual((user / "install.calls").read_text().count("\n"), 1)

    def test_refuses_without_touching_anything(self):
        for breakage in ("dirty", "no_upstream", "detached", "diverged"):
            with self.subTest(breakage=breakage), tempfile.TemporaryDirectory() as td:
                user, dev = make_repos(Path(td))
                push_two(dev)
                head = git(user, "rev-parse", "HEAD")
                if breakage == "dirty":
                    (user / "scripts/install.sh").write_text(STUB_INSTALL + "# edit\n")
                elif breakage == "no_upstream":
                    git(user, "branch", "--unset-upstream")
                elif breakage == "detached":
                    git(user, "checkout", "-q", "--detach")
                else:
                    commit(user, "mine.txt")
                    head = git(user, "rev-parse", "HEAD")
                r = update(user)
                self.assertEqual(r.returncode, 1)
                self.assertTrue(r.stderr.strip())
                self.assertFalse((user / "install.calls").exists())
                self.assertEqual(git(user, "rev-parse", "HEAD"), head)
                self.assertFalse((user / "a.txt").exists())

    def test_untracked_files_do_not_block(self):
        with tempfile.TemporaryDirectory() as td:
            user, dev = make_repos(Path(td))
            (user / "notes.tmp").write_text("scratch")
            push_two(dev)
            self.assertEqual(update(user).returncode, 0)
            self.assertTrue((user / "a.txt").exists())


if __name__ == "__main__":
    unittest.main()
