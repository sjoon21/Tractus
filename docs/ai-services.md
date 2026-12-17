# AI 공급자와 키

**한국어** · [English](en/ai-services.md)

요약, 노트 완성, 택트는 LLM API가 필요합니다. API 키가 없어도 녹음, 텍스트 변환, 스마트 검색, 내보내기는 모두 로컬에서 동작합니다.

- **앱 설정:** 설정 › `AI 요약·질문`에서 AI 공급자를 고르고 공급자 주소·API 키·AI 모델을 입력한 뒤 `연결 테스트`를 누릅니다(입력한 내용을 먼저 저장합니다). 키는 공급자마다 앱 설정 폴더(macOS `~/Library/Application Support/dev.tractus.app/` `0600` 권한, Windows `%APPDATA%\dev.tractus.app\`)에만 저장하며 노트 폴더에는 남기지 않습니다.
  - 공급자 주소는 기본값이 채워져 있으며, OpenAI·직접 입력은 AI 모델 이름을 직접 적어야 하고 Gemini는 비워 두면 최신 Flash(`gemini-flash-latest`)를 씁니다.
  - **OpenRouter:** `OpenRouter로 로그인`을 누르면 브라우저에서 허용한 뒤 키가 자동으로 저장됩니다. 키를 직접 넣어도 됩니다. 요청마다 사용자 데이터를 수집하는 곳을 빼 달라고 지정합니다(`data_collection: deny`).
  - **ChatGPT (미리보기 단계):** `ChatGPT로 계속하기`를 누르고 브라우저에서 허용하면 Plus·Pro 요금제의 사용량으로 요약하고 질문합니다. API 키가 필요 없습니다. 사용량과 한도는 [ChatGPT 설정](https://chatgpt.com/settings/usage)에서 관리합니다. 로그인 정보는 앱 설정 폴더의 `chatgpt.json`에만 저장합니다. OpenAI가 아직 미리보기로 제공하는 기능이라 바뀔 수 있습니다.
  - **이 Mac의 AI:** Ollama와 LM Studio가 켜져 있으면 설정에 `실행 중`으로 나타납니다. 키는 필요 없고 AI 모델만 고르면 됩니다. Ollama는 노트 길이에 맞춰 문맥 크기를 늘려 부르며, 그래도 넘치면 앞부분을 몰래 자르지 않고 오류로 알립니다.
  - **OpenAI 호환 서버:** vLLM·사내 게이트웨이 같은 서버를 이름을 붙여 여러 개 등록할 수 있습니다. 로컬 호스트(`localhost`·`127.0.0.1`·`::1`) 주소는 키 없이 쓸 수 있습니다.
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

`TRACTUS_LLM_PROVIDER`나 `--provider`로 공급자를 고르고, `TRACTUS_LLM_BASE_URL`로 주소를, `TRACTUS_LLM_MODEL`로 AI 모델을 바꿉니다. 공급자별 설정은 `UPSTAGE_`·`OPENAI_`·`ANTHROPIC_`·`GEMINI_`·`OPENROUTER_`·`OLLAMA_`·`LMSTUDIO_` 뒤에 `BASE_URL`·`MODEL`을 붙인 환경변수를 씁니다(`.env.example`). 우선순위는 인수 > 전역 값(`TRACTUS_LLM_PROVIDER`가 그 공급자이거나 비었을 때만) > 공급자별 값 > 기본값입니다. 공급자가 제공하는 AI 모델 ID는 `tractus llm models --provider gemini`로 조회합니다.

| 공급자 | 키 | 기본 모델 | 비고 |
| --- | --- | --- | --- |
| `upstage` | `UPSTAGE_API_KEY` | `solar-pro4` | 요약·질의 검증 완료 |
| `openai` | `OPENAI_API_KEY` | 없음 (`--model` 필요) | 온도를 보내지 않음 (`gpt-5`·`o` 계열이 비기본 temperature 거절) |
| `claude` | `ANTHROPIC_API_KEY` | `claude-sonnet-5-5` | OpenAI 호환 엔드포인트 사용, 온도를 보내지 않음 |
| `gemini` | `GEMINI_API_KEY` | `gemini-flash-latest` (`gemini-2.5-flash` 404 회피용 별칭) | 주소 `https://generativelanguage.googleapis.com/v1beta/openai` |
| `openrouter` | `OPENROUTER_API_KEY` | 없음 (`--model` 필요) | 온도를 보내지 않음. 구조화 출력을 지원하는 AI 모델만 목록에 보임 |
| `chatgpt` | 앱에서 로그인 (터미널은 `CHATGPT_ACCESS_TOKEN`) | 없음 (`--model` 필요) | Responses 주소로만 보냄. 온도를 보내지 않음 |
| `ollama` | 없음 (인증을 켰으면 `OLLAMA_API_KEY`) | 없음 (`--model` 필요) | 주소 `http://localhost:11434/v1`, 대화는 Ollama 고유 주소 `/api/chat`로 보냄 |
| `lmstudio` | 없음 (인증을 켰으면 `LMSTUDIO_API_KEY`) | 없음 (`--model` 필요) | 주소 `http://localhost:1234/v1`. 문맥 크기는 LM Studio에서 정함 |
| `custom` | `TRACTUS_LLM_API_KEY` (`localhost` 주소면 생략 가능) | 없음 (`TRACTUS_LLM_BASE_URL`·`--model` 필요) | OpenAI 호환 공급자 |
| `gemma-local` | 없음 (`localhost:11434`) | `gemma4:31b` | 로컬 서버(Ollama 등) 필요 |

`TRACTUS_LOCAL_ONLY=1`을 켜면 URL 호스트가 로컬 루프백(`localhost`·`127.0.0.1`·`::1`)이 아닌 외부 공급자 호출을 차단합니다. Ollama의 클라우드 모델(`…-cloud`, `…:cloud`)은 이 Mac 주소로 부르더라도 밖으로 나가므로 함께 막습니다. 앱이 AI를 부르는 방식은 API 키, ChatGPT 로그인, 로컬 서버입니다. Claude Code·Codex 같은 도구는 [MCP](mcp.md)로 연결해 각자의 계정으로 노트를 읽게 할 수 있습니다.

### 스마트 검색 임베딩 (100% 로컬)

스마트 검색은 외부 API를 호출하지 않고 로컬 임베딩 모델로만 동작합니다(과거 Upstage 원격 임베딩 `solar-embedding-2` 옵션은 `PR #163`에서 제거했습니다). API 키가 없어도, 오프라인에서도 의미 검색을 그대로 쓸 수 있습니다.

| 모델 (`TRACTUS_EMBED`) | 기본값 및 플랫폼 | 출력 차원 | 특징 |
| --- | --- | --- | --- |
| **KURE-v3** (`kure`) | **macOS(MLX 8-bit) · Windows(ONNX INT8) 기본/추천** | Matryoshka 1024차원 | 한국어 및 한영 혼용 회의 검색에 특화된 로컬 임베딩 |
| **Qwen3-Embedding 0.6B** (`qwen`) | macOS(MLX 8-bit) 선택 옵션 | 1024차원 | 용량(약 650MB)이 작고 다국어 범위가 넓은 경량 모델 |

- **모델 바꾸기:** 앱 설정 › `스마트 검색 엔진`에서 `KURE-v3 (추천)`과 `Qwen3-Embedding 0.6B (경량/다국어)`(macOS) 중 고르거나, CLI에서 `TRACTUS_EMBED=kure|qwen`을 넘깁니다. 모델을 바꾸면 `tractus-index`가 기존 벡터 테이블을 비우고 새 임베딩으로 자동 재색인합니다.
- 모델이 아직 설치되지 않았으면 키워드 일치(`SQLite FTS5` 음절 bigram)로 검색하며, 모델을 받은 뒤 `tractus index`를 돌리면 누락된 벡터를 채웁니다.
