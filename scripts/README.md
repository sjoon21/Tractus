# 스크립트

저장소 루트에서 실행한다. 인수가 있는 설치·배포 스크립트는 `--help`로 사용법을 볼 수 있다.

| 스크립트 | 하는 일 | 사용 |
| --- | --- | --- |
| `bootstrap.sh` | 개발 도구를 확인하고 빠진 것을 설치한다 | `scripts/bootstrap.sh [--check]` |
| `install.sh` | 코어·녹음 프로그램·앱을 이 저장소에서 빌드해 설치한다 | `scripts/install.sh [--check]` |
| `update.sh` | 최신 코드를 받아 다시 설치한다 | `scripts/update.sh` |
| `clean.sh` | 다시 만들 수 있는 빌드 산출물만 지운다 | `scripts/clean.sh [--all]` |
| `build_app_bundle.sh` | macOS `Tractus.app`을 만든다 | `scripts/build_app_bundle.sh --out <폴더>` |
| `check_bundle.sh` | 만든 앱을 저장소 밖, 빈 환경에서 점검한다 | `scripts/check_bundle.sh <Tractus.app> <빈 폴더>` |
| `make_dmg.sh` | 앱을 설치 디스크 이미지로 묶는다 | `scripts/make_dmg.sh --help` |
| `release.sh` | 앱·업데이트 묶음·서명·DMG를 만든다. `--publish`를 줄 때만 올린다 | `scripts/release.sh --dry-run` |
| `build_windows_bundle.sh` | Windows 설치본을 만든다 (Windows Git Bash) | `.github/workflows/windows-bundle.yml` |
| `build_ffmpeg_windows.sh` | Windows용 LGPL `ffmpeg.exe`를 만든다 (Linux) | [Windows 문서](../docs/windows/README.md) |
| `site.sh` | 소개 사이트를 한 폴더에 모은다 | `scripts/site.sh _site` 뒤 `python3 -m http.server -d _site 8080` |
| `releases_page.py` | `docs/releases/`를 사이트 페이지로 바꾼다 | `site.sh`와 `release.sh`가 부른다 |
| `make_tray_icons.py` | 메뉴 막대 아이콘을 만든다 | `python3 scripts/make_tray_icons.py` |
| `screenshots/make_shots.sh` | README 스크린샷을 찍는다 | `scripts/screenshots/make_shots.sh [--lang en]` |
| `demo/make_demo.sh` | README 데모 GIF를 만든다 | `scripts/demo/make_demo.sh [--lang en]` |
| `e2e/smoke.sh` | 미리보기 화면을 눌러 보고 오류를 찾는다 | `scripts/e2e/smoke.sh [스크린샷 폴더]` |
| `check_comments.mjs` | 허용하지 않는 주석을 찾는다. `--fix`는 지운다 | `node scripts/check_comments.mjs [--fix] [경로]` |
| `check_words.sh` | 화면 금지어를 찾는다 | `scripts/check_words.sh` |
| `check_licenses.py` | copyleft 의존성을 찾는다 | `python3 scripts/check_licenses.py --only npm` |
| `check_pr_title.sh` | PR 제목 형식을 확인한다 | `scripts/check_pr_title.sh "<제목>"` |
| `../recorder/scripts/aec_test.sh` | 스피커로 튼 소리를 에코 제거가 지우는지 잰다. 실행 중에는 말하지 않는다 | `bash recorder/scripts/aec_test.sh` |

- 스크린샷·데모·e2e는 Google Chrome과 미리보기 서버(`pnpm --dir app dev`)가 필요하다. `playwright-core`는 임시 폴더에 받는다.
- 릴리스 서명 키는 `~/.tauri/tractus.key` 또는 `TAURI_SIGNING_PRIVATE_KEY`에서 읽고 화면에 찍지 않는다.
