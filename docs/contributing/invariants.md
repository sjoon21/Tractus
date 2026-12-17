# 세부 규칙과 불변식

[AGENTS.md](../../AGENTS.md)의 규칙을 영역별로 자세히 적은 문서다. 고치려는 영역의 절만 읽는다. 여기 적힌 내용도 AGENTS.md와 똑같이 지킨다.

## 앱 화면·문구·다국어 규칙

- **디자인:** 화면을 만들거나 고치기 전에 [app/DESIGN.md](../../app/DESIGN.md)를 읽는다. 새 CSS 파일·색 상수를 만들지 않고 `app/src/theme.css` 토큰과 `app/src/components/ui/` 부품을 쓴다. 화면 확인은 `pnpm --dir app dev` 중 `/preview.html`(가짜 데이터)에서 라이트·다크, 폭 900·1280·1600으로 한다.
- HTML 문자열 테스트가 `aria-disabled`·`disabled`를 찾으므로 클래스 이름에 쓰지 않고 `gated:`·`off:`를 쓴다.
- **UI 용어·금지어:** 사용자에게 보이는 문구(앱 UI·`aria-label`·토스트·내보내기·오류)를 고치기 전에 [WORDS.md](../../WORDS.md)를 읽고 커밋 전 `scripts/check_words.sh`를 돌린다. 출력이 없어야 통과다.
  - 화면의 대상은 `노트`다(`회의`는 `대면 회의` 등 현실 상황에만 쓰며 필요 시 줄 끝 `words-ok`). 코드·CLI·JSON의 `meeting`은 유지한다.
  - 화면에는 `대화 내용`·`텍스트로 변환`·`참석자`·`단어 싱크`·`사전`·`스마트 검색`을 쓰고 `전사`·`세그먼트`·`화자`·`색인`·`s0012`·`S1`은 노출하지 않는다.
- **다국어(`i18n`):**
  - 프런트엔드는 한국어 키 `t("…")` (`app/src/i18n.ts`)와 영어 번역표 `app/src/en/*.ts`로 관리한다(`app/src/i18n.test.ts` 검증, 예외는 `i18n-ok`).
  - Rust 백엔드는 `app/src-tauri/src/i18n.rs`(`t()`/`tv()`)와 `app/src-tauri/src/en.json`을 함께 맞춘다.
  - Windows 화면 문구 치환(`⌘` → `Ctrl+`, `이 Mac` → `이 컴퓨터`, `brew install` → `winget install`, `Trash` → `Recycle Bin` 등)은 `app/src/platform.ts`와 `app/src-tauri/src/i18n.rs`(`WINDOWS_WORDS`)에서 함께 관리한다(WORDS.md §8).

## 온디바이스 음성·화자·정렬·실시간 규칙

- **ASR 백엔드·모델 (`crates/tractus-core/src/models_registry.rs`):**
  - macOS(MLX): `asr-std`(`Qwen3-ASR-1.7B-8bit`), `asr-lite`(`Qwen3-ASR-0.6B-8bit`), `asr-ko-mix`(`BuzzASR-korean-mlx-8bit`, Whisper 계열), `asr-ko-univa`(`Qwen3-ASR-1.7B-ko-mlx-8bit`), `vad`(`silero-vad-v6`). `tractus models add`로 추가한 사용자 모델만 예외로 허용한다.
  - Windows(ONNX): `asr-std`(`voyagar/Qwen3-ASR-1.7B-onnx-int8`), `vad`(`istupakov/silero-vad-onnx`).
  - 새 엔진 계열이나 모델 목록 변경 시에는 한국어/영어 회의 지표([docs/benchmark.md](../benchmark.md) 기준)를 확인해 회귀 여부를 검증한 뒤 레지스트리에 반영한다.
