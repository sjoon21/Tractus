<a id="readme-top"></a>

<div align="center">

<img src="docs/images/icon.png" alt="Tractus" width="112" height="112">

# Tractus

**녹음과 메모를 검색·인용 가능한 기억으로 바꾸는 macOS 로컬 우선 AI 노트 앱**

음성 인식, 참석자 구분, 스마트 검색이 모두 Mac(순수 Rust + Apple Silicon MLX, Python 미포함)에서 직접 돕니다. 오디오는 기기 밖으로 나가지 않으며, 모든 노트는 직접 소유하는 일반 파일로 남습니다.

[![Release][release-shield]][release-url] [![CI][ci-shield]][ci-url] [![License][license-shield]][license-url] [![macOS][macos-shield]][setup-url] [![Local-first][local-shield]][how-url]

[English](README.md) · **한국어**

[**다운로드**](https://github.com/sjoon21/Tractus/releases/latest) · [웹사이트](https://sjoon21.github.io/Tractus/ko/) · [설치 안내](docs/setup.md) · [사용법](docs/usage.md) · [동작 방식](docs/how-it-works.md) · [로드맵](docs/roadmap.md)

<br>

<img src="docs/images/demo.gif" alt="데모: 녹음 노트의 메모 탭에서 노트 완성을 누르면 내 메모에 대화 내용의 세부가 붙고, Claude Code에서 같은 회의를 물으면 노트 제목과 시각을 인용해 답합니다" width="100%">

<sub>녹음 노트 → <b>노트 완성</b>(내 메모 + 대화 내용) → Claude Code에서 <b>내 회의 물어보기</b> (가상 회의 데이터)</sub>

</div>

## 왜 Tractus인가요

- 🔒 **무거운 처리는 모두 로컬에서.** 녹음, 텍스트 변환, 참석자 구분, 스마트 검색이 Apple Silicon 온디바이스(MLX)에서 돕니다. 오디오를 외부로 보내지 않으며, API 키 없이도 녹음·변환·검색을 쓸 수 있습니다.
- ⚡ **순수 Rust 코어, Python 런타임 없음.** 저장·색인·LLM 스트리밍·MCP 서버·로컬 ML 추론(`mlx-c`·`ort`)을 모두 Rust 네이티브로 처리합니다. 실행이 빠르고 설치 파일(DMG)도 약 70MB로 가볍습니다.
- 🤖 **AI 에이전트를 위한 회의 기억.** 내장 MCP 서버와 Claude Code 플러그인 한 줄 설치로 Claude Code·Codex 같은 에이전트가 로컬 노트를 검색하고 `[주간 개발 회의 00:02:11]`처럼 근거를 달아 답합니다.
- 🧾 **모든 요약이 원본 오디오로 연결.** 요약 항목, 할 일, 택트(Tact)의 답변마다 근거 시각이 붙습니다. 누르면 해당 구간을 바로 다시 듣습니다.
- 📁 **직접 소유하는 일반 파일.** 노트는 `~/Tractus/meetings/` 아래 오디오·JSON·Markdown·자막 파일로 저장됩니다. 클릭 한 번으로 Obsidian 볼트에도 보냅니다.
- 🎯 **추측이 아닌 실측 기반.** 실제 회의 녹음으로 측정한 결과, Qwen3-ASR-1.7B는 한국어 회의에서 Whisper-large-v3-turbo보다 글자 오류가 36% 적었습니다(CER 9.49 vs 14.92). 영어 회의에서도 오류가 더 적었고(AMI WER 9.50 vs 14.28), M3에서 1시간 녹음을 8.2분에 변환했습니다([벤치마크](docs/benchmark.md)).

## 주요 기능

- **유연한 녹음** — 대면 회의(마이크)와 화상 통화(마이크 + 시스템 소리) 녹음, 일시정지·재개, 녹음 중 메모·북마크, 메뉴 막대 빠른 녹음
- **온디바이스 텍스트 변환** — Apple MLX(`mlx-c`) 기반 Qwen3-ASR·Whisper 모델, 한국어·영어 자동 감지, 오디오·동영상 파일 드래그 앤 드롭 변환
- **참석자 구분 및 목소리 프로필** — 자동 참석자 구분(Nemotron-3-Diarization + 9명 이상 FluidAudio), 이름 지정, CAM++ 목소리 프로필 기반 참석자 이름 제안
- **단어 싱크** — 재생 중인 단어 실시간 하이라이트(Qwen3-ForcedAligner) 및 단어 클릭 시 해당 위치 즉시 이동
- **노트 완성** — 녹음 중 짧게 적은 메모를 뼈대로 대화 내용의 세부를 채워 완성
- **유형별 요약** — 회의록·핵심 요약·할 일·강의·인터뷰·아이디어 6가지 기본 유형 및 사용자 지침 요약
- **택트(Tact)** — 단일 노트 또는 전체 노트에 자연어로 질문, 모든 답변에 대화 근거 시각 인용
- **스마트 검색** — 키워드 일치(SQLite FTS5)와 의미 유사도(`sqlite-vec`) 결합 검색 (⌘K)
- **정리 및 내보내기** — 즐겨찾기·태그·폴더 정리, TXT·Markdown·SRT·VTT·CSV·DOCX·PDF·전체 백업(ZIP) 내보내기, Obsidian 보내기
- **캘린더 연동** — macOS 캘린더의 곧 시작하는 일정을 홈에 표시, 일정 제목으로 녹음 시작 및 참석자 이름 인식 보강
- **네이티브 앱 경험** — 라이트·다크 모드, 한국어·영어 UI, 인앱 자동 업데이트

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

1. [릴리스](https://github.com/sjoon21/Tractus/releases/latest)에서 `Tractus-…-arm64.dmg`를 내려받아 `Tractus.app`을 `Applications` 폴더에 넣습니다.
2. 터미널에서 `ffmpeg`를 설치합니다.
   ```bash
   brew install ffmpeg
   ```
3. 앱을 실행하면 **설치 점검**이 온디바이스 모델 다운로드와 AI 공급자 키 등록(선택)을 안내합니다.

> [!NOTE]
> 아직 Apple 서명·공증을 받지 않은 빌드입니다. 처음 실행할 때 "확인되지 않은 개발자" 경고가 뜨면 시스템 설정 › 개인정보 보호 및 보안에서 `그래도 열기`를 누르세요. 소스 직접 빌드와 문제 해결은 [설치 안내](docs/setup.md)에 있습니다.

**요구 사양:** Apple Silicon(M1 이상), macOS 14.4 이상, 메모리 16GB 권장(8GB는 저사양 구성 사용 가능)

### Claude Code에서 내 회의 물어보기

앱이 설치되어 있다면 Claude Code에 플러그인 하나만 추가하면 됩니다. 경로와 환경변수를 따로 설정할 필요가 없습니다.

```
/plugin install tractus --marketplace sjoon21/Tractus
```

```text
> 지난주 회의에서 정한 릴리스 날짜가 언제였지?
릴리스는 10월 22일로 확정했습니다. 결제 이슈와 QA 기간 부족으로 일주일 미뤘습니다. (주간 개발 회의, 00:02:11)
```

검색·요약·할 일 도구(MCP), 회의 기억 스킬, 기간 회고 명령(`/tractus:recap 지난주`)이 함께 들어 있습니다. 노트는 이 Mac에만 저장되며, Claude가 읽은 내용만 Claude로 전달됩니다. 자세한 설정은 [에이전트 연동 (MCP)](docs/mcp.md)을 참고하세요.

## 데이터 처리 및 프라이버시

| 데이터 | 저장 및 처리 위치 |
| --- | --- |
| 오디오, 목소리 프로필 | 로컬 기기에서만 처리·보관 (외부 전송 없음) |
| 노트 원본, 메타데이터, 검색 데이터 | 로컬 파일(`~/Tractus/meetings/`) 및 SQLite DB |
| 요약, 노트 완성, 택트 질문 | 사용자가 고른 AI 공급자로 필요한 텍스트만 전송 (Upstage·OpenAI·Claude·Gemini·로컬 OpenAI 호환 서버) |

AI 키가 없어도 녹음, 텍스트 변환, 참석자 구분, 검색, 내보내기가 모두 로컬에서 동작합니다. 자세한 흐름은 [동작 방식](docs/how-it-works.md#무엇이-이-mac에-남고-무엇이-나가는가)에서 확인하세요.

## 자주 묻는 질문

<details><summary><strong>"확인되지 않은 개발자"라고 나옵니다. 괜찮은가요?</strong></summary>

<br>

> Tractus는 개인 오픈소스 프로젝트라 Apple 서명·공증(유료 개발자 계정 필요)을 받지 않았습니다. 릴리스의 DMG는 이 저장소에서 직접 빌드하며, 릴리스마다 SHA-256 체크섬을 함께 올립니다. 처음 열 때 시스템 설정 › 개인정보 보호 및 보안에서 `그래도 열기`를 누르거나 `xattr -dr com.apple.quarantine /Applications/Tractus.app`을 실행하세요. 인앱 업데이트는 프로젝트 전용 키로 서명해 설치 전 검증합니다.

</details>

<details><summary><strong>인터넷 없이, AI 키 없이도 쓸 수 있나요?</strong></summary>

<br>

> 네. 모델을 한 번 내려받으면 녹음, 텍스트 변환, 참석자 구분, 단어 싱크, 검색, 내보내기는 모두 Mac에서 오프라인으로 동작합니다. 요약·회의록·노트 완성·택트만 AI 공급자가 필요하며, 이 역시 Ollama·LM Studio 같은 로컬 OpenAI 호환 서버로 돌릴 수 있습니다.

</details>

<details><summary><strong>얼마나 내려받고, 메모리는 얼마나 필요한가요?</strong></summary>

<br>

> 저사양 구성은 모델 약 1.2GB, 메모리 8GB에서 동작합니다. 표준 구성(고정확도 변환·참석자·단어 싱크·스마트 검색)은 약 4.6GB이며 메모리 16GB를 권장합니다. 전체 모델은 약 5.7GB입니다. 앱 DMG는 순수 Rust 코어로 전환해 약 70MB입니다. 변환 엔진 하나만 먼저 받고 나머지는 모델 화면에서 나중에 추가할 수 있습니다.

</details>

<details><summary><strong>회의에 봇이 들어가나요?</strong></summary> <!-- words-ok -->

<br>

> 아니요. 봇이 참여하지 않습니다. Tractus는 내 마이크와 화상 통화 시 Mac에서 나오는 소리(시스템 소리)를 로컬에서 녹음합니다. 녹음 사실은 참석자에게 미리 알려 주세요.

</details>

<details><summary><strong>노트와 녹음 파일은 어디에 있나요?</strong></summary>

<br>

> `~/Tractus/meetings/` 아래 노트마다 폴더 하나로 저장됩니다(압축 오디오, `transcript.json`, Markdown, 자막, 요약). 모델은 따로 경로를 지정하지 않으면 앱 설정 폴더(`~/Library/Application Support/dev.tractus.app/models`)에 보관됩니다. API 키는 같은 설정 폴더의 공급자별 파일(`0600` 권한)에만 저장하며 노트 폴더에는 두지 않습니다.

</details>

<details><summary><strong>AI 에이전트(MCP)는 무엇을 보고 할 수 있나요?</strong></summary>

<br>

> MCP 서버와 Claude Code 플러그인은 내 Mac에서 실행되며 노트 폴더만 읽습니다. 도구 6개는 읽기 전용(상태·검색·목록·대화 내용·요약·할 일)이고, `save_summary` 1개만 검증 후 요약을 저장합니다. MCP 서버는 외부 AI 모델을 직접 호출하지 않으며 API 키도 받지 않습니다. 다만 에이전트가 읽은 내용은 해당 에이전트의 AI 공급자로 전달될 수 있습니다.

</details>

<details><summary><strong>어떤 언어를 알아듣나요?</strong></summary>

<br>

> 변환 엔진이 언어를 자동 감지합니다. 한국어, 영어, 한영 혼용 발화는 물론 중국어·일본어 등 Qwen3-ASR이 지원하는 언어를 처리합니다. 제품명이나 사람 이름은 사전에 등록하면 인식 정확도가 높아집니다. 앱 UI는 한국어와 영어를 지원합니다.

</details>

<details><summary><strong>Windows나 Intel Mac에서도 되나요?</strong></summary>

<br>

> Windows는 **미리보기** 설치 파일(`Tractus_…_x64-setup.exe`, Windows 11 x64, 메모리 16GB 권장)을 [릴리스](https://github.com/sjoon21/Tractus/releases/latest)에서 제공합니다. 순수 Rust 코어와 ONNX Runtime(`ort`, Python 미포함)으로 동작하며 녹음·텍스트 변환·요약·택트·검색·내보내기를 쓸 수 있습니다. 참석자 구분·단어 싱크·목소리 프로필·실시간 변환·스마트 검색·캘린더·통화 감지는 아직 잠겨 있습니다([설치 안내 › Windows 미리보기](docs/setup.md#11-windows-미리보기)). Intel Mac은 지원하지 않습니다. macOS 온디바이스 모델은 Apple Silicon(MLX)이 필요합니다.

</details>

## 기술 스택 및 워크스페이스 구조

[![Rust][rust-badge]][rust-url] [![MLX][mlx-badge]][mlx-url] [![ONNX Runtime][ort-badge]][ort-url] [![Tauri][tauri-badge]][tauri-url] [![React][react-badge]][react-url] [![Tailwind][tailwind-badge]][tailwind-url] [![Swift][swift-badge]][swift-url] [![SQLite][sqlite-badge]][sqlite-url] [![MCP][mcp-badge]][mcp-url]

Tractus는 Python 런타임 없이 동작하는 순수 Rust 워크스페이스 + Tauri 2 데스크톱 앱입니다.

| 구성 요소 | 역할 |
| --- | --- |
| `crates/tractus-core` | 노트 저장소·파일 잠금·오디오/DSP 앞단·프롬프트·요약 템플릿·내보내기(DOCX/MD/SRT/VTT/CSV/ZIP)·Obsidian 연동·모델 레지스트리 |
| `crates/tractus-index` | SQLite FTS5 음절 bigram + `sqlite-vec` 하이브리드 검색 및 증분 색인 |
| `crates/tractus-llm` | OpenAI 호환 HTTP/SSE LLM 클라이언트, AI 워크플로, Upstage 임베딩, 이어받기 모델 다운로더 |
| `crates/tractus-mlx` | macOS Apple Silicon 로컬 추론(`mlx-c` 동적 FFI: Silero VAD, Qwen3-ASR/Embedding/Aligner, Whisper, Nemotron, CAM++) |
| `crates/tractus-onnx` | 크로스플랫폼·Windows ONNX Runtime(`ort`) 로컬 추론(Silero VAD, Qwen3-ASR, CAM++) |
| `crates/tractus-cli` | CLI 및 stdio JSON-RPC MCP 서버를 담은 단일 네이티브 `tractus` 바이너리 |
| `app/` | Tauri 2 데스크톱 셸(Rust 코어 프로세스 내 직결) + React 19 + TypeScript + Tailwind CSS v4 |
| `recorder/` | macOS Swift 녹음기(`tractus-rec`) 및 9명 이상 화자 헬퍼(`tractus-diar`), `recorder/win/` Rust WASAPI 녹음기 |

## 문서

| 문서 | 내용 |
| --- | --- |
| [설치 안내](docs/setup.md) | 설치 파일, 소스 빌드, 시스템 권한, 자동 업데이트, 문제 해결 |
| [사용법](docs/usage.md) | 노트 생성, 참석자 관리·대화 편집, 요약·택트, 단축키 |
| [AI 공급자와 키](docs/ai-services.md) | AI 공급자 설정, 기본 모델, 스마트 검색 옵션 |
| [에이전트 연동 (MCP)](docs/mcp.md) | Claude Code 플러그인, Codex·Antigravity 설정, MCP 도구 7종 |
| [동작 방식](docs/how-it-works.md) | 시스템 구성, 로컬 처리 및 외부 전송 데이터 흐름 |
| [Rust 코어 설계](docs/design/rust-core.md) | 순수 Rust 워크스페이스 구조, MLX/ONNX 백엔드, 번들 크기 |
| [모델과 라이선스](docs/models.md) | 모델 다운로드, 목록·라이선스, 선정 근거 |
| [CLI](docs/cli.md) | `tractus` 터미널 명령(변환·요약·질문·검색·내보내기) |
| [음성 인식 벤치마크](docs/benchmark.md) | Mac 한국어·영어 회의 모델 비교(Qwen3-ASR · Whisper · Nemotron) |
| [아키텍처](ARCHITECTURE.md) | 설계 결정, 변경 이력, 벤치마크 결과 |
| [앱 계약](docs/desktop.md) · [디자인 지침](app/DESIGN.md) | 데스크톱 앱 인터페이스 계약 및 화면 UI/UX 규칙 |
| [로드맵](docs/roadmap.md) | 진행 현황 및 알려진 한계 |
| [기여 안내](CONTRIBUTING.md) (영어) | 개발 환경, 테스트·Clippy 규칙, 커밋·PR 규칙 |

## 기여 및 문의

버그 제보와 기능 제안은 [GitHub Issues](https://github.com/sjoon21/Tractus/issues)에 남겨 주세요. 코드 기여는 [기여 안내](CONTRIBUTING.md)와 [행동 강령](CODE_OF_CONDUCT.md)을 먼저 확인해 주세요. 보안 취약점은 공개 이슈 대신 [SECURITY.md](SECURITY.md)의 비공개 채널로 제보해 주세요.

## 라이선스

[Apache License 2.0](LICENSE)을 따릅니다. 포함되거나 내려받는 각 AI 모델의 라이선스는 [NOTICE](NOTICE)와 [모델과 라이선스](docs/models.md)를 확인하세요.

<p align="right"><a href="#readme-top">맨 위로 ↑</a></p>

[release-shield]: https://img.shields.io/github/v/release/sjoon21/Tractus?style=for-the-badge&color=blue
[release-url]: https://github.com/sjoon21/Tractus/releases/latest
[ci-shield]: https://img.shields.io/github/actions/workflow/status/sjoon21/Tractus/ci.yml?branch=main&style=for-the-badge&label=CI
[ci-url]: https://github.com/sjoon21/Tractus/actions/workflows/ci.yml
[license-shield]: https://img.shields.io/badge/license-Apache--2.0-blue?style=for-the-badge
[license-url]: LICENSE
[macos-shield]: https://img.shields.io/badge/macOS-Apple_Silicon-000000?style=for-the-badge&logo=apple&logoColor=white
[setup-url]: docs/setup.md
[local-shield]: https://img.shields.io/badge/local--first-audio_stays_on_Mac-2ea44f?style=for-the-badge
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
