# 설치 안내

**한국어** · [English](en/setup.md)

Tractus는 **macOS(Apple Silicon)**와 **Windows(x64)**용 설치 파일([GitHub 릴리스](https://github.com/sjoon21/Tractus/releases))로 바로 설치하거나, 저장소를 내려받아 소스에서 직접 빌드할 수 있습니다. Python 런타임은 포함하지 않는 순수 Rust 구조입니다.

- **미리 만든 앱 설치:** macOS(`.dmg`)는 [§10](#10-미리-만든-앱-받기), Windows(`.exe`)는 [§11](#11-windows-미리보기)을 봅니다.
- **macOS 소스 빌드:** `scripts/bootstrap.sh`로 도구(`rust`·`mlx`·`mlx-c`·`node`·`pnpm`·`ffmpeg`)를 준비하고 `scripts/install.sh`로 빌드합니다. `sudo`나 인터넷 원격 스크립트는 쓰지 않습니다.
- **요구 사양:**
  - macOS: Apple Silicon(M1+), macOS 14.4+, 디스크 여유 15GB, 메모리 16GB 권장(8GB는 저사양 구성 사용 가능)
  - Windows: Windows 10/11 x64, 디스크 여유 8GB+, 메모리 16GB 권장 ([§11](#11-windows-미리보기))

## 1. 빠른 설치 (macOS 소스 빌드)

```bash
git clone https://github.com/sjoon21/Tractus.git && cd Tractus
scripts/bootstrap.sh      # Homebrew로 빠진 빌드 도구 설치 (Brewfile 기준)
scripts/install.sh        # 순수 Rust CLI·녹음 프로그램·Tauri 앱 빌드
```

| 명령 | 하는 일 | 참고 |
| --- | --- | --- |
| `scripts/bootstrap.sh` | Xcode 명령줄 도구와 Homebrew를 확인하고 [Brewfile](../Brewfile)(`rust`·`mlx`·`mlx-c`·`node`·`pnpm`·`ffmpeg`) 중 빠진 도구만 설치한 뒤 `install.sh --check` 실행 | 도구가 이미 있으면 몇 초 소요 |
| `scripts/install.sh` | `cargo build --release --locked -p tractus-cli` → `swift build` → `pnpm install` → `pnpm tauri build` 순으로 실행하고 `tractus doctor` 요약 출력 | `--models standard --copy-app` 등 옵션 지원 |
| 모델 받기 | 앱 첫 실행의 **시작 점검** 또는 `tractus models download --preset standard` ([§2](#2-앱을-처음-열었을-때)) | 회선 속도에 따라 수 분 소요 |

- **터미널 재시작:** `bootstrap.sh`로 설치한 도구는 같은 터미널에서 바로 쓸 수 있습니다. 단, Xcode 명령줄 도구(`xcode-select --install`)나 Homebrew를 이번에 처음 설치했다면 안내에 따라 `brew shellenv` 반영 후 새 터미널에서 다시 실행하세요.
- **자주 쓰는 옵션:**
  - `scripts/bootstrap.sh --check` / `scripts/install.sh --check` — 상태만 확인
  - `scripts/bootstrap.sh --yes --with-install` — 묻지 않고 도구 준비부터 빌드까지 한 번에 진행
  - `scripts/install.sh --models standard --copy-app` — 표준 모델 내려받기 + `~/Applications/Tractus.app` 복사
- 업데이트는 `scripts/update.sh`, 빌드 캐시 정리는 `scripts/clean.sh`를 씁니다 ([§7](#7-업데이트), [디스크 사용량](#디스크-사용량)).

> **설치 뒤 저장소 폴더를 옮기지 마세요.** 소스 빌드 앱은 저장소 안의 `app/src-tauri/target/release/tractus`와 `recorder/.build/release/tractus-rec` 경로를 기준으로 동작합니다. 폴더를 옮겼다면 새 위치에서 `scripts/install.sh`를 다시 실행하세요.

## 2. 앱을 처음 열었을 때

```bash
open app/src-tauri/target/release/bundle/macos/Tractus.app    # 또는 ~/Applications/Tractus.app
```

처음 열 때 "확인되지 않은 개발자" 경고가 뜨면 [§5](#5-권한)를 봅니다. 순서는 **시작 점검 → 모델 받기 → API 키(선택)**입니다. 앞의 둘만 마치면 녹음·변환·스마트 검색이 모두 동작합니다.

### 시작 점검

처음 실행하면 **시작 점검**이 자동으로 열립니다(설정·홈에서 다시 열 수 있습니다).

| 구역 | 확인 항목 |
| --- | --- |
| 시스템 | Apple Silicon · macOS 14.4+ (Windows는 x64 · Windows 10/11), 메모리, 디스크 여유 |
| 도구 | `ffmpeg`(macOS `brew install ffmpeg`, Windows 설치본 동봉), 녹음 프로그램, `tractus` 바이너리 |
| 모델 | 필수·권장·선택 모델 설치 상태와 프리셋 설치 버튼 |
| 권한 안내 | 마이크·시스템 오디오 (macOS 캘린더는 설정에서 연결 시에만 요청) |
| AI 요약·질문 | 등록된 AI 공급자 키 유무 |

터미널에서도 같은 점검을 실행할 수 있습니다.

```bash
tractus doctor            # 사람이 읽는 요약
tractus doctor --json     # JSON 출력
```

### 모델 받기

기본 모델 저장 위치는 macOS `~/Library/Application Support/dev.tractus.app/models`, Windows `%LOCALAPPDATA%\dev.tractus.app\models`입니다(예전 `~/Tractus/models`를 쓰던 환경은 그대로 유지). 앱의 `모델` 화면 `위치 바꾸기…`나 `tractus models move <폴더>`, `TRACTUS_MODELS_DIR`로 바꿀 수 있고, 쓰지 않는 구버전 폴더는 `사용하지 않는 폴더 정리` (`tractus models prune`)로 지웁니다.

```bash
tractus models list                          # 설치 상태 (--json 지원)
tractus models download --preset standard    # 표준 구성 한 번에 받기
tractus models download diarizer aligner     # ID 지정 다운로드
tractus models remove aligner                # 개별 삭제
```

받다가 끊겨도 같은 명령으로 이어서 받습니다.

#### 모델 안내표

**macOS (Apple Silicon · MLX)**

| ID | 이름 | 크기 | 수준 | 없으면 못 쓰는 기능 |
| --- | --- | --- | --- | --- |
| `vad` | 목소리 구간 감지 (`Silero VAD v6`) | 1.2MB | 필수 | 텍스트 변환, 실시간 변환 |
| `asr-std` | 표준 변환 엔진 (`Qwen3-ASR 1.7B 8-bit`) | 2.5GB | 필수 (엔진 중 하나) | 텍스트 변환 |
| `asr-lite` | 저사양 변환 엔진 (`Qwen3-ASR 0.6B 8-bit`) | 1.0GB | 필수 (엔진 중 하나) | 텍스트 변환, **실시간 변환 (표준 엔진이 있어도 따로 필요)** |
| `asr-ko-mix` | 한국어 특화 변환 엔진 (`BuzzASR Korean`) | 1.7GB | 필수 (엔진 중 하나) | 텍스트 변환 (Whisper 계열, 사전 미사용) |
| `asr-ko-univa` | 한국어 파인튜닝 변환 엔진 (`TeamUNIVA Qwen3-ASR 1.7B Korean`) | 2.5GB | 필수 (엔진 중 하나) | 텍스트 변환 (사전 사용) |
| `diarizer` | 참석자 구분 (`Nemotron 3 Diarization`) | 199MB | 권장 | 참석자 구분 (최대 8명) |
| `aligner` | 단어 싱크 (`Qwen3-ForcedAligner 0.6B`) | 1.3GB | 선택 | 단어 싱크, 재생 중 단어 하이라이트 |
| `embedding` | 스마트 검색 기본 (`KURE-v3 MLX 8-bit`) | 1.2GB | 선택 | 스마트 검색 (미설치 시 단어 일치 검색) |
| `embedding-qwen` | 스마트 검색 경량 (`Qwen3-Embedding 0.6B 8-bit`) | 649MB | 선택 | 경량/다국어 스마트 검색 전환 옵션 |
| `voices` | 참석자 목소리 (`3D-Speaker CAM++`) | 28MB | 선택 | 목소리 프로필 등록 및 이름 제안 |
| `fluid` | 9명 이상 참석자 구분 (`FluidAudio`) | 22MB + 헬퍼 | 선택 | 9명 이상 참석자 구분 (`--with-fluid` 빌드 필요) |

**Windows (x64 · ONNX Runtime)**

| ID | 이름 | 크기 | 수준 | 없으면 못 쓰는 기능 |
| --- | --- | --- | --- | --- |
| `vad` | 목소리 구간 감지 (`Silero VAD v6 ONNX`) | 1.3MB | 필수 | 텍스트 변환 |
| `asr-std` | 표준 변환 엔진 (`Qwen3-ASR 1.7B ONNX`) | 4.4GB | 필수 | 텍스트 변환 |
| `embedding` | 스마트 검색 (`KURE-v3 ONNX INT8`) | 1.5GB | 선택 | 스마트 검색 (미설치 시 단어 일치 검색) |

- **`필수 (엔진 중 하나)`**: macOS에서는 변환 엔진 넷 중 하나만 설치해도 텍스트 변환이 동작합니다. 실시간 텍스트 변환 미리보기에는 16GB 이상 메모리와 `asr-lite`(0.6B)가 필요합니다.
- **스마트 검색**: macOS와 Windows 모두 로컬 **`KURE-v3` (Matryoshka 1024차원)**를 기본으로 사용합니다. macOS에서는 `embedding-qwen`(`Qwen3-Embedding 0.6B`)을 받아 설정 › `스마트 검색 엔진`에서 전환할 수 있습니다.
- 모델 라이선스는 [NOTICE](../NOTICE)와 [모델과 라이선스](models.md)에 있습니다.

#### 구성 추천

| 구성 | macOS 포함 모델 및 크기 | Windows 포함 모델 및 크기 | 용도 |
| --- | --- | --- | --- |
| 표준 (`--preset standard`) | `vad` + `asr-std` + `diarizer` + `aligner` + `embedding` + `voices` (약 `5.2GB`) | `vad` + `asr-std` + `embedding` (약 `5.9GB`) | 메모리 16GB 이상 권장 표준 구성 |
| 저사양 (`--preset lite`) | `vad` + `asr-lite` + `diarizer` (약 `1.2GB`) | 미지원 (macOS 전용) | 메모리 8GB Mac 저사양 구성 |
| 필수만 (`--preset required`) | `vad` + 메모리별 기본 엔진 (`1.0~2.5GB`) | `vad` + `asr-std` (약 `4.4GB`) | 녹음·변환·요약 최소 구성 |
| 전부 (`--preset all`) | 위 모든 모델 (`fluid` 포함 시 약 `11.0GB`) | `standard`와 동일 (약 `5.9GB`) | 모든 내장 모델 받기 |

### API 키 넣기

요약, 노트 완성, 택트는 LLM API를 호출합니다(오디오는 보내지 않으며, 검색 임베딩도 로컬에서 처리합니다).

- **앱 설정:** 설정 › `AI 요약·질문`에서 공급자(Upstage·OpenAI·Claude·Gemini·직접 입력)를 고르고 키를 입력해 `연결 테스트`로 확인합니다. 로컬 `localhost` 주소(Ollama·vLLM 등)는 키 없이 씁니다.
- **터미널:** 저장소 루트 `.env.local`에 `UPSTAGE_API_KEY=...`처럼 넣고 `tractus llm test`로 확인합니다 ([AI 공급자와 키](ai-services.md#요약결정-사항할-일)).

API 키가 없어도 녹음, 텍스트 변환, 스마트 검색, 내보내기는 모두 동작합니다.

---

## 3. 요구 사항과 도구

| 항목 | macOS 최소 / 권장 | Windows 최소 / 권장 |
| --- | --- | --- |
| 칩 | Apple Silicon (M1+) / M1 Pro+ (Intel Mac 미지원) | x64 (`AMD64`) (Arm Windows 미지원) |
| OS | macOS 14.4 이상 | Windows 10 (2004+) / Windows 11 x64 |
| 메모리 | 8GB (`lite`) / 16GB 이상 | 8GB (경고) / 16GB 이상 권장 |
| 디스크 여유 | 소스 빌드 시 15GB+ / 앱 사용 시 8GB+ | 8GB+ (앱 + ONNX 모델 약 5.9GB + 노트) |

### 디스크 사용량

- 순수 Rust 릴리스 번들(v0.7.0+): `Tractus.app` **약 211MB**, 설치 `.dmg` **약 70MB** (Python 번들 제거).
- 개발 빌드 시 `app/src-tauri/Cargo.toml`의 `[profile.dev] debug = "line-tables-only"`로 `target` 크기를 줄이고, 필요 시 `scripts/clean.sh`로 빌드 산출물을 정리합니다 ([§4](#scriptscleansh)).

### macOS 소스 빌드 도구

`scripts/bootstrap.sh`가 [Brewfile](../Brewfile) 기준으로 빠진 도구를 설치합니다.

| 도구 | 용도 | 설치 | 필수 |
| --- | --- | --- | --- |
| Xcode 명령줄 도구 (Swift 5.10+) | 녹음 프로그램(`tractus-rec`) 빌드 | `xcode-select --install` | 필수 |
| Swift 6.2+ (Xcode 26) | 9명 이상 화자 헬퍼(`tractus-diar`) | Xcode 업데이트 | `--with-fluid`만 |
| Rust (`cargo`) | 순수 Rust 코어 및 Tauri 앱 빌드 | `brew install rust` (rustup 유지 가능) | 필수 |
| `mlx`, `mlx-c` | Apple Silicon Metal GPU 추론 (`tractus-mlx`) | `brew install mlx mlx-c` | 필수 |
| Node.js 22.12+ & `pnpm` | 프런트엔드 UI 빌드 | `brew install node pnpm` | 필수 |
| `ffmpeg` | 오디오 디코딩·가져오기 | `brew install ffmpeg` | 변환에 필수 |

---

## 4. 설치 스크립트 (macOS)

### `scripts/bootstrap.sh`

| 옵션 | 효과 |
| --- | --- |
| `--check` | 설치 없이 도구 및 `brew bundle check` 상태만 출력 |
| `--yes` | 확인 질문 없이 바로 설치 |
| `--with-install` | 준비 완료 후 `scripts/install.sh` 이어서 실행 |

### `scripts/install.sh`

여러 번 실행해도 안전하며 다음 4단계를 순서대로 실행합니다.

| 단계 | 명령 | 산출물 |
| --- | --- | --- |
| 1 | `cargo build --release --locked -p tractus-cli` | `app/src-tauri/target/release/tractus` |
| 2 | `swift build -c release` (`recorder/`) | `recorder/.build/release/tractus-rec` (`--with-fluid` 시 `tractus-diar` 포함) |
| 3 | `pnpm install --frozen-lockfile` | 앱 프런트엔드 의존성 |
| 4 | `pnpm tauri build --bundles app` | `app/src-tauri/target/release/bundle/macos/Tractus.app` |

- 옵션: `--with-fluid` (9명 이상 화자 헬퍼 빌드), `--models <required|standard|lite|all>`, `--copy-app` (`~/Applications/Tractus.app` 복사), `--check` (읽기 전용 사전 점검).

### `scripts/update.sh`

```bash
scripts/update.sh --check                  # 받을 커밋만 확인
scripts/update.sh [install.sh 옵션]        # git pull --ff-only → scripts/install.sh → 설치 점검
```

### `scripts/clean.sh`

빌드 산출물 용량을 확인한 뒤 지웁니다(모델 `models/`·데이터 `data/`·노트 `TRACTUS_HOME`·소스는 건드리지 않음).

| 옵션 | 효과 |
| --- | --- |
| (없음) | `app/src-tauri/target`, `recorder/.build`, `recorder/diar/.build` 삭제 |
| `--all` | `app/node_modules`까지 함께 삭제 |
| `--yes` / `--force` | 확인 생략 / 실행 중 프로세스가 있어도 삭제 |

---

## 5. 권한

(macOS 기준. Windows 마이크 권한은 `설정 › 개인정보 및 보안 › 마이크`에서 관리합니다.)

| 권한 | 요청 시점 | 거부 시 복구 |
| --- | --- | --- |
| 마이크 | 첫 녹음 시작 시 | 시스템 설정 › 개인정보 보호 및 보안 › 마이크에서 허용 |
| 시스템 오디오 | 화상/시스템 소리 녹음 시 | 시스템 설정 › 개인정보 보호 및 보안 › 화면 및 시스템 오디오 녹음에서 허용 |
| 캘린더 (선택) | 설정 › 캘린더 연결 버튼 클릭 시 | 시스템 설정 › 개인정보 보호 및 보안 › 캘린더에서 허용 |

### "확인되지 않은 개발자" 경고

릴리스 및 직접 빌드한 macOS 앱은 ad-hoc 서명이며 Apple 공증을 받지 않았습니다. 처음 실행 시 경고가 뜨면 다음 중 하나를 사용합니다.
- macOS 15+: 한 번 연 뒤 **시스템 설정 › 개인정보 보호 및 보안** › `그래도 열기`
- macOS 14: Finder에서 우클릭 › `열기`
- 터미널: `xattr -dr com.apple.quarantine /Applications/Tractus.app`

---

## 6. 폴더 안내

| 항목 | macOS 경로 | Windows 경로 |
| --- | --- | --- |
| 노트 (오디오·JSON·Markdown·요약) | `~/Tractus/meetings/` (`TRACTUS_HOME`) | `%USERPROFILE%\Tractus\meetings\` |
| 사전 · 목소리 프로필 | `~/Tractus/glossary.md`, `voices.json` | `%USERPROFILE%\Tractus\glossary.md` |
| 검색 색인 | `~/Tractus/.tractus/index.sqlite` | `%USERPROFILE%\Tractus\.tractus\index.sqlite` |
| AI 모델 | `~/Library/Application Support/dev.tractus.app/models/` (`TRACTUS_MODELS_DIR`) | `%LOCALAPPDATA%\dev.tractus.app\models\` |
| 앱 설정 · API 키 | `~/Library/Application Support/dev.tractus.app/` | `%APPDATA%\dev.tractus.app\` |

노트 폴더(`~/Tractus`)는 iCloud Drive·Dropbox·OneDrive·Google Drive나 Obsidian 볼트 안에 두지 않는 것을 권합니다(대용량 오디오 동기화 충돌 방지).

---

## 7. 업데이트

- **소스 빌드 (macOS):** 앱을 끄고 저장소에서 `scripts/update.sh`를 실행합니다 ([§4](#scriptsupdatesh)).
- **미리 만든 앱 (macOS `.dmg`):** 앱 안 `설정 › 업데이트`로 올립니다 ([§10](#데이터와-업데이트)).
- **`KURE-v3` 전환 버전(PR #163)으로 올릴 때:** 새 기본 검색 모델(`embedding`, macOS `1.2GB` / Windows `1.5GB`)을 내려받고 `tractus index`를 돌리거나 앱을 켜 두면 벡터를 자동으로 다시 색인합니다. 예전 `qwen3-embedding-0.6b-8bit` 폴더를 계속 쓰지 않으려면 `tractus models remove embedding-qwen`(또는 모델 화면 삭제)을, 등록되지 않은 구버전 폴더는 `tractus models prune`으로 지웁니다.

---

## 8. 문제 해결

| 증상 | 확인하고 고치기 |
| --- | --- |
| `ffmpeg`가 없다고 나옴 | macOS는 `brew install ffmpeg` 실행 후 시작 점검에서 `다시 확인`. Windows 설치본에는 `bin\ffmpeg.exe`가 들어 있음 |
| 변환 버튼이 막히고 이유가 나옴 | `vad` 또는 변환 엔진이 없음 — 안내의 `모델 설치`로 다운로드 |
| 모델이 `일부만 받음` / `손상`으로 보임 | `tractus models remove <ID>` 후 `tractus models download <ID>` (앱에서는 `이어 받기` / `다시 받기`) |
| 회사망 TLS 환경에서 받기·LLM 실패 | OS 인증서 저장소(macOS 키체인 `시스템`, Windows 인증서 저장소)를 함께 신뢰하므로 회사 루트 CA 등록 상태 확인 |
| 8GB Mac에서 변환이 버겁거나 실시간 불가 | 저사양(`lite`, 0.6B) 구성 사용; 실시간 변환은 16GB 이상 전용 |
| 저장소 빌드 앱이 바이너리를 못 찾음 | `scripts/install.sh` 재실행 후 설정 › 고급에서 경로를 `자동`으로 복원 |
| 구버전 모델 폴더 정리 | `tractus models list` 확인 후 `tractus models prune` 실행 |

---

## 9. 제거 (macOS)

```bash
rm -rf /Applications/Tractus.app ~/Applications/Tractus.app
rm -rf "$HOME/Library/Application Support/dev.tractus.app"   # 설정, API 키, 모델
rm -rf ~/Tractus/models                                      # 구버전 모델 폴더(있다면)
tccutil reset All dev.tractus.app                            # 권한 초기화 (선택)
```

`~/Tractus/meetings/` 폴더는 노트 보존을 위해 위 명령에 넣지 않았습니다. 필요 없을 때만 직접 삭제하세요.

---

## 10. 미리 만든 앱 받기

macOS용 `.dmg` 설치 방법입니다(Windows용 `.exe`는 [§11](#11-windows-미리보기) 참고).

저장소와 개발 도구 없이 `.dmg` 파일만으로 설치할 수 있습니다. v0.7.0+부터 Python 런타임을 빼고 순수 Rust `tractus` + MLX 라이브러리만 담아 **`.app` 약 211MB, `.dmg` 약 70MB**입니다. (`ffmpeg`는 별도 `brew install ffmpeg` 필요)

### 설치

1. [GitHub 릴리스](https://github.com/sjoon21/Tractus/releases/latest)에서 `Tractus-<버전>-arm64.dmg`를 내려받아 `Tractus.app`을 `Applications`로 옮깁니다(`tractus-diar` 9명 이상 헬퍼는 포함되지 않으며 최대 8명 구분).
2. 처음 실행 시 "확인되지 않은 개발자" 경고가 뜨면 `시스템 설정 › 개인정보 보호 및 보안 › 그래도 열기` 또는 `xattr -dr com.apple.quarantine /Applications/Tractus.app`을 실행합니다.
3. 첫 실행 안내(**시작 점검 → 모델 받기 → API 키**)와 `brew install ffmpeg`를 진행합니다.

### 데이터와 업데이트

노트·모델·설정은 앱 바깥([§6](#6-폴더-안내))에 보관되므로 업데이트 시 그대로 유지됩니다.

- v0.1.1+ DMG 빌드에서는 앱 안 `설정 › 업데이트`에서 프로젝트 서명 키 검증 후 자동 업데이트할 수 있습니다(`latest.json` 기준 정식 릴리스만 대상, 업데이트 다운로드 약 70MB).
- 소스 빌드(`scripts/install.sh`)는 앱 안 업데이트 대신 `scripts/update.sh`를 씁니다([§7](#7-업데이트)).

### 직접 만들기 (`scripts/build_app_bundle.sh` · `scripts/release.sh`)

```bash
scripts/build_app_bundle.sh [--out dist/bundle.noindex] [--with-fluid]
scripts/make_dmg.sh dist/bundle.noindex/Tractus.app
```

- `build_app_bundle.sh`는 순수 Rust `tractus` 바이너리와 Homebrew `libmlxc.dylib`·`libmlx.dylib`·`mlx.metallib`를 `Contents/Resources/runtime/`에 복사한 뒤 `install_name_tool`로 `@loader_path` 상대 경로만 남기고, `tractus-rec` 빌드 및 min OS(14.4+) 검사·ad-hoc 서명까지 마칩니다.
- 정식 릴리스 한 벌(`Tractus.app.tar.gz`, `.sig`, `latest.json`, `.dmg`, `.sha256`)은 `scripts/release.sh [--publish]`로 만듭니다(`~/.tauri/tractus.key` 서명 키 백업 필수, 버전 동기화 대상은 `app/src-tauri/tauri.conf.json`·`app/src-tauri/Cargo.toml`·`app/package.json`).
- 같은 한 벌을 GitHub Actions에서도 만들 수 있습니다: 버전 PR을 main에 합친 뒤 Actions → `Release` → Run workflow(main). `publish`를 끄면 만들고 점검한 파일을 실행 결과(artifact)로만 남기고, 켜면 같은 점검 뒤 그 커밋에 `v<버전>` 정식 릴리스를 만듭니다. 서명 키는 저장소 Secrets의 `TAURI_SIGNING_PRIVATE_KEY`(`~/.tauri/tractus.key` 내용)입니다. 번들 점검은 `scripts/check_bundle.sh`(PR의 `bundle-smoke.yml`과 같음)입니다.

---

## 11. Windows 미리보기

순수 Rust 코어와 ONNX Runtime(`ort`) 기반 Windows x64 설치본 안내입니다.

### 설치

1. [GitHub 릴리스](https://github.com/sjoon21/Tractus/releases)에서 `Tractus_<버전>_x64-setup.exe`를 내려받습니다(필요 시 `.sha256`과 `Get-FileHash <파일>` 대조). 최신 소스의 순수 Rust + `KURE-v3` 설치본은 아래 `저장소에서 만들기`로 직접 빌드할 수 있습니다.
2. 서명되지 않은 설치본이므로 Windows SmartScreen 경고가 뜨면 `추가 정보` › `실행`을 누릅니다.
3. 관리자 권한 없이 현재 사용자 폴더(`%LOCALAPPDATA%\Tractus\`)에 설치됩니다. 순수 Rust `tractus.exe`, 고정 버전 `onnxruntime.dll`, WASAPI 녹음기 `tractus-rec.exe`, 직접 빌드한 최소 **LGPL `ffmpeg.exe`**(`licenses\ffmpeg\`)가 모두 들어 있어 별도 런타임이나 ffmpeg를 설치할 필요가 없습니다.
4. 앱을 열고 **시작 점검**에서 ONNX 모델(필수 `vad` + `asr-std` 약 4.4GB, `KURE-v3 ONNX INT8` 스마트 검색 포함 시 약 5.9GB)을 내려받습니다.

### 되는 것과 아직 잠긴 것

- **됩니다:** 녹음(마이크 + WASAPI 시스템 소리)·파일 가져오기, 온디바이스 텍스트 변환(`Qwen3-ASR 1.7B ONNX`), **로컬 스마트 검색(`KURE-v3 ONNX INT8`)**, 메모 노트, 사전, 요약·회의록·노트 완성·택트·스마트 교정, 낱말 검색, 내보내기·Obsidian, `tractus.exe mcp` 직접 연결.
- **아직 잠긴 것:** 참석자 구분, 단어 싱크, 목소리 등록, 실시간 텍스트 변환, 캘린더, 통화 감지, Claude Code bash 플러그인([Windows 현황](windows/README.md) 참고).

### 요구 사항과 기대치

- Windows 10(2004+) / Windows 11 **x64** (Arm Windows 미지원), 메모리 16GB 이상 권장(ONNX 1.7B CPU 추론 시 약 7~9GB 사용).
- 변환은 CPU 추론으로 동작해 Apple Silicon 대비 느립니다. 녹음 중에는 변환을 시작하지 않고 녹음 종료 뒤 이어서 처리합니다.

### 폴더·업데이트·제거

- 노트 `~\Tractus`, 앱 설정·API 키 `%APPDATA%\dev.tractus.app\`, 모델 `%LOCALAPPDATA%\dev.tractus.app\models`, 앱 로그 `%APPDATA%\dev.tractus.app\logs\app.log`.
- **인앱 자동 업데이트는 아직 없습니다.** 새 설치본을 같은 위치에 덮어 설치하면 노트·모델·설정이 유지됩니다. 제거는 Windows 설정 › 앱 또는 `uninstall.exe`로 진행합니다(`앱 데이터 삭제` 체크 시 모델·키만 지워지며 노트는 보존됩니다).

### 저장소에서 만들기

Windows(Git Bash)에서 `scripts/build_windows_bundle.sh [--ffmpeg <폴더>]`를 실행하면 Python 없는 순수 Rust NSIS 설치본(`dist/windows/Tractus_<버전>_x64-setup.exe`)을 만듭니다(`ffmpeg.exe`는 Linux에서 `scripts/build_ffmpeg_windows.sh`로 빌드). 자세한 절차와 CI(`windows-bundle.yml`)는 [docs/windows/README.md](windows/README.md)를 참고하세요.
