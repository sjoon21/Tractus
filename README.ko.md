<a id="readme-top"></a>

<div align="center">

<img src="docs/images/icon.png" alt="Tractus" width="112" height="112">

# Tractus

**녹음과 메모를 검색·인용 가능한 노트로 바꾸는 로컬 AI 노트 앱**

음성 인식, 의미 기반 검색, 노트 저장이 **macOS(Apple Silicon · MLX)**와 **Windows(x64 · ONNX Runtime)** 기기 안에서만으로도 AI 기능을 탑재한 회의록을 녹음 및 작성이 가능합니다.

[![Release][release-shield]][release-url] [![CI][ci-shield]][ci-url] [![License][license-shield]][license-url] [![Platform][platform-shield]][setup-url] [![Local-first][local-shield]][how-url]

[English](README.md) · **한국어**

[**다운로드**](https://github.com/sjoon21/Tractus/releases/latest) · [웹사이트](https://sjoon21.github.io/Tractus/ko/) · [설치 안내](docs/setup.md) · [사용법](docs/usage.md) · [동작 방식](docs/how-it-works.md) · [로드맵](docs/roadmap.md)

<br>

<img src="docs/images/demo.gif" alt="데모: 녹음 노트의 메모 탭에서 노트 완성을 누르면 내 메모에 대화 내용의 세부가 붙고, Claude Code에서 같은 회의를 물으면 노트 제목과 시각을 인용해 답합니다" width="100%">

<sub>녹음 노트 → <b>노트 완성</b>(내 메모 + 대화 내용) → Claude Code에서 <b>내 회의 물어보기</b> (가상 회의 데이터)</sub>

</div>

## 왜 Tractus인가요

- 🔒 **모두 로컬에서 작업 가능.** 녹음, 텍스트 변환, 스마트 검색(`KURE-v3` MLX/ONNX)이 기기에서 직접 돕니다. 오디오와 노트 원본을 외부로 보내지 않으며, API 키 없이도 녹음·변환·검색을 쓸 수 있습니다.
- ⚡ **순수 Rust 코어.** 저장·색인·LLM 스트리밍·MCP 서버·로컬 ML 추론(`mlx-c` · `ort`)을 모두 Rust 네이티브로 처리합니다. 실행이 빠르고 macOS 설치 파일(DMG)도 약 70MB로 가볍습니다.
- 🤖 **AI 에이전트를 위한 회의 기억 저장.** 내장 stdio MCP 서버(`tractus mcp`)와 Claude Code 플러그인으로 Claude Code·Codex 같은 에이전트가 로컬 노트를 검색하고 `[주간 개발 회의 00:02:11]`처럼 근거 시각을 달아 답합니다.
- 🧾 **모든 요약이 원본 오디오로 연결.** 요약 항목, 할 일, 답변마다 근거 위치가 붙습니다. 누르면 해당 구간을 바로 다시 듣습니다.
- 📁 **쉬운 파일 공유.** 노트는 `~/Tractus/meetings/` 아래 압축 오디오·JSON·Markdown·자막 파일로 남습니다. Word·PDF·ZIP으로 내보내거나 클릭 한 번으로 Obsidian 볼트에 보냅니다.
- 🎯 **실측 기반.** 실제 회의 녹음으로 측정한 결과, `Qwen3-ASR-1.7B`는 한국어 회의에서 Whisper-large-v3-turbo보다 글자 오류가 36% 적었습니다(CER 9.49 vs 14.92). 영어 회의에서도 오류가 더 적었고(AMI WER 9.50 vs 14.28), Apple M3에서 1시간 녹음을 8.2분에 변환했습니다([벤치마크](docs/benchmark.md)).

## 주요 기능

- **녹음 기능** — 대면 회의(마이크)와 화상 통화(마이크 + 시스템 소리) 녹음, 일시정지·재개, 녹음 중 메모·북마크, 트레이 빠른 녹음
- **온디바이스 텍스트 변환** — macOS MLX(`Qwen3-ASR` · 한국어 특화 모델 · Whisper)와 Windows ONNX Runtime(`Qwen3-ASR 1.7B ONNX INT4`) 지원, 언어 자동 감지, 사전 단어 보정, 오디오·동영상 파일 가져오기
- **로컬 스마트 검색** — 한국어 음절 bigram 키워드 일치(`SQLite FTS5`)와 벡터 유사도(`sqlite-vec`) 결합 검색(`⌘K` / `Ctrl+K`). macOS·Windows 모두 로컬 `KURE-v3`(1024차원)를 기본으로 쓰며 macOS에서는 경량 `Qwen3-Embedding 0.6B`도 고를 수 있습니다
- **노트 완성 및 유형별 요약** — 녹음 중 적은 짧은 메모를 뼈대로 대화 세부를 채우고, 회의록·핵심 요약·할 일·강의·인터뷰·아이디어·직접 입력한 지침으로 정리
- **AI(LLM)** — 단일 노트 또는 전체 노트에 자연어로 질문하고, 근거 대화·메모 줄 링크 제공
- **참석자 구분 및 단어 싱크 (macOS)** — 자동 참석자 구분(`Nemotron-3` 최대 8명 + `FluidAudio` 9명 이상), CAM++ 목소리 프로필 제안, 재생 단어 실시간 하이라이트(`Qwen3-ForcedAligner`)
- **실시간 변환 및 캘린더 연동 (macOS)** — 녹음 중 실시간 텍스트 미리보기, macOS 캘린더 일정 연동, 통화 앱 자동 감지
- **정리 및 내보내기** — 즐겨찾기·태그·폴더 정리, TXT·Markdown·SRT·VTT·CSV·DOCX·PDF·전체 백업(ZIP) 내보내기, Obsidian 보내기

### 플랫폼 지원 현황

| 기능 | macOS (Apple Silicon · MLX) | Windows (x64 · ONNX Runtime) |
| --- | --- | --- |
| 녹음 (마이크 + 시스템 소리) | ✅ `tractus-rec` (ScreenCaptureKit) | ✅ `tractus-rec.exe` (WASAPI) |
| 온디바이스 텍스트 변환 | ✅ Qwen3-ASR 1.7B/0.6B, 한국어 특화 모델, Whisper | ✅ Qwen3-ASR 1.7B ONNX INT4 |
| 로컬 스마트 검색 (벡터) | ✅ `KURE-v3` (8-bit) / `Qwen3-Embedding 0.6B` | ✅ `KURE-v3` ONNX INT8 |
| 메모, 노트 완성, 요약, 택트 | ✅ 모든 AI 공급자 및 로컬 OpenAI 호환 서버 | ✅ 모든 AI 공급자 및 로컬 OpenAI 호환 서버 |
| 하이브리드 검색, 폴더, 내보내기, Obsidian | ✅ 지원 | ✅ 지원 |
| MCP 서버 (`tractus mcp`) | ✅ CLI 바이너리 + Claude Code 플러그인 | ✅ `tractus.exe mcp` |
| 참석자 구분, 단어 싱크, 목소리 프로필 | ✅ 지원 | ⏳ 순차 지원 예정 ([Windows 현황](docs/windows/README.md)) |
| 실시간 변환, 캘린더, 통화 감지 | ✅ 지원 | ⏳ 순차 지원 예정 ([Windows 현황](docs/windows/README.md)) |

## 스크린샷

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/note-dark.png">
  <img src="docs/images/note-light.png" alt="노트 화면: 참석자별 대화 내용과 근거 시각이 연결된 요약" width="100%">
</picture>

<table>
  <tr>
    <td width="50%">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/images/home-dark.png">
        <img src="docs/images/home-light.png" alt="홈: 곧 시작하는 일정, 이번 주, 최근 노트">
      </picture>
      <p align="center"><b>홈</b> — 곧 시작하는 일정, 이번 주, 최근 노트</p>
    </td>
    <td width="50%">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/images/ask-dark.png">
        <img src="docs/images/ask-light.png" alt="택트: 근거 시각이 연결된 답변">
      </picture>
      <p align="center"><b>택트(Tact)</b> — 모든 답변에 원본 대화 근거 시각 제공</p>
    </td>
  </tr>
  <tr>
    <td width="50%">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/images/record-dark.png">
        <img src="docs/images/record-light.png" alt="녹음 화면">
      </picture>
      <p align="center"><b>녹음</b> — 흐르는 파형, 북마크, 타임스탬프 메모</p>
    </td>
    <td width="50%">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/images/settings-dark.png">
        <img src="docs/images/settings-light.png" alt="설정 화면">
      </picture>
      <p align="center"><b>설정</b> — 테마·언어, 녹음, AI 공급자, 모델 관리</p>
    </td>
  </tr>
</table>

> 스크린샷은 가상 회의 데이터로 촬영했습니다.

## 빠른 시작

### macOS (Apple Silicon)

1. [릴리스](https://github.com/sjoon21/Tractus/releases/latest)에서 `Tractus-…-arm64.dmg`를 내려받아 `Tractus.app`을 `Applications` 폴더에 넣습니다.
2. 터미널에서 `ffmpeg`를 설치합니다.
   ```bash
   brew install ffmpeg
   ```
3. 앱을 실행하면 **시작 점검**이 온디바이스 모델 다운로드와 AI 공급자 키 등록(선택)을 안내합니다.

> [!NOTE]
> 아직 Apple 공증을 받지 않은 빌드입니다. 처음 실행할 때 "확인되지 않은 개발자" 경고가 뜨면 **시스템 설정 › 개인정보 보호 및 보안**에서 `그래도 열기`를 누르거나 `xattr -dr com.apple.quarantine /Applications/Tractus.app`을 실행하세요. 요구 사양: Apple Silicon(M1 이상), macOS 14.4 이상, 메모리 16GB 권장(8GB는 저사양 구성 사용 가능).

### Windows (x64)

1. [릴리스](https://github.com/sjoon21/Tractus/releases)에서 `Tractus_…_x64-setup.exe`를 내려받아 실행합니다(최신 순수 Rust + `KURE-v3` 설치본은 `scripts/build_windows_bundle.sh`로 직접 빌드할 수 있으며 `onnxruntime.dll`·LGPL `ffmpeg.exe`가 함께 들어갑니다).
2. 처음 실행할 때 Windows SmartScreen 경고가 뜨면 `추가 정보` › `실행`을 누릅니다.
3. 앱을 실행한 뒤 **시작 점검**에서 ONNX 모델을 내려받습니다.

**요구 사양:** Windows 10/11(x64), 메모리 16GB 권장, 디스크 여유 6GB 이상. 자세한 내용은 [설치 안내 › Windows](docs/setup.md#11-windows-미리보기)를 참고하세요.

### 소스에서 직접 빌드

Rust 툴체인(`cargo`), Node.js 20+ / `pnpm`, CMake와 플랫폼 빌드 도구가 필요합니다(Python 런타임 불필요).

```bash
git clone https://github.com/sjoon21/Tractus.git
cd Tractus
scripts/bootstrap.sh && scripts/install.sh   # macOS (Windows는 cargo workspace 빌드 사용)
```

자세한 빌드·환경변수·문제 해결은 [설치 안내](docs/setup.md)에 있습니다.

### Claude Code 및 MCP 에이전트에서 회의 물어보기

macOS에서는 앱을 설치한 뒤 Claude Code에 플러그인 한 줄만 추가하면 됩니다(Windows나 다른 MCP 클라이언트는 `tractus mcp` / `tractus.exe mcp` 연결).

```text
/plugin install tractus --marketplace sjoon21/Tractus
```

```text
> 지난주 회의에서 정한 릴리스 날짜가 언제였지?
릴리스는 10월 22일로 확정했습니다. 결제 이슈와 QA 기간 부족으로 일주일 미뤘습니다. (주간 개발 회의, 00:02:11)
```

앱 설정 › `AI 앱에서 연결`에서 Claude Code·Codex·Claude 데스크톱 앱을 바로 연결할 수 있습니다. 읽기 전용 MCP 도구 7종(상태·검색·목록·대화 내용·녹음 중 대화·요약·할 일)과 검증 후 요약을 쓰는 `save_summary`가 들어 있습니다. 노트는 로컬 기기에만 머물며 에이전트가 읽은 대화만 해당 에이전트의 AI 모델로 전달됩니다. 자세한 설정은 [에이전트 연동 (MCP)](docs/mcp.md)을 참고하세요.

## 데이터 처리 및 프라이버시

| 데이터 | 저장 및 처리 위치 |
| --- | --- |
| 오디오, 목소리 프로필 | 로컬 기기에서만 처리·보관 (외부 전송 없음) |
| 노트 원본, 메타데이터, 스마트 검색 벡터(`KURE-v3` / `Qwen3-Embedding`) | 로컬 파일(`~/Tractus/meetings/`) 및 SQLite DB (`index.sqlite`) |
| 요약, 노트 완성, 택트 질문 | 사용자가 고른 AI 공급자로 필요한 대화만 전송 (Upstage·OpenAI·Claude·Gemini·Ollama/vLLM/LM Studio 등 로컬 OpenAI 호환 서버) |

AI 키가 없어도 녹음, 텍스트 변환, 참석자 구분(macOS), 스마트 검색, 내보내기가 모두 오프라인으로 동작합니다. `TRACTUS_LOCAL_ONLY=1` (`--local-only`)을 켜면 요약·질문도 로컬 루프백(`localhost`·`127.0.0.1`·`::1`) 외 연결을 막습니다. 자세한 흐름은 [동작 방식](docs/how-it-works.md)에서 확인하세요.

## 자주 묻는 질문

<details><summary><strong>"확인되지 않은 개발자" 또는 Windows SmartScreen 경고가 나옵니다. 안전한가요?</strong></summary>

<br>

> Tractus는 개인 오픈소스 프로젝트라 유료 Apple 공증이나 Authenticode 서명을 적용하지 않았습니다. 릴리스 바이너리는 이 저장소에서 빌드하며 SHA-256 체크섬을 함께 올립니다. macOS에서는 **시스템 설정 › 개인정보 보호 및 보안**에서 `그래도 열기`를 누르거나 `xattr -dr com.apple.quarantine /Applications/Tractus.app`을 실행하세요(macOS 인앱 업데이트는 프로젝트 전용 서명 키로 무결성을 검증합니다). Windows에서는 `추가 정보` › `실행`으로 엽니다.

</details>

<details><summary><strong>인터넷 없이, AI 키 없이도 쓸 수 있나요?</strong></summary>

<br>

> 네. 모델을 한 번 내려받으면 녹음, 텍스트 변환, 스마트 검색(`KURE-v3` / `Qwen3-Embedding`), 참석자 구분(macOS), 단어 싱크(macOS), 내보내기가 모두 오프라인으로 동작합니다. 요약·회의록·노트 완성·택트만 AI 공급자가 필요하며, 이 역시 Ollama·vLLM·LM Studio 같은 로컬 OpenAI 호환 서버와 `TRACTUS_LOCAL_ONLY=1`로 완전히 로컬에서 돌릴 수 있습니다.

</details>

<details><summary><strong>얼마나 내려받고, 메모리는 얼마나 필요한가요?</strong></summary>

<br>

> - **macOS (Apple Silicon · MLX):** 필수 최소 구성은 약 `1.0GB`(0.6B, 메모리 8GB) 또는 약 `2.5GB`(1.7B, 메모리 16GB)입니다. 저사양 구성(`lite`)은 약 `1.2GB`, 표준 구성(`standard`: 1.7B 변환·참석자·단어 싱크·`KURE-v3` 스마트 검색·목소리 프로필)은 약 `5.2GB`입니다. 앱 DMG는 약 `70MB`입니다.
> - **Windows (x64 · ONNX):** 필수 최소 구성은 약 `4.4GB`(`Silero VAD` + `Qwen3-ASR 1.7B ONNX`)이고, `KURE-v3 ONNX INT8` 스마트 검색을 포함한 표준 구성은 약 `5.9GB`입니다. 메모리는 16GB 이상을 권장합니다.

</details>

<details><summary><strong>스마트 검색은 어떤 로컬 임베딩 모델을 쓰나요?</strong></summary>

<br>

> macOS와 Windows 모두 기본값으로 **KURE-v3**(Matryoshka 1024차원, macOS `voyagar/KURE-v3-mlx-8bit`, Windows `voyagar/KURE-v3-onnx-int8`)을 로컬에서 직접 돌려 한국어와 한영 혼용 회의를 정확하게 찾습니다. macOS에서는 **설정 › 스마트 검색 엔진**(또는 `TRACTUS_EMBED=qwen`)에서 경량 다국어 모델인 **Qwen3-Embedding 0.6B 8-bit**(약 650MB)로 바꿀 수도 있으며, 변경 시 검색 벡터를 자동으로 다시 만듭니다.

</details>

<details><summary><strong>회의에 봇이 들어가나요?</strong></summary> <!-- words-ok -->

<br>

> 아니요. 봇이 참여하지 않습니다. Tractus는 내 마이크와 기기에서 재생되는 시스템 소리(`ScreenCaptureKit` / `WASAPI` loopback)를 로컬에서 녹음합니다. 녹음 사실은 참석자에게 미리 알려 주세요.

</details>

<details><summary><strong>노트, 모델, API 키는 어디에 저장되나요?</strong></summary>

<br>

> - **노트 및 검색 DB:** `~/Tractus/meetings/` 아래 노트별 폴더(Opus 오디오, `transcript.json`, Markdown, 자막, 요약)와 `~/Tractus/.tractus/index.sqlite` (`TRACTUS_HOME`으로 변경 가능)
> - **모델:** macOS `~/Library/Application Support/dev.tractus.app/models/`, Windows `%LOCALAPPDATA%\dev.tractus.app\models\` (`TRACTUS_MODELS_DIR`로 변경 가능)
> - **API 키:** 앱 설정 폴더(macOS `~/Library/Application Support/dev.tractus.app/` `0600` 권한, Windows `%APPDATA%\dev.tractus.app\`)에만 보관하며 노트 폴더에는 두지 않습니다.

</details>

<details><summary><strong>AI 에이전트(MCP)는 무엇을 보고 할 수 있나요?</strong></summary>

<br>

> 로컬 `tractus mcp` 서버는 설정된 `TRACTUS_HOME` 노트 폴더만 읽습니다. 7개 도구는 읽기 전용(상태·검색·목록·대화 내용·녹음 중 대화·요약·할 일)이고 `save_summary`만 검증 후 요약을 저장합니다. MCP 서버는 API 키를 받지 않으며 AI 모델을 직접 호출하지 않습니다.

</details>

<details><summary><strong>어떤 언어와 하드웨어를 지원하나요?</strong></summary>

<br>

> 음성 인식은 한국어, 영어, 한영 혼용 발화는 물론 중국어·일본어 등 Qwen3-ASR이 지원하는 언어를 자동 감지합니다. 앱 UI는 한국어와 영어를 지원합니다. 하드웨어는 **macOS 14.4+ (Apple Silicon M1 이상)**와 **Windows 10/11(x64)**를 지원하며, Intel Mac은 Apple Silicon MLX 백엔드 제약으로 지원하지 않습니다.

</details>

## 기술 스택 및 워크스페이스 구조

[![Rust][rust-badge]][rust-url] [![MLX][mlx-badge]][mlx-url] [![ONNX Runtime][ort-badge]][ort-url] [![Tauri][tauri-badge]][tauri-url] [![React][react-badge]][react-url] [![Tailwind][tailwind-badge]][tailwind-url] [![Swift][swift-badge]][swift-url] [![SQLite][sqlite-badge]][sqlite-url] [![MCP][mcp-badge]][mcp-url]

Tractus는 Python 런타임 없이 동작하는 순수 Rust 워크스페이스 + Tauri 2 데스크톱 앱입니다.

| 구성 요소 | 역할 |
| --- | --- |
| `crates/tractus-core` | 노트 저장소·파일 잠금·오디오/DSP 앞단·프롬프트·요약 템플릿·내보내기(DOCX/MD/SRT/VTT/CSV/ZIP)·Obsidian 연동·모델/기능 레지스트리 |
| `crates/tractus-index` | SQLite FTS5 음절 bigram + `sqlite-vec`(1024차원) 하이브리드 검색 및 증분 색인 |
| `crates/tractus-llm` | OpenAI 호환 HTTP/SSE LLM 클라이언트, AI 워크플로(요약·회의록·노트 완성·교정·질의), 이어받기 모델 다운로더 |
| `crates/tractus-mlx` | macOS Apple Silicon 로컬 추론(`mlx-c` 동적 FFI: Silero VAD, Qwen3-ASR/ForcedAligner/Embedding, KURE-v3, Whisper, Nemotron, CAM++) |
| `crates/tractus-onnx` | 크로스플랫폼·Windows ONNX Runtime(`ort`) 로컬 추론(Silero VAD, Qwen3-ASR, KURE-v3 INT8, CAM++) |
| `crates/tractus-cli` | CLI 및 stdio JSON-RPC MCP 서버를 담은 단일 네이티브 `tractus` 바이너리 |
| `app/` | Tauri 2 데스크톱 셸(Rust 코어 프로세스 내 직결) + React 19 + TypeScript + Tailwind CSS v4 |
| `recorder/` | macOS Swift 녹음기(`tractus-rec`) 및 9명 이상 화자 헬퍼(`tractus-diar`), `recorder/win/` Rust WASAPI 녹음기(`tractus-rec.exe`) |

## 문서

| 문서 | 내용 |
| --- | --- |
| [설치 안내](docs/setup.md) ([English](docs/en/setup.md)) | 설치 파일, 소스 빌드, 권한, 자동 업데이트, Windows 안내, 문제 해결 |
| [사용법](docs/usage.md) ([English](docs/en/usage.md)) | 녹음, 메모 노트, 참석자 관리·편집, 요약·택트, 단축키 |
| [AI 공급자와 키](docs/ai-services.md) ([English](docs/en/ai-services.md)) | AI 공급자·로컬 LLM 설정, `KURE-v3`·`Qwen3-Embedding` 스마트 검색 |
| [에이전트 연동 (MCP)](docs/mcp.md) ([English](docs/en/mcp.md)) | Claude Code 플러그인, Codex·Antigravity·MCP 설정, 도구 8종 |
| [동작 방식](docs/how-it-works.md) ([English](docs/en/how-it-works.md)) | 순수 Rust 아키텍처, 데이터 흐름, 프라이버시 경계 |
| [Rust 코어 설계](docs/design/rust-core.md) | 6크레이트 워크스페이스 구조, MLX/ONNX 백엔드, 번들 크기 |
| [모델과 라이선스](docs/models.md) | macOS·Windows 모델 레지스트리, 프리셋·용량, 라이선스 |
| [CLI](docs/cli.md) | `tractus` 터미널 명령(변환·요약·질문·색인·검색·내보내기·MCP) |
| [음성 인식 벤치마크](docs/benchmark.md) | 한국어·영어 회의 모델 비교(Qwen3-ASR · Whisper · Nemotron) |
| [아키텍처](ARCHITECTURE.md) | 현재 구조와 결정의 이유 ([지난 기록](docs/history/README.md)) |
| [앱 계약](docs/desktop.md) · [디자인 지침](app/DESIGN.md) | 데스크톱 앱 인터페이스 계약 및 화면 UI/UX 규칙 |
| [로드맵](docs/roadmap.md) | 완료 마일스톤, 향후 계획, 알려진 한계 |
| [기여 안내](CONTRIBUTING.md) (영어) | 개발 환경, Cargo/Vitest 검증, Clippy·CI 규칙, 커밋·PR 규칙 |

## 기여 및 문의

버그 제보와 기능 제안은 [GitHub Issues](https://github.com/sjoon21/Tractus/issues)에 남겨 주세요. 코드 기여는 [기여 안내](CONTRIBUTING.md)와 [행동 강령](CODE_OF_CONDUCT.md)을 먼저 확인해 주세요. 보안 취약점은 공개 이슈 대신 [SECURITY.md](SECURITY.md)의 비공개 채널로 제보해 주세요.

## 라이선스

[GNU AGPL v3](LICENSE)(`AGPL-3.0-only`)를 따릅니다. v0.7.2까지의 릴리스는 Apache-2.0으로 배포했습니다. 포함되거나 내려받는 각 AI 모델의 라이선스는 [NOTICE](NOTICE)와 [모델과 라이선스](docs/models.md)를 확인하세요.

<p align="right"><a href="#readme-top">맨 위로 ↑</a></p>

[release-shield]: https://img.shields.io/github/v/release/sjoon21/Tractus?style=for-the-badge&color=blue
[release-url]: https://github.com/sjoon21/Tractus/releases/latest
[ci-shield]: https://img.shields.io/github/actions/workflow/status/sjoon21/Tractus/ci.yml?branch=main&style=for-the-badge&label=CI
[ci-url]: https://github.com/sjoon21/Tractus/actions/workflows/ci.yml
[license-shield]: https://img.shields.io/badge/license-AGPL--3.0-blue?style=for-the-badge
[license-url]: LICENSE
[platform-shield]: https://img.shields.io/badge/platform-macOS_%7C_Windows-000000?style=for-the-badge
[setup-url]: docs/setup.md
[local-shield]: https://img.shields.io/badge/local--first-audio_%26_search_on_device-2ea44f?style=for-the-badge
[how-url]: docs/how-it-works.md
[rust-badge]: https://img.shields.io/badge/Rust-000000?style=flat&logo=rust&logoColor=white
[rust-url]: https://www.rust-lang.org
[mlx-badge]: https://img.shields.io/badge/MLX-000000?style=flat&logo=apple&logoColor=white
[mlx-url]: https://github.com/ml-explore/mlx
[ort-badge]: https://img.shields.io/badge/ONNX_Runtime-005CED?style=flat&logo=onnx&logoColor=white
[ort-url]: https://onnxruntime.ai
[tauri-badge]: https://img.shields.io/badge/Tauri_2-24C8D8?style=flat&logo=tauri&logoColor=white
[tauri-url]: https://tauri.app
[react-badge]: https://img.shields.io/badge/React-149ECA?style=flat&logo=react&logoColor=white
[react-url]: https://react.dev
[tailwind-badge]: https://img.shields.io/badge/Tailwind_CSS-06B6D4?style=flat&logo=tailwindcss&logoColor=white
[tailwind-url]: https://tailwindcss.com
[swift-badge]: https://img.shields.io/badge/Swift-F05138?style=flat&logo=swift&logoColor=white
[swift-url]: https://www.swift.org
[sqlite-badge]: https://img.shields.io/badge/SQLite-003B57?style=flat&logo=sqlite&logoColor=white
[sqlite-url]: https://www.sqlite.org
[mcp-badge]: https://img.shields.io/badge/MCP-111111?style=flat
[mcp-url]: https://modelcontextprotocol.io
