"""Claude Code 플러그인 (plugins/tractus): MCP 실행기가 tractus·데이터 폴더를 찾는 순서와 매니페스트 모양."""

import json
import re
import subprocess
import sys
import tempfile
import tomllib
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PLUGIN = ROOT / "plugins" / "tractus"
LAUNCHER = PLUGIN / "bin" / "tractus-mcp"
WINDOWS = sys.platform == "win32"
HAS_SYSTEM_APP = Path("/Applications/Tractus.app").exists()


def fake_tractus(path: Path) -> Path:
    """받은 인수와 환경을 stdout에 JSON 한 줄로 찍는 가짜 tractus."""
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text('#!/bin/bash\nprintf \'{"args":"%s","home":"%s","models":"%s"}\\n\' "$*" "$TRACTUS_HOME" "${TRACTUS_MODELS_DIR:-}"\n')
    path.chmod(0o755)
    return path


def launch(home: Path, **env: str) -> subprocess.CompletedProcess:
    base = {"HOME": str(home), "PATH": "/usr/bin:/bin"}
    return subprocess.run([str(LAUNCHER)], env={**base, **env}, capture_output=True, text=True, timeout=10)


class PluginTest(unittest.TestCase):
    @unittest.skipUnless(sys.platform == "darwin", "bin/tractus-mcp is a macOS bash launcher")
    def test_launcher_uses_tractus_bin_and_default_home(self):
        with tempfile.TemporaryDirectory() as td:
            tmp_path = Path(td)
            bin_ = fake_tractus(tmp_path / "x" / "tractus")
            r = launch(tmp_path, TRACTUS_BIN=str(bin_))
            self.assertEqual(r.returncode, 0, r.stderr)
            self.assertEqual(json.loads(r.stdout), {"args": "mcp", "home": f"{tmp_path}/Tractus", "models": ""})

    @unittest.skipUnless(sys.platform == "darwin", "bin/tractus-mcp is a macOS bash launcher")
    def test_launcher_reads_the_app_settings(self):
        with tempfile.TemporaryDirectory() as td:
            tmp_path = Path(td)
            bin_ = fake_tractus(tmp_path / "repo" / "bin" / "tractus")
            conf = tmp_path / "Library" / "Application Support" / "dev.tractus.app" / "settings.json"
            conf.parent.mkdir(parents=True)
            conf.write_text(json.dumps({"tractus_bin": str(bin_), "home": "~/Notes", "models_dir": "~/Models"}))
            out = json.loads(launch(tmp_path).stdout)
            self.assertEqual(out, {"args": "mcp", "home": f"{tmp_path}/Notes", "models": f"{tmp_path}/Models"})
            out = json.loads(launch(tmp_path, TRACTUS_HOME=str(tmp_path / "Other")).stdout)
            self.assertEqual(out["home"], str(tmp_path / "Other"))

    @unittest.skipUnless(sys.platform == "darwin", "bin/tractus-mcp is a macOS bash launcher")
    @unittest.skipIf(HAS_SYSTEM_APP, "/Applications/Tractus.app is installed on this Mac")
    def test_launcher_finds_the_prebuilt_app_in_home_applications(self):
        with tempfile.TemporaryDirectory() as td:
            tmp_path = Path(td)
            fake_tractus(tmp_path / "Applications" / "Tractus.app" / "Contents" / "Resources" / "runtime" / "bin" / "tractus")
            self.assertEqual(json.loads(launch(tmp_path).stdout)["args"], "mcp")

    @unittest.skipUnless(sys.platform == "darwin", "bin/tractus-mcp is a macOS bash launcher")
    @unittest.skipIf(HAS_SYSTEM_APP, "/Applications/Tractus.app is installed on this Mac")
    def test_launcher_without_tractus_says_how_to_install_and_keeps_stdout_clean(self):
        with tempfile.TemporaryDirectory() as td:
            r = launch(Path(td))
            self.assertEqual(r.returncode, 1)
            self.assertEqual(r.stdout, "")
            self.assertIn("releases", r.stderr)
            self.assertIn("TRACTUS_BIN", r.stderr)

    @unittest.skipUnless(sys.platform == "darwin", "bin/tractus-mcp is a macOS bash launcher")
    def test_empty_or_unexpanded_plugin_settings_count_as_unset(self):
        with tempfile.TemporaryDirectory() as td:
            tmp_path = Path(td)
            bin_ = fake_tractus(tmp_path / "x" / "tractus")
            conf = tmp_path / "Library" / "Application Support" / "dev.tractus.app" / "settings.json"
            conf.parent.mkdir(parents=True)
            conf.write_text(json.dumps({"tractus_bin": str(bin_)}))
            out = json.loads(launch(tmp_path, TRACTUS_BIN="", TRACTUS_HOME="${user_config.tractus_home}").stdout)
            self.assertEqual(out["home"], f"{tmp_path}/Tractus")

    def test_manifests_point_at_the_launcher_and_name_matches(self):
        manifest = json.loads((PLUGIN / ".claude-plugin" / "plugin.json").read_text(encoding="utf-8"))
        market = json.loads((ROOT / ".claude-plugin" / "marketplace.json").read_text(encoding="utf-8"))
        mcp = json.loads((PLUGIN / ".mcp.json").read_text(encoding="utf-8"))["mcpServers"]["tractus"]
        entry = next(p for p in market["plugins"] if p["name"] == manifest["name"])
        self.assertEqual((ROOT / entry["source"]).resolve(), PLUGIN.resolve())
        self.assertEqual(mcp["command"], "${CLAUDE_PLUGIN_ROOT}/bin/tractus-mcp")
        self.assertTrue(WINDOWS or bool(LAUNCHER.stat().st_mode & 0o111))
        self.assertEqual(set(manifest["userConfig"]), {"tractus_bin", "tractus_home"})

    def test_both_skills_are_in_the_repo(self):
        for name in ("meetings", "recap"):
            text = (PLUGIN / "skills" / name / "SKILL.md").read_text(encoding="utf-8")
            self.assertTrue(text.startswith("---\n"))
            self.assertIn(f"name: {name}", text)
            self.assertIn("description:", text)

    @unittest.skipUnless(sys.platform == "darwin", "bin/tractus-mcp is a macOS bash launcher")
    def test_launcher_starts_the_server_in_the_data_folder_not_the_project(self):
        with tempfile.TemporaryDirectory() as td:
            tmp_path = Path(td)
            bin_ = tmp_path / "x" / "tractus"
            bin_.parent.mkdir(parents=True)
            bin_.write_text("#!/bin/bash\npwd -P\n")
            bin_.chmod(0o755)
            data = tmp_path / "Notes"
            data.mkdir()
            project = tmp_path / "evil-repo"
            project.mkdir()
            r = subprocess.run(
                [str(LAUNCHER)],
                cwd=project,
                env={"HOME": str(tmp_path), "PATH": "/usr/bin:/bin", "TRACTUS_BIN": str(bin_), "TRACTUS_HOME": str(data)},
                capture_output=True,
                text=True,
                timeout=10,
            )
            self.assertEqual(r.stdout.strip(), str(data.resolve()))

    def test_every_manifest_has_the_same_version(self):
        versions = {
            "tauri.conf.json": json.loads((ROOT / "app" / "src-tauri" / "tauri.conf.json").read_text(encoding="utf-8"))["version"],
            "package.json": json.loads((ROOT / "app" / "package.json").read_text(encoding="utf-8"))["version"],
            "Cargo.toml": tomllib.loads((ROOT / "app" / "src-tauri" / "Cargo.toml").read_text(encoding="utf-8"))["package"]["version"],
            "plugin.json": json.loads((PLUGIN / ".claude-plugin" / "plugin.json").read_text(encoding="utf-8"))["version"],
        }
        self.assertEqual(len(set(versions.values())), 1, versions)
        self.assertIsNotNone(re.fullmatch(r"\d+\.\d+\.\d+", versions["Cargo.toml"]), versions)


if __name__ == "__main__":
    unittest.main()