- **ASR 파이프라인 불변식(`tractus-core/src/{asr,vad,itn}.rs`):**
  - 언어는 자동 감지(`language=None`)가 기본이다. `hotwords`는 최대 50개(`HOTWORDS_MAX`, Qwen 계열에만 적용)를 `일정 참석자 → --term → 사전(최근 추가 순) → 노트 낱말` 순으로 채우며, 1초 미만 청크는 제외하고 출력이 목록을 그대로 받아 적으면(`echoes_hotwords`) 그 청크만 hotwords 없이 재시도한다.
  - Silero VAD로 무음 지점에서 최대 30초 단위로 나누며, 반복 루프 감지 시 자동 재시도·접기로 붕괴를 막는다. 한국어 한자어 숫자 정규화는 `itn.rs`가 담당한다.
- **화자 분리 (macOS):** `Nemotron-3-Diarization`(`OpenMDW-1.1`, 최대 8명)을 ASR 전 1회 실행해 화자 전환 지점에서 청크를 나눈다. `--diarizer auto`(기본)에서는 8개 라벨을 모두 썼을 때만 Swift 헬퍼 `tractus-diar`(`FluidInference/speaker-diarization-coreml`, `CC-BY-4.0`)로 재실행한다. `FluidAudio` 패키지에는 `traits: []`를 유지하고 `espeak-ng` 사전 번들은 배포하지 않는다.
- **단어 싱크 (macOS):** `Qwen3-ForcedAligner-0.6B-8bit`와 자체 공백 토크나이저를 사용한다(`soynlp` 같은 LGPL-3 의존성 금지). **불변식:** `words`가 null이 아니면 `words[k].text == seg_text(s).split_whitespace()[k]`다. 원문 편집 시 `align.rs`로 시각을 함께 옮기며 최초 정렬본은 `words_asr`에 보존한다.
- **목소리 프로필 (`voices.rs`, macOS):** `3D-Speaker CAM++ zh_en ONNX`를 macOS에서는 `tractus-mlx/src/onnx_mlx/`가 MLX로 직접 실행한다(`libonnxruntime.dylib`를 macOS 앱에 번들하지 않는다). 등록 벡터는 `$TRACTUS_HOME/voices.json`(POSIX `0600`)에만 두며 노트 폴더·프롬프트·색인·내보내기·MCP·로그로 내보내지 않는다. `--consent` 없는 등록은 금지하며, `suggested` 이름은 `summarize::clean_owners`·내보내기·UI에서 확정 이름(`name`)으로 취급하지 않는다.
- **실시간 변환 미리보기 (`live.rs`, macOS):** `Qwen3-ASR 0.6B`와 Silero VAD만 사용하며 노트에는 아무것도 저장하지 않는다(정식 변환은 녹음 종료 뒤 배치 파이프라인이 생성). `mcp_live`(기본 꺼짐)를 켰을 때만 확정된 줄을 `recordings/.live-<녹음 id>.jsonl`(`0600`)에 두고 녹음이 끝나면 지운다(`live_share.rs`). 물리 메모리 16 GB 미만에서는 `--force` 없이 거부한다.

## 데이터·잠금·노트·경로 규칙

- **노트 동시성 잠금:** 기존 `transcript.json`을 수정하는 모든 경로는 `store::note_lock(dir)`(`<노트>/.lock`) 안에서 읽고 쓴다. 긴 연산(임베딩·정렬)은 잠금 밖에서 끝낸 뒤 잠금 안에서 최신 노트를 다시 읽어 합친다. 완료된 노트에 남은 `.job.json`·`.chunks.jsonl`은 `transcript.json`이 우선한다.
- **표시 텍스트 불변식:** 출력·프롬프트·색인·내보내기는 항상 `store::seg_text(s)`(`corrected_text` 우선, 없으면 `text`)를 사용한다. 원문 `text`는 덮어쓰지 않는다.
- **메모·추가·변환 분리·정리:**
  - 글만 있는 노트(`kind: "memo"`)와 녹음 노트의 `memo` 블록(`m####`, `memo_seq`)은 항상 `store::memo_lines` / `store::memo_segments`로 읽는다. `m####`는 ASR `s####`와 분리된 번호 공간과 `source: "memo"`를 사용한다.
  - `--append-to`(`attach.rs`)는 `kind: "memo"` 노트만 허용하며 멱등성을 유지한다. `deferred.rs`의 변환 전 노트(`state: "recorded"`)는 `segments: []`·`asr` 없음 상태를 전제하므로 소비자는 `asr` 필드를 직접 가정하지 않는다.
  - 정리 키(`favorite`, `tags`, `folder`, `folders.json`) 변경만으로는 `updated_at`을 올리지 않는다. 제목 변경은 `tractus note title`만 사용한다.
  - **노트 삭제는 앱 UI 전용이다.** 휴지통 이동만 허용하며(`app/src-tauri/src/removal.rs`), `tractus delete` CLI나 MCP 삭제 도구는 만들지 않는다.
