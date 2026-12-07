# 동작 방식

**한국어** · [English](en/how-it-works.md)

노트는 로컬 기기의 폴더에 일반 파일로 남고, 녹음·텍스트 변환·스마트 검색·(macOS) 참석자 구분은 모두 기기 안에서 순수 Rust로 실행됩니다. 요약을 만들거나 택트에게 질문할 때만 필요한 대화가 사용자가 고른 AI 공급자로 전달됩니다. 설계 결정과 변경 이력의 원본은 [ARCHITECTURE.md](../ARCHITECTURE.md)와 [docs/design/rust-core.md](design/rust-core.md)입니다.

## 구성

```mermaid
flowchart TB
    subgraph Local["로컬 기기 (macOS · Windows)"]
        App["Tauri 앱<br/>React UI + 순수 Rust 백엔드"]
        Rec["녹음 프로그램<br/>macOS Swift · Windows WASAPI"]
        Core["순수 Rust 코어<br/>tractus-core · tractus-index · tractus-llm"]
        ML["온디바이스 ML<br/>macOS MLX · Windows ONNX"]
        Files[("노트 폴더<br/>~/Tractus/meetings")]
        DB[("SQLite<br/>FTS5 + sqlite-vec")]
        MCP["MCP 서버<br/>tractus mcp"]
    end
    LLM["LLM API<br/>(OpenAI 호환 · 로컬 서버 가능)"]
    Agents["Claude Code · Codex · MCP 클라이언트"]

    App -- "하위 프로세스" --> Rec
    App -- "프로세스 내 직접 호출 /<br/>변환 작업 CLI" --> Core
    Core --> ML
    Core --> Files
    Core --> DB
    MCP --> DB
    MCP --> Files
    Agents -- "stdio JSON-RPC" --> MCP
    Core -. "요약·노트 완성·택트 때만<br/>필요한 텍스트" .-> LLM
```

- 앱의 Rust 백엔드가 저장소 편집·색인 검색·AI 호출·모델 관리를 프로세스 안에서 직접 실행하며, 녹음(`tractus-rec` / `tractus-rec.exe`)과 장시간 변환 작업만 별도 프로세스로 실행합니다(macOS 9명 이상 참석자 구분 도우미 `tractus-diar`는 `recorder/diar/` Swift 패키지입니다).
- macOS(Apple Silicon)에서는 `tractus-mlx`(`mlx-c` 동적 로드), Windows(x64)에서는 `tractus-onnx`(`onnxruntime.dll` 동적 로드)가 모델 추론을 담당합니다. Python 런타임은 포함하지 않습니다.

## 무엇이 기기에 남고, 무엇이 나가는가

| 데이터 | 처리 위치 | 외부로 나가는가 |
| --- | --- | --- |
| 오디오 | 녹음, 텍스트 변환, 참석자 구분(macOS), 단어 싱크(macOS) 모두 로컬 기기 | 나가지 않습니다 |
| 대화 내용, 노트, 메모 | `~/Tractus/meetings/` | 요약·노트 완성·택트 질문 때만 필요한 부분 전송 (아래) |
| 스마트 검색 색인 및 임베딩 | 로컬 SQLite (`~/Tractus/.tractus/index.sqlite`) | 나가지 않습니다. macOS·Windows 모두 로컬 `KURE-v3` (macOS는 `Qwen3-Embedding 0.6B` 선택 가능)로 직접 계산합니다 |
| 참석자 목소리 프로필 (macOS) | `~/Tractus/voices.json` (`0600`) | 나가지 않습니다. 검색·요약·택트 질문에도 쓰지 않습니다 |
| 요약·노트 완성 요청 | 사용자가 고른 AI 공급자 | 노트 제목, 참석자 이름, 대화 내용(메모 포함), 요약 지침 |
| 택트에게 하는 질문 | 사용자가 고른 AI 공급자 | 질문, 최근 대화, 근거 대화(노트 범위는 해당 노트 내용, 전체 범위는 검색 상위 8개 및 앞뒤 대화). 검색 결과가 없으면 LLM을 호출하지 않습니다 |
| 모델·앱 업데이트 받기 | Hugging Face / GitHub Releases | 내려받을 때만 인터넷을 씁니다 |

- API 키는 앱 설정 폴더(macOS `~/Library/Application Support/dev.tractus.app/` `0600`, Windows `%APPDATA%\dev.tractus.app\`) 또는 개발용 `.env.local`에만 저장하며, 노트 폴더·로그·커밋·MCP 프로세스에는 남기지 않습니다.
- `TRACTUS_LOCAL_ONLY=1` (`--local-only`)을 켜면 원격 LLM 전송을 차단하고 로컬 호스트(`localhost`·`127.0.0.1`·`::1`)에 연결된 서버만 허용합니다.
