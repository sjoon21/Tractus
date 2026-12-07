# AI 공급자와 키

**한국어** · [English](en/ai-services.md)

요약, 노트 완성, 택트는 LLM API가 필요합니다. API 키가 없어도 녹음, 텍스트 변환, 스마트 검색, 내보내기는 모두 로컬에서 동작합니다.

- **앱 설정:** 설정 › `AI 요약·질문`에서 AI 공급자(Upstage·OpenAI·Claude·Gemini·직접 입력)를 고르고 공급자 주소·API 키·AI 모델을 입력한 뒤 `연결 테스트`를 누릅니다(입력한 내용을 먼저 저장합니다). 키는 공급자마다 앱 설정 폴더(macOS `~/Library/Application Support/dev.tractus.app/` `0600` 권한, Windows `%APPDATA%\dev.tractus.app\`)에만 저장하며 노트 폴더에는 남기지 않습니다.
  - 공급자 주소는 기본값이 채워져 있으며, OpenAI·직접 입력은 AI 모델 이름을 직접 적어야 하고 Gemini는 비워 두면 최신 Flash(`gemini-flash-latest`)를 씁니다.
  - `직접 입력`은 OpenAI와 호환되는 공급자(Ollama·vLLM·LM Studio·OpenRouter·사내 게이트웨이 등)용이며, 로컬 호스트(`localhost`·`127.0.0.1`·`::1`) 주소는 키 없이 쓸 수 있습니다.
  - 둘 이상 등록하면 요약 탭과 택트 입력창의 공급자 단추에서 그때그때 고를 수 있고(`기본으로 사용`으로 초기 공급자 지정), `AI 모델 목록 불러오기`로 공급자가 제공하는 모델 이름을 제안 목록으로 띄웁니다. API 키는 5자 이상이어야 저장됩니다.
- **터미널 (CLI):** 개발·CLI 환경에서는 저장소 루트 `.env.local`(git 제외)에 키를 둘 수 있습니다. 우선순위는 셸 환경변수 > `.env.local` > `.env`입니다. 연결은 아래 명령으로 확인합니다.

```bash
# .env.local
UPSTAGE_API_KEY=up_...
```

```bash
tractus llm test --provider claude
```

### 요약·결정 사항·할 일

공급자는 OpenAI 호환 API 키 방식만 지원합니다. `TRACTUS_LLM_PROVIDER`나 `--provider`로 공급자를 고르고, `TRACTUS_LLM_BASE_URL`로 주소를, `TRACTUS_LLM_MODEL`로 AI 모델을 바꿉니다. 공급자별 설정은 `UPSTAGE_`·`OPENAI_`·`ANTHROPIC_`·`GEMINI_` 뒤에 `BASE_URL`·`MODEL`을 붙인 환경변수를 씁니다(`.env.example`). 우선순위는 인수 > 전역 값(`TRACTUS_LLM_PROVIDER`가 그 공급자이거나 비었을 때만) > 공급자별 값 > 기본값입니다. 공급자가 제공하는 AI 모델 ID는 `tractus llm models --provider gemini`로 조회합니다.

| 공급자 | 키 | 기본 모델 | 비고 |
| --- | --- | --- | --- |
| `upstage` | `UPSTAGE_API_KEY` | `solar-pro4` | 요약·질의 검증 완료 |
| `openai` | `OPENAI_API_KEY` | 없음 (`--model` 필요) | 온도를 보내지 않음 (`gpt-5`·`o` 계열이 비기본 temperature 거절) |
| `claude` | `ANTHROPIC_API_KEY` | `claude-sonnet-5-5` | OpenAI 호환 엔드포인트 사용, 온도를 보내지 않음 |
| `gemini` | `GEMINI_API_KEY` | `gemini-flash-latest` (`gemini-2.5-flash` 404 회피용 별칭) | 주소 `https://generativelanguage.googleapis.com/v1beta/openai` |
| `custom` | `TRACTUS_LLM_API_KEY` (`localhost` 주소면 생략 가능) | 없음 (`TRACTUS_LLM_BASE_URL`·`--model` 필요) | OpenAI 호환 공급자 |
| `gemma-local` | 없음 (`localhost:11434`) | `gemma4:31b` | 로컬 서버(Ollama 등) 필요 |

`TRACTUS_LOCAL_ONLY=1`을 켜면 URL 호스트가 로컬 루프백(`localhost`·`127.0.0.1`·`::1`)이 아닌 외부 공급자 호출을 차단합니다. 구독형 CLI(`claude -p`, `codex exec`, `agy`)는 약관 문제로 공급자에 넣지 않습니다([ARCHITECTURE.md](../ARCHITECTURE.md) §0).

### 스마트 검색 임베딩 (100% 로컬)

스마트 검색은 외부 API를 호출하지 않고 로컬 임베딩 모델로만 동작합니다(과거 Upstage 원격 임베딩 `solar-embedding-2` 옵션은 `PR #163`에서 제거했습니다). API 키가 없어도, 오프라인에서도 의미 검색을 그대로 쓸 수 있습니다.

| 모델 (`TRACTUS_EMBED`) | 기본값 및 플랫폼 | 출력 차원 | 특징 |
| --- | --- | --- | --- |
| **KURE-v3** (`kure`) | **macOS(MLX 8-bit) · Windows(ONNX INT8) 기본/추천** | Matryoshka 1024차원 | 한국어 및 한영 혼용 회의 검색에 특화된 로컬 임베딩 |
| **Qwen3-Embedding 0.6B** (`qwen`) | macOS(MLX 8-bit) 선택 옵션 | 1024차원 | 용량(약 650MB)이 작고 다국어 범위가 넓은 경량 모델 |

- **모델 바꾸기:** 앱 설정 › `스마트 검색 엔진`에서 `KURE-v3 (추천)`과 `Qwen3-Embedding 0.6B (경량/다국어)`(macOS) 중 고르거나, CLI에서 `TRACTUS_EMBED=kure|qwen`을 넘깁니다. 모델을 바꾸면 `tractus-index`가 기존 벡터 테이블을 비우고 새 임베딩으로 자동 재색인합니다.
- 모델이 아직 설치되지 않았으면 키워드 일치(`SQLite FTS5` 음절 bigram)로 검색하며, 모델을 받은 뒤 `tractus index`를 돌리면 누락된 벡터를 채웁니다.
