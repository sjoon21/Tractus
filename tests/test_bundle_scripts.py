"""scripts/build_app_bundle.sh·make_dmg.sh의 인수 처리와 DMG 포장을 아주 작은 가짜 앱으로 확인한다."""

import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPTS = Path(__file__).resolve().parent.parent / "scripts"


def run(script: str, *args: str) -> subprocess.CompletedProcess:
    return subprocess.run([str(SCRIPTS / script), *args], capture_output=True, text=True)


@unittest.skipUnless(sys.platform == "darwin", "hdiutil and codesign are macOS-only")
class BundleScriptsTest(unittest.TestCase):
    def test_scripts_reject_unknown_options_and_print_usage(self):
        for script in ("build_app_bundle.sh", "make_dmg.sh"):
            self.assertEqual(run(script, "--help").returncode, 0)
            bad = run(script, "--nope")
            self.assertEqual(bad.returncode, 2)
            self.assertIn("사용법", bad.stderr)

    def test_make_dmg_refuses_a_folder_that_is_not_an_app(self):
        with tempfile.TemporaryDirectory() as td:
            tmp_path = Path(td)
            r = run("make_dmg.sh", str(tmp_path), "--out", str(tmp_path / "out"))
            self.assertEqual(r.returncode, 1)
            self.assertIn("Tractus.app 이 아닙니다", r.stderr)

    def test_make_dmg_packs_a_signed_app_and_names_the_file_by_version(self):
        with tempfile.TemporaryDirectory() as td:
            tmp_path = Path(td)
            app = tmp_path / "Tractus.app"
            (app / "Contents/MacOS").mkdir(parents=True)
            shutil.copy("/usr/bin/true", app / "Contents/MacOS/true")
            (app / "Contents/Info.plist").write_text(
                '<?xml version="1.0"?><plist version="1.0"><dict><key>CFBundleExecutable</key><string>true</string>'
                "<key>CFBundleIdentifier</key><string>dev.tractus.test</string></dict></plist>"
            )
            subprocess.run(["codesign", "--force", "--sign", "-", str(app)], check=True, capture_output=True)
            r = run("make_dmg.sh", str(app), "--version", "9.9", "--out", str(tmp_path / "out"))
            self.assertEqual(r.returncode, 0, r.stderr)
            self.assertGreater((tmp_path / "out" / "Tractus-9.9-arm64.dmg").stat().st_size, 0)
            # 서명이 깨진 앱은 포장하지 않는다
            (app / "Contents/Info.plist").write_text("changed")
            self.assertEqual(run("make_dmg.sh", str(app), "--out", str(tmp_path / "out2")).returncode, 1)


if __name__ == "__main__":
    unittest.main()
