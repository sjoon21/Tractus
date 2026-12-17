# Tractus 아키텍처

Tractus는 로컬에서 돌아가는 메모·노트·녹음 앱이다. 녹음, 텍스트 변환, 저장, 검색은 기기 안에서 하고, AI 요약·노트 완성·택트만 사용자가 고른 AI 공급자를 부른다.

이 문서는 지금의 구조만 적는다. 바뀌면 같은 PR에서 고치고, 바꾼 이유는 커밋과 PR에 적는다. 지난 기록은 [docs/history/](docs/history/README.md)에 있다.

## 구성

```text
┌───────────────────────── 사용자 기기 ─────────────────────────┐
│  tractus-rec(녹음) ─▶ 트랙 파일                                │
│                          │                                     │
│  FFmpeg(16 kHz mono) ─▶ VAD ─▶ 화자 분리(macOS) ─▶ ASR ─▶ 정렬 │
│                                                        │       │
│  $TRACTUS_HOME/meetings/<노트>/  ◀─────────────────────┘       │
│          │                                                     │
│          ▼                                                     │
│  index.sqlite (FTS5 + sqlite-vec) ◀─ 로컬 임베딩               │
│          │                                                     │
│          ├─▶ Tauri 앱 (프로세스 안에서 직접 호출)               │
│          └─▶ tractus CLI · MCP 서버(stdio) ─▶ MCP 클라이언트    │
└──────────┬─────────────────────────────────────────────────────┘
           │ 요약·노트 완성·택트를 실행할 때 필요한 텍스트만
           ▼
   사용자가 고른 AI 공급자 (원격 또는 로컬 서버)
```

| 경로 | 역할 |
| --- | --- |
| `crates/tractus-core` | 노트 저장·잠금, 음성 앞단, 프롬프트, 내보내기, 임베딩 규약, 모델 목록 |
| `crates/tractus-index` | SQLite FTS5 음절 bigram + `sqlite-vec` 검색과 질문 근거 수집 |
| `crates/tractus-llm` | OpenAI 호환 HTTP/SSE 클라이언트, AI 작업 흐름, 모델 내려받기 |
| `crates/tractus-mlx` | macOS Apple Silicon 추론 (`mlx-c`를 실행 중에 불러온다) |
| `crates/tractus-onnx` | Windows 추론 (ONNX Runtime을 실행 중에 불러온다) |
| `crates/tractus-cli` | `tractus` 실행 파일: CLI와 stdio MCP 서버 |
| `app/src-tauri` · `app/src` | Tauri 2 백엔드와 React 화면 |
| `recorder/` · `recorder/win/` | macOS Swift 녹음기와 Windows Rust 녹음기 |

앱은 저장·검색·AI 호출을 프로세스 안에서 한다. 녹음과 오래 걸리는 변환(`transcribe`, `align`, `live`)만 하위 프로세스로 돌려, 변환이 멈추거나 죽어도 앱과 녹음이 살아 있다.

## 결정과 이유

| 결정 | 이유 |
| --- | --- |
| 노트는 일반 파일이 원본이고 SQLite는 다시 만들 수 있는 캐시다 | 다른 도구로 바로 열 수 있고, 색인이 깨져도 잃는 것이 없다 |
| 음성 인식과 임베딩은 기기에서만 돈다 | 녹음과 노트 본문이 사용자의 선택 없이 나가지 않는다 |
| 추론은 macOS MLX, Windows ONNX Runtime으로 나눈다 | 앞단과 규칙은 `tractus-core`가 공유하고 텐서 실행만 다르다 |
| 화자 분리는 ASR 전에 노트 전체로 한 번 돈다 | 마이크 하나로 녹음한 대면 회의도 나눌 수 있고, 화자가 바뀌는 곳에서 구간을 끊는다 |
| 키워드가 모두 맞은 결과를 먼저 두고 나머지를 가중 RRF로 붙인다 | 같은 가중치로 섞으면 노트가 길 때 벡터 잡음이 정확한 결과를 밀어낸다 |
| 한국어 검색은 음절 bigram을 쓴다 | `trigram`은 두 글자 질의를 못 찾고, 형태소 분석기는 라이선스가 맞지 않는다 |
| AI 연결은 공급자마다 공식으로 허용한 방식만 쓴다 | API 키, 공식 로그인, MCP 중 무엇이 되는지는 공급자 정책이 정한다 |
| MCP 서버는 AI를 부르지 않고 키도 받지 않는다 | 연결한 클라이언트가 자기 계정으로 생각하고, Tractus는 노트를 찾아 줄 뿐이다 |

## 자세한 문서

| 주제 | 문서 |
| --- | --- |
| 깨면 안 되는 규칙 | [docs/contributing/invariants.md](docs/contributing/invariants.md) |
| 노트 파일 형식 (`transcript.json`) | [docs/design/transcript-schema.md](docs/design/transcript-schema.md) |
| 앱·명령·녹음기 사이의 계약 | [docs/desktop.md](docs/desktop.md) |
| 크레이트 설계 | [docs/design/rust-core.md](docs/design/rust-core.md) |
| 기능별 설계 | [docs/design/](docs/design/) |
| 모델과 라이선스 | [docs/models.md](docs/models.md) · [NOTICE](NOTICE) |
| MCP 연결 | [docs/mcp.md](docs/mcp.md) |
| Windows | [docs/windows/README.md](docs/windows/README.md) |
| 할 일 | [docs/roadmap.md](docs/roadmap.md) |
