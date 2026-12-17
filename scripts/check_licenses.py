import argparse
import json
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
COPYLEFT = re.compile(r"\b(A|L)?GPL|GNU (Affero |Lesser |Library )?General Public", re.IGNORECASE)
ALLOW: dict[str, str] = {}


def bad(expr: str) -> bool:
    alts = [a for a in re.split(r"\s+OR\s+|\s*/\s*|\s*\|\|\s*", expr.strip("() "), flags=re.IGNORECASE) if a.strip()]
    return bool(alts) and all(COPYLEFT.search(a) for a in alts)


def npm_pkgs() -> list[tuple[str, str]]:
    raw = subprocess.run(["pnpm", "licenses", "list", "--prod", "--json"], cwd=ROOT / "app", check=True, capture_output=True, text=True).stdout
    return [(p["name"], lic) for lic, pkgs in json.loads(raw).items() for p in pkgs]


def cargo_pkgs() -> list[tuple[str, str]]:
    out = []
    for crate in (ROOT / "app" / "src-tauri", ROOT / "recorder" / "win"):
        raw = subprocess.run(["cargo", "metadata", "--format-version", "1", "--locked"], cwd=crate, check=True, capture_output=True, text=True).stdout
        out += [(p["name"], p.get("license") or "") for p in json.loads(raw)["packages"] if p.get("source")]
    return out


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--only", choices=["npm", "cargo"])
    a = ap.parse_args()
    sources = {"npm": npm_pkgs, "cargo": cargo_pkgs}
    problems = []
    for key, fn in sources.items():
        if a.only and a.only != key:
            continue
        pkgs = fn()
        found = sorted({(n, lic) for n, lic in pkgs if bad(lic) and n not in ALLOW})
        problems += [f"{key}: {n} ({lic})" for n, lic in found]
        print(f"{key}: 패키지 {len(pkgs)}개 확인, copyleft {len(found)}개")
    for p in problems:
        print(f"  ✗ {p}", file=sys.stderr)
    return 1 if problems else 0


if __name__ == "__main__":
    assert bad("GPL-3.0") and bad("LGPL-2.1-or-later") and bad("GNU General Public License v3 (GPLv3)") and bad("AGPL-3.0")
    assert not bad("MIT OR GPL-2.0") and not bad("MPL-2.0") and not bad("MIT") and not bad("") and not bad("Apache-2.0 / LGPL-2.1")
    sys.exit(main())