- **설정 및 경로 (`app/src-tauri/src/{paths,settings}.rs`):** `settings.json`은 `patch_settings`로만 원자적 병합 저장한다. `Automatic`으로 찾은 바이너리 경로는 설정에 저장하지 않고 사용자 직접 입력만 기록한다.
- **커밋 금지 데이터:** `models/`, `data/` (특히 재배포 금지 AI Hub 전사 `data/aihub-meeting/`)는 `.gitignore` 상태를 유지하고 AI Hub 전사 텍스트를 커밋·로그·원격 LLM에 보내지 않는다.

## 스마트 검색 및 로컬 임베딩 (`KURE-v3` · `Qwen3-Embedding`)

- **완전 로컬 검색 (외부 API 임베딩 없음):** Upstage 원격 임베딩(`solar-embedding-2`, `TRACTUS_EMBED=upstage`)은 PR #163에서 제거했다. 검색·색인·MCP 경로로 LLM API 키나 노트 본문이 외부로 전송되지 않으며, `Settings::child_env`도 키 없이 `TRACTUS_EMBED`만 전달한다.
- **지원 로컬 임베딩 (`crates/tractus-core/src/embed.rs`, `EMBED_DIM = 1024`):**
  - `kure` (**기본/추천**, KURE-v3 Matryoshka 1024차원): macOS `voyagar/KURE-v3-mlx-8bit` (`tractus-mlx/src/kure_embed.rs`), Windows `voyagar/KURE-v3-onnx-int8` (`tractus-onnx/src/kure_embed.rs`).
  - `qwen` (macOS 선택 경량/다국어): `mlx-community/Qwen3-Embedding-0.6B-8bit` (`tractus-mlx/src/qwen3_embed.rs`).
- **선택 규약:** 앱 설정 `settings.json`의 `embedding_model` (`"kure" | "qwen"`) 및 환경변수 `TRACTUS_EMBED=kure|qwen`으로 고른다(알 수 없는 값이나 레거시 `"local"`·`"upstage"` 값은 `"kure"`로 해석한다). 모델 ID·revision·차원이 바뀌면 `tractus-index`가 `chunks_vec`을 자동으로 다시 만든다.
- **하이브리드 검색 및 라이선스:** `tractus-index`는 한국어 음절 bigram `SQLite FTS5`와 `sqlite-vec` 코사인을 strict 우선 + 가중 RRF(`k=60`, 벡터 가중 `0.3`)로 결합한다. `mlx-embeddings`(GPL-3)·`Kiwi`(LGPL-3) 등 copyleft 런타임 의존성은 금지한다(Windows 설치본이 별도 프로세스로만 실행하는 LGPL-2.1+ `bin\ffmpeg.exe` 하나만 예외: `scripts/build_ffmpeg_windows.sh`, `--enable-gpl`/`--enable-nonfree`/`--enable-version3` 금지).

## LLM · 프라이버시 · 플러그인 규칙

- **LLM 공급자 (`crates/tractus-llm`):** 목록·기본 주소·키 규칙·요청 방식의 원본은 `assets/providers.json` 하나이며 Rust와 화면이 함께 읽는다. 연결 방식은 **공급자마다 공식 문서가 허용하는 것만** 쓴다. Python/LiteLLM은 추가하지 않는다.
  - **API 키:** 모든 공급자의 기본 방식이다. OpenRouter는 공식 OAuth(PKCE)로도 키를 받는다(`signin.rs`). 받은 키는 다른 키와 같은 파일에만 둔다.
  - **Claude 구독:** 앱이 Claude.ai 로그인을 제공하거나 구독 계정으로 요청을 보내지 않는다([공식 문서](https://code.claude.com/docs/en/legal-and-compliance)). Claude는 API 키와 MCP로 연결한다.
  - **ChatGPT 요금제:** OpenAI의 [Sign in with ChatGPT](https://developers.openai.com/siwc/token-sharing-open-source) 공식 흐름(개인이 자기 컴퓨터에서 돌리는 오픈소스 앱)으로만 쓴다. Codex의 client ID나 `chatgpt.com/backend-api`를 쓰지 않는다. 요청은 `POST https://api.openai.com/v1/responses`에 `store: false`·`stream: true`로만 보내고, `temperature`·`max_output_tokens`처럼 받지 않는 값은 넣지 않으며, `response.completed`가 와야 끝난 것으로 본다(`crates/tractus-llm/src/{chatgpt,wire}.rs`).
  - **ChatGPT 토큰:** 앱 설정 폴더의 `chatgpt.json`(`0600`)에만 두고 공급자 주소를 바꿔도 다른 곳으로 보내지 않는다. 갱신은 한 번에 하나씩 하고(`app/src-tauri/src/chatgpt.rs`), 통신 오류만으로 로그아웃하지 않는다. 로컬 전용 모드에서는 갱신하지 않는다. ID 토큰은 서명·발급자·대상·만료·nonce를 모두 확인한다.
  - **다른 도구의 로그인:** `~/.codex/auth.json`, Claude Code 자격 증명 같은 파일을 읽거나 복사하지 않는다. `agy`는 약관 때문에 공급자로 호출하지 않는다.
  - **MCP:** Claude Code·Codex 설정은 사용자가 화면에서 연결을 누르고 바뀔 내용을 확인한 뒤에만 고친다.
- **프로토콜·보안 규칙:**
  - `reqwest` + `rustls`를 쓰며 HTTP `3xx` 리다이렉트는 따라가지 않는다. 회사망 프록시/인증서 환경 때문에 시스템 루트 인증서 신뢰를 유지한다.
  - `Claude` 및 `OpenAI` 일부 계열 제약으로 `Provider::temperature`가 `None`인 공급자는 temperature를 보내지 않고, 나머지는 `0.2`를 보낸다.
  - Ollama는 `/v1`로 문맥 크기를 정할 수 없고 넘친 앞부분을 조용히 지우므로 `/api/chat`에 `num_ctx`와 `truncate: false`를 보낸다. OpenRouter에는 `data_collection: deny`를 보내고, 200 응답 안의 `error`도 오류로 다룬다.
  - `TRACTUS_LOCAL_ONLY`는 공급자 이름이 아니라 파싱된 호스트가 정확히 `localhost`·`127.0.0.1`·`::1`인지 검사한다. Ollama의 `-cloud`·`:cloud` 모델은 이 Mac 주소로 불러도 막는다(Rust `llm_key.rs`·`crates/tractus-llm`·UI `llmKey.ts` 동기화).
  - API 키는 앱 설정 폴더(`llm_key`, `llm_key.<공급자>`, POSIX `0600`)에만 저장하고 `$TRACTUS_HOME`·`settings.json`·webview·로그·오류 문구에 남기지 않는다. 키·주소 주입은 LLM 호출 명령(`summarize`, `ask`, `polish`, `llm_test` `30s`/`TEST_MAX_TOKENS=256`, `llm_models`)에만 한정한다.
- **프롬프트·요약·택트 불변식:**
  - 프롬프트와 기본 요약 유형은 `crates/tractus-core/assets/{prompts,templates}/`를 원본으로 둔다.
  - 모든 추출 항목은 유효한 `segment_ids`가 필수이며, `clean_owners`가 미확정 화자 라벨(`S1`, `참석자 1`)을 제거하고 `ask`가 근거 없는 인용을 걸러낸다.
- **Claude Code 플러그인 (`plugins/tractus/`, `.claude-plugin/marketplace.json`):** `bin/tractus-mcp`가 stdio JSON-RPC 서버를 띄운다(stdout에 로그 출력 금지, 작업 폴더를 `cd "$TRACTUS_HOME"`로 격리). 릴리스 시 `plugin.json` 버전을 앱과 맞춘다. MCP 서버는 읽기 7개 + `save_summary` 1개만 제공하며 API 키를 받지 않는다.
- **AI 앱 연결 (`app/src-tauri/src/connect.rs`):** 사용자가 바뀔 파일을 확인한 뒤에만 고친다. Claude Code·Codex는 각자의 `mcp add`/`mcp remove`로, Claude 데스크톱 앱은 `mcpServers.tractus`만 고친다. 읽을 수 없는 설정 파일은 고치지 않는다. 등록 명령은 `tractus mcp --app`이고, 디스크 이미지에서 실행 중이면 등록하지 않는다.
- **노트 링크 (`app/src-tauri/src/links.rs`):** `tractus://note/<id>[?line=…]`은 노트를 여는 일만 한다. 형식이 정확히 맞지 않으면 무시한다.

## 모델 레지스트리 · 번들 · 업데이트 · Windows 규칙

- **단일 모델 레지스트리 (`crates/tractus-core/src/models_registry.rs`):** `mac_models`, `windows_models`, `capabilities`가 모든 모델·프리셋(`required`·`standard`·`lite`·`all`)·기능 잠금(`missing: ["platform"]` 포함)의 원본이다. `tractus models prune`은 등록 모델 폴더 모양만 지우며 `$TRACTUS_HOME` 노트 폴더는 절대 지우지 않는다.
- **메뉴 막대·미니 녹음 창 (`app/src-tauri/src/{tray,mini}.rs`):** 상태·메뉴만 Rust가 그리고 녹음 시작·종료·북마크 동작은 화면(`tray-action`)과 동일 경로를 탄다.
- **Pure Rust 번들 (Python 0개):**
  - macOS (`scripts/build_app_bundle.sh`, `scripts/make_dmg.sh`): `Tractus.app/Contents/Resources/runtime/bin/tractus`, `runtime/lib/{libmlxc.dylib,libmlx.dylib,mlx.metallib}`, `bin/tractus-rec`(선택 `tractus-diar`). `install_name_tool`로 `@loader_path` 상대 경로만 남긴다(`otool -L` 외부 Homebrew 경로 금지).
  - Windows (`scripts/build_windows_bundle.sh`): `runtime/tractus.exe`, 고정 버전 `onnxruntime.dll`, `bin/tractus-rec.exe`(`recorder/win/`), LGPL `bin/ffmpeg.exe` + `licenses/ffmpeg/`.
  - 번들 변경 시 저장소 밖 `/tmp` 등에서 `env -i`로 실행 검증하고 CI `.github/workflows/{bundle-smoke,windows-bundle}.yml`을 확인한다.
- **인앱 업데이트 및 릴리스:** macOS 번들에서만 `Tauri updater`를 켠다(자동 설치 금지, `scripts/release.sh` + `~/.tauri/tractus.key` 서명, 또는 손으로 돌리는 `.github/workflows/release.yml` + Secrets `TAURI_SIGNING_PRIVATE_KEY`). 릴리스마다 `docs/releases/v<버전>.md`를 함께 올린다(`tests/test_releases_page.py` 검증).
- **Windows 지원 (`docs/windows/README.md`, `recorder/win/`):** `tractus-rec.exe`는 Swift `tractus-rec`과 `docs/desktop.md` §1 계약을 공유한다(`recorder/win/tests/contract.rs`). Windows ONNX는 `vad`, `asr-std`, `KURE-v3` 스마트 검색을 지원하며 macOS 동작에 회귀가 없어야 한다.
