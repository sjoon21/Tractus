# WORDS — 사용자에게 보이는 말

Tractus 화면과 내보낸 문서에는 제품의 말만 쓴다. `전사`·`세그먼트`·`화자`·`색인` 같은 엔지니어링 용어는 코드·CLI·개발 문서에만 남긴다. 사용자에게 보이는 문구를 새로 쓰거나 고칠 때는 이 문서의 용어표와 문구를 따르고, 커밋 전에 [금지어 검사](#5-금지어-검사)를 돌린다.

## 1. 원칙

### 누가 읽나

노트를 쓰고 소리를 녹음해 텍스트로 바꿔 다시 찾는 사람이 읽는다. 음성 인식·검색 구조를 모르는 사람이라고 가정한다. 화면은 "무엇이 일어나는가"와 "사용자가 무엇을 하면 되는가"만 말한다.

### 문체

| 종류 | 문체 | 예 |
| --- | --- | --- |
| 문장 (안내·오류·확인 대화상자·토스트) | 합니다체 평서문, 마침표 생략 가능 | `인식된 대화가 없어 요약할 수 없습니다` |
| 라벨·버튼·탭·제목 | 짧은 명사구 또는 동사 원형 | `녹음 종료`, `단어 싱크 맞추기`, `택트` |
| 진행 중 상태 | `~하는 중…` / `~ 중…` (말줄임표는 `…` 한 글자) | `음성을 글로 변환하는 중…` |
| 실패 | `~하지 못했습니다` (`실패`라는 명사로 끝내지 않는다) | `요약하지 못했습니다` |
| 사람을 부를 때 | `~ 님` | `홍길동 님인가요?` |

- 말줄임표는 언제나 `…`(U+2026)다. `...`을 쓰지 않는다.
- 조사가 이름 뒤에 붙으면 `을(를)`, `(으)로`, `와(과)`, `이(가)`로 쓴다. 고정된 단어 뒤에는 맞는 조사 하나만 쓴다(`변환이`, `변환과`).
- 내부 ID(`s0012`)와 자동 라벨(`S1`)은 어디에도 보이지 않는다. 시각(`05:31`)과 `참석자 1`을 쓴다.

### 범위

| WORDS.md를 따른다 | 기술 용어를 그대로 둔다 |
| --- | --- |
| 앱 UI 전체: 라벨, 버튼, `aria-label`·`aria-description`·`title`, placeholder, 토스트, 빈 상태, 진행 단계 | 코드 식별자, 함수·변수 이름, 주석 |
| Rust가 UI로 돌려주는 오류 문자열 | CLI 명령·옵션 이름, `--help` 문구 |
| 앱이 그대로 보여 주는 코어 문구: `run_tractus` 명령(speakers·segments·glossary·export·voices)의 stderr 마지막 줄, 택트 답변의 `NO_EVIDENCE` | JSON 키, 이벤트·단계 키(`transcribe`, `align`), 오류·경고 코드 |
| 내보낸 문서: PDF 인쇄, transcript.md·vtt, txt·srt·csv·docx·bundle 내용, summary.md 제목, glossary.md 머리말 | 파일 이름(`transcript.json`, `glossary.md`, `voices.json`) |
| LLM 프롬프트가 만드는 사용자용 산출물(요약 문장, 택트 답변) | MCP 도구 출력과 `ToolError` (에이전트가 읽는다) |
| | 터미널에서 실행한 CLI의 콘솔 문구 |
| | 개발 문서(`ARCHITECTURE.md`, `docs/desktop.md`, `AGENTS.md`) |

**코어 경고·오류는 코드로 옮긴다.** 앱은 `code`를 이 문서의 문장으로 바꿔 보여 주고, 코어의 원래 문구는 접힌 `자세히` 안에만 둔다. 그래서 `code`가 붙은 코어 문구는 CLI 사용자를 위해 기술적으로 남아도 된다. 코드가 없는 오류는 작업 종류별 기본 문장을 보여 주고, 원래 문구를 `자세히`에 둔다(§4.7).

**허용하는 식별자.** 앱 화면에는 환경 변수 이름을 쓰지 않는다(2026-10-15, 예외는 설정 `경로와 실행 파일`의 출처 표시). 터미널·문서·코어 오류처럼 사용자가 직접 설정해야 하는 곳에서는 식별자를 괄호나 인라인으로 보여 준다: 환경 변수(`TRACTUS_HOME`, `TRACTUS_MODELS_DIR`, `TRACTUS_BIN`, `TRACTUS_REC_BIN`, `TRACTUS_LLM_PROVIDER`, `TRACTUS_LLM_MODEL`, `TRACTUS_LOCAL_ONLY`, API 키 변수), 실행 파일(`tractus`, `tractus-rec`), 파일(`.env.local`, `voices.json`, `qwen3-embedding-0.6b-8bit`), 터미널 명령(`tractus index`, `brew install ffmpeg`).

## 2. 용어표

| 개념 | 코드 식별자 | 화면에 쓰는 말 | 예 | 쓰지 않는 말 |
| --- | --- | --- | --- | --- |
| 노트 (녹음 한 건 또는 가져온 파일 한 건) | `meeting` | 노트 | `노트 12개` | 회의(일반 명칭으로), 미팅, 기록 |
| 녹음 중 남기는 메모 | `memos`, `kind: memo` | 메모 / 북마크 | `메모 (Enter)`, `녹음 중 메모 2개` | 노트(메모와 겹친다) |
| 직접 쓴 메모 노트 (오디오 없음) | `kind: "memo"`(transcript.json), `tractus note` | 메모 | `새 메모`, 목록 태그 `메모`, `메모가 비어 있어 요약할 수 없습니다`, docx 제목 `메모 내용` | 텍스트 노트, 문서. 녹음 중 남기는 메모(위)와 겹치므로 그쪽은 `녹음 중 메모`로 쓴다 |
| 녹음 노트에 내가 적는 메모 (오른쪽 `메모` 탭) | `memo`(transcript.json, `m0001`…), `note_memo`(앱) | 메모 / `메모 {N}번째 줄` | 탭 `메모`, 칩 `메모 3번째 줄`, 검색 결과 표시 `메모` | 노트(메모와 겹친다), 필기, 코멘트. 녹음 중 남기는 메모(`녹음 중 메모`, 대화 사이에 시각과 함께 보인다)와 이름이 겹치지만 탭 안에서는 `메모`뿐이다 |
| 노트 제목 바꾸기 | `tractus note title` | 제목 | `제목을 입력하세요.`, `제목은 120자까지 쓸 수 있습니다.` | 이름 바꾸기(참석자와 겹친다) |
| 글만 있는 노트에 녹음 붙이기 | `transcribe --append-to`, `attach.json` | 녹음 추가 / 파일에서 추가 | `‘장보기’ 노트에 녹음 추가 중` | 녹음 붙이기, 병합, 변환(노트를 바꾼다는 뜻으로는 쓰지 않는다) |
| 메모의 한 줄 | `segment`(메모), `line` | 줄 / `{N}번째 줄` | 인용 칩 `3번째 줄` | 대화(메모에는 쓰지 않는다), 문단 |
| 녹음 노트에 적는 메모 (오른쪽 패널 세 번째 탭) | `"memo"` 블록(transcript.json), `m0001`, `note save` | 메모 / `메모 {N}번째 줄` | 탭 `메모`, 칩 `메모 3번째 줄`, 내보낸 문서의 절 `메모` | 노트 메모, 사용자 메모, 코멘트. 녹음 중 남기는 메모·북마크(`녹음 중 메모`)와 구분하려고 칩·인용에는 `메모 {N}번째 줄`로 `메모`를 붙인다 (메모 노트의 줄 칩 `{N}번째 줄`과 다르다) |
| 전사 본문 | `transcript` | 대화 내용 | PDF·docx 제목 `대화 내용`, 빈 상태 `인식된 대화가 없습니다` | 전사, 전사본, 원고 |
| 녹음만 하고 아직 변환하지 않은 노트 | `state: "recorded"`(transcript.json), `recording finish`, `transcribe --into` | 변환 전 (노트 배지) / 텍스트로 변환 (변환 단추·동작) / 나중에 변환하기 | `먼저 텍스트로 변환하세요.`, `아직 텍스트로 변환하지 않았습니다.` | 미변환, 대기, 원본 노트, 임시 노트. 사이드바 `변환 대기 중인 녹음`(저장하지 않은 녹음 폴더)과는 다른 것이다: 그쪽은 노트가 아니고, 저장하면 이 노트가 된다 |
| 전사하기 | `transcribe` | 텍스트로 변환 / 변환 | `텍스트로 변환`, `변환 중…`, `파일을 놓으면 텍스트로 변환합니다` | 전사, 받아쓰기 |
| 녹음 일시정지 | `pause`·`resume`, `paused` | 일시정지 / 계속 / 일시정지됨 | `일시정지됨 12:34` | 중지(끝내기와 겹친다), 멈춤 |
| 녹음 중 마이크 끄기 (녹음은 계속) | `mute`·`unmute`, `muted`, `mutes` | 마이크 끄기 / 마이크 켜기 / 마이크 꺼짐 | 단추 `마이크 끄기`, 시계 옆 아이콘 `마이크 꺼짐` | 음소거(재생 볼륨의 말이다), 일시정지(녹음 전체가 멈춘다) |
| 세그먼트 | `segment` | 대화 (개수 단위) | `대화 42개`, `참고한 대화 3`, `맞는 대화가 없습니다` | 세그먼트, 문장, 발화, 발언, 대목, 구간 |
| 세그먼트 텍스트 고치기 | `segments edit`, `corrected_text` | 대화 내용 수정 | `대화 내용 수정 (Enter 저장, Esc 취소)` | 문장 고치기, 교정 |
| 수정 전 원문 | `text` | 수정 전 | `수정 전: …` | 원문 |
| 단어 타임스탬프 | `align`, `words` | 단어 싱크 | `단어 싱크 맞추기`, `단어 싱크 맞추는 중…` | 단어 타이밍, 정렬, 타임스탬프 |
| 용어집 (2026-11-04부터 화면 이름 `사전`) | `glossary`, `hotwords`, `glossary.md` | 사전 / 사전 단어 | 사이드바 `사전`, `사전에 추가`, `이미 사전에 있습니다`, `다음 녹음부터 이 단어를 더 정확하게 인식합니다` | 용어집, 핫워드, 단어장, 자주 쓰는 단어(옛 이름, `glossary.md` 머리말에만 남는다 §4.8) |
| 화자 | `speaker`, `S1` | 참석자 | `참석자 3명 (자동 감지)`, `새 참석자`, `참석자 편집` | 화자, 발화자 |
| 이름 없는 화자 | 라벨 `S1` | 참석자 1 | `참석자 1 이름 바꾸기` | `S1`, 화자 1 |
| 화자 없는 세그먼트 | `speaker: null` | 알 수 없음 | 참석자 칩 `알 수 없음` | 화자 미상, 미상 |
| 화자 분리 | `diarize` | 말하는 사람 구분 / 참석자 구분 | `말하는 사람 구분 중…` | 화자 분리, 다이어리제이션 |
| 화자 합치기 | `speakers merge` | 동일 인물로 합치기 | | 화자 합치기 |
| 화자 필터 | `filter` | 이 참석자만 듣기 | | 이 화자만 |
| 목소리 등록 | `voices enroll` | 이 참석자 목소리 등록 | `이 참석자 목소리 등록 (다음 녹음에서 자동 인식)` | 목소리 기억하기 |
| 목소리 제안 | `suggested` | `{이름} 님인가요? (일치율 82%)` + `맞음` / `다름` | | 확정, 아님, 자동 인식 82% |
| 목소리 프로필 | `voices.json` | 참석자 목소리 프로필 | 설정 섹션 제목 | 목소리 모델, 임베딩 |
| 실시간 자막 | `live` | 실시간 텍스트 변환 | `실시간 텍스트 변환 (미리보기)` | 실시간 자막, 자막 프로세스 |
| 전체 노트 질의 | `ask` (노트 지정 없음) | 택트 (⌘J) | `택트` | 전체 노트에 질문, AI 어시스턴트(옛 이름, 2026-11-30에 바꿈) |
| 노트 질의 탭 | `ask --meeting` | 택트 | `이 노트 내용을 바탕으로 AI가 답변합니다` | 질문(단독 탭 이름), AI 질문(옛 이름, 2026-11-30에 바꿈) |
| 질의 기록 | `chat.json`, `history` | 질문 기록 / 질문과 답변 | `질문 기록을 저장하지 못했습니다` | 대화 기록, 대화 (세그먼트와 겹친다) |
| 인용 | `citations`, `segment_id` | 시각 칩 `[05:31]`, `참고한 대화` | `참고한 대화 3` | 출처, 근거 ID, `s0012` |
| 근거 없음 | `NO_EVIDENCE` | 근거 대화 없음 | 배지 `근거 대화 없음` | 출처 없음 |
| LLM 공급자 | `provider` | AI 공급자 (고르는 칸 이름도 `AI 공급자`. 목록: `Upstage` `OpenAI` `Claude` `Gemini` `OpenRouter` `Ollama` `LM Studio` `직접 입력`) | `AI 공급자에 연결하지 못했습니다` | AI 서비스, LLM, 프로바이더, 엔드포인트 |
| LLM 공급자 주소 | `base_url`, `TRACTUS_LLM_BASE_URL` | 공급자 주소 | `공급자 주소를 입력하세요.` | 서비스 주소, URL, 엔드포인트, 베이스 URL |
| 연결 확인 | `llm test`, `llm_test` | 연결 테스트 | 단추 `연결 테스트`, `연결되었습니다 (api.anthropic.com, 412ms)` | 연결 확인, 핑, 헬스 체크 |
| AI 공급자 API 키 | `llm_key`, `UPSTAGE_API_KEY` | API 키 / AI 키 (오류 문장에서) | `API 키를 저장했습니다.`, `AI 키가 없어 요약할 수 없습니다.` | 비밀번호, 토큰, 인증 키 |
| LLM 모델 | `model` | AI 모델 | `사용할 Upstage AI 모델을 지정하세요` | 모델(단독) |
| 로컬 LLM | `local` 공급자 | 이 Mac의 AI | `이 Mac의 AI(gemma-3)` | 로컬 모델 |
| 음성 강조 필터 | `voice` 필터 | 목소리 선명하게 | | 목소리 강조, 3 kHz |
| 무음 건너뛰기 | `skipSilence` | 침묵 구간 건너뛰기 (좁은 버튼은 `침묵 건너뛰기`, `title`·`aria-label`에 전체 이름) | | 무음 |
| bundle 내보내기 | `bundle` | 전체 백업 (ZIP) | `오디오 원본 + 대화 내용 + 요약` | 묶음 |
| 노트 삭제 | `delete_meeting`, `delete_recording` | 삭제 (머리·줄의 버튼) / 휴지통으로 이동 (확인 버튼) | `‘{제목}’ 노트를 삭제할까요?`, `‘{제목}’ 노트를 휴지통으로 옮겼습니다` | 영구 삭제, 지우기, 제거 |
| 노트 즐겨찾기 | `favorite`, `note meta` | 즐겨찾기 | `즐겨찾기에 추가`, 구역 `즐겨찾기` | 북마크(녹음 중 표시와 겹친다), 별표, 핀 |
| 노트 태그 | `tags` | 태그 | `태그 추가 (Enter 또는 쉼표)`, `태그 {태그}, 노트 {N}개` | 라벨, 해시태그 |
| 노트를 나누는 폴더 | `folder`, `folders.json`, `tractus folders` | 폴더 | `폴더로 이동…`, `폴더 없음`, `‘{이름}’ 폴더` | 디렉터리, 그룹, 컬렉션. 휴지통 안내의 `‘{폴더 이름}’ 폴더`(파일 이름)와 다르다: 앱의 폴더는 이름만 보인다 |
| 노트 목록의 순서 | `list_sort`, `--sort` | 순서 / 최근 수정 순·만든 순·제목 순·길이 순 | `노트 순서`, `오름차순` / `내림차순` | 정렬(단어 싱크의 `정렬`과 겹쳐 §5가 막는다), 소트 |
| 검색 색인·벡터 | `index`, `embed`, MCP `status` | 스마트 검색 | `스마트 검색 준비 완료 (노트 12개)` | 색인, 청크, 벡터, 임베딩, 의미 검색, MCP |
| 스마트 검색 로컬 엔진 | `embedding_model`, `TRACTUS_EMBED` | 스마트 검색 엔진 | `KURE-v3 (한국어 특화 · 추천)`, `Qwen3-Embedding 0.6B (경량 · 다국어)` | 임베딩, 벡터, 색인, Upstage 임베딩 |
| 키워드 일치 / 의미 일치 | `strict`, `vector` | 단어 일치 / 비슷한 뜻 | 검색 결과 배지 `비슷한 뜻` | 키워드, 의미 |
| ASR 모델 | `models/`, `load_model` | 변환 엔진 | `변환 엔진 시작하는 중…`, `변환 엔진 위치` | 모델 |
| 모델 파일 (변환 엔진·참석자 구분 등) 목록 | `models list`, `models_registry` | 모델 (모델 화면·시작 점검·기능 잠금 안내에서만, §4.15) / 그 밖에는 변환 엔진·기능 이름 | `모델 설치`, `모델 화면에서 설치하세요` | 다른 화면의 `모델`(§5가 막는다), 가중치, 체크포인트 |
| 처음 실행 때의 환경 점검 | `doctor`, `checkup_done` | 시작 점검 | `시작 점검 열기`, `점검 마치기` | 진단, 헬스 체크, 온보딩 |
| 모델·도구가 없어 못 쓰는 기능 | capability, `aria-disabled` | `지금 쓸 수 없는 이유` 팝오버 + 고치는 단추(`모델 설치`·`시작 점검 열기`·`설정 열기`) | `녹음만 저장됩니다 · 변환 엔진 설치` | 비활성, 사용 불가(이유 없이) |
| 가짜 녹음 (개발용) | `--fake` | 테스트용 모의 녹음 (가상 신호) | | 가짜 녹음, 합성 신호 |
| 요약 | `summarize` | 요약 | `핵심 내용 요약 중…` | |
| 요약 템플릿 | `templates`, `--template`, `summary_templates.rs` | 요약 유형 (설정 섹션 제목은 `요약 템플릿`, 직접 쓴 것은 `내 유형`) | `요약 유형: 핵심 요약`, `직접 프롬프트로 요약…` | 템플릿(설정 섹션 제목과 `템플릿으로 저장` 체크 외에는), 프롬프트(`직접 프롬프트로 요약…` 외에는), 프리셋 |
| 직접 쓴 요약 방법 | `prompt`, `--custom` | 요약 방법 | `요약 방법` 칸 | 프롬프트, 지시문 |
| 원래 오류 문구 | stderr, `message` | 자세히 | 접힌 `<details><summary>자세히</summary>` | 로그, stderr |

### 노트와 `회의`

Tractus는 노트·메모 앱이고, 녹음은 노트를 만드는 한 가지 방법이다(녹음 → 텍스트, 요약, 택트에게 하는 질문, 검색). 그래서 앱의 대상을 가리키는 말은 `노트`다.

- **`회의`는 현실의 상황을 말할 때만 쓴다.** 앱의 대상(`회의 12개`, `회의 화면`, `회의 검색`)에는 쓰지 않는다. 가능하면 `대면`, `화상 통화`처럼 중립적으로 쓴다. 남기는 경우: 녹음 방식 설명, 개발 문서·예시 데이터, LLM이 쓴 요약 문장.
- 화면에 남기는 `회의`는 줄 끝에 `words-ok`를 붙여 §5 검사를 통과시킨다(지금은 없다).
- **`메모`·`북마크`는 녹음하는 동안 남기는 표시다.** 노트 머리에서는 `녹음 중 메모 N개`로 써서 `노트의 메모`처럼 읽히지 않게 한다.
- **`새 메모`로 만드는 것은 노트의 한 종류다**(오디오 없이 직접 쓴 노트). `메모 노트`라고 길게 부르지 않고 `메모`라고만 쓴다. 녹음 중 표시와 헷갈릴 자리(노트 머리의 개수)에서만 `녹음 중 메모`로 구분한다. 메모에는 시각·길이·참석자가 없어서 이 말들을 쓰지 않는다. 대화 개수 대신 `줄`을 센다.
- 개발 식별자는 바꾸지 않는다: `meeting_id`, `meetings/` 폴더, `find_meeting_dir`, CLI 인수 `MEETING`·`--meeting`, MCP 도구 이름(`search_meetings`), JSON 키, Rust·TS 타입 이름(`MeetingView`). 사용자에게 보이는 문구만 `노트`다.
- `노트`는 받침이 없어 조사가 `를`, `가`, `는`, `와`, `로`다. `회의`와 같아서 조사는 그대로 맞는다.

### 이름 없는 참석자 표시

- 사용자가 이름을 붙이지 않은 참석자는 라벨 번호를 그대로 써서 `참석자 N`으로 보인다(`S3` → `참석자 3`). 합치기로 번호가 비어도(`참석자 1`, `참석자 3`) 다시 매기지 않는다. 같은 노트를 앱과 내보낸 파일에서 같은 이름으로 보게 하기 위해서다.
- 앱(`lib.speakerName`), PDF, 코어 문서 렌더링(transcript.md·vtt, txt·srt·csv·docx, 택트 답변의 출처, LLM 프롬프트) 모두 같은 규칙을 쓴다. 코어에는 `store.speaker_display(t, label)`을 두고, `store.speaker_name`(이름 또는 `S1`)은 MCP·CLI 출력에만 남긴다.
- 라벨 `S1`은 JSON·CLI·MCP에서 그대로다. 에이전트는 `tractus speakers <id> rename S1 이름`을 계속 쓴다.
- `S1`과 `참석자 1` 형태는 이름으로 등록할 수 없다(`store._clean_name`이 `S\d+`, `참석자\s*\d+`를 거부).
- 화자 분리를 한 노트에서 참석자가 없는 대화는 앱·PDF에서 `알 수 없음`이다. 텍스트 내보내기(md·txt·srt·vtt·csv)는 지금처럼 참석자 칸을 비운다.

## 3. 진행 단계 문구

`app/src/lib.ts`의 `STAGE_LABEL`이다. 키는 코어 이벤트 키라 바꾸지 않는다. 택트에게 한 질문의 진행은 단계 이름 대신 택트 한마디로 말한다(§4.33).

| 키 | 문구 |
| --- | --- |
| `decode` | 음성 파일 불러오는 중… |
| `vad` | 목소리 구간 분석 중… |
| `diarize` | 말하는 사람 구분 중… |
| `voices` | 등록된 참석자 확인 중… |
| `load_model` | 변환 엔진 시작하는 중… |
| `transcribe` | 음성을 글로 변환하는 중… |
| `align` | 단어 싱크 맞추는 중… |
| `index` | 스마트 검색 준비 중… |
| `summarize` | 핵심 내용 요약 중… |
| `encode` | 음성 파일 압축 보관 중… |
| `wait_import` (앱 상태) | 앞선 파일 변환이 끝나면 시작합니다 |
| `live_load` | 실시간 변환 준비 중… |
| `live` | 실시간 텍스트 변환 |
| 알 수 없는 키 (대체 문구) | 준비 중… |

## 4. 화면별 문구

화면마다 쓰는 문구는 [docs/words/screens.md](docs/words/screens.md)에 있다. 이 저장소에서 `WORDS.md §4.x`라고 적은 곳은 그 문서의 같은 번호를 뜻한다.

## 5. 금지어 검사

사용자에게 보이는 문구를 바꾼 뒤, 커밋하기 전에 저장소 루트에서 돌린다. **출력이 없으면 통과다.**

```bash
T='회의|전사|세그먼트|화자|청크|벡터|임베딩|색인|(?<!AI )모델|정렬|타이밍|용어집|자주 쓰는 단어|묶음|무음|대목|미상|출처 없음|실시간 자막|발화|발언|확정|AI 서비스|서비스 주소|기본 서비스|\bLLM\b|\bMCP\b|\bs\d{4}\b'
{
  rg -n --pcre2 -g '*.{ts,tsx}' -g '!*.test.ts' -g '!fixtures/**' -g '!**/preview/**' -g '!{caps,models,checkupRows}.ts' -g '!ModelsSettings.tsx' "$T" app/src
  for f in app/src-tauri/src/*.rs; do awk '/#\[cfg\(test\)\]/{exit} {print FILENAME":"FNR":"$0}' "$f"; done | rg -v '/models\.rs:'
  # 모델 화면(개발자용, §4.15): 이 파일들에서만 `모델`이 제품 말이라 뺀다. 그 밖의 금지어는 똑같이 검사한다
  rg -n --pcre2 "$T" app/src/{caps,models,checkupRows}.ts app/src/ModelsSettings.tsx | sed 's/모델//g'
  awk '/#\[cfg\(test\)\]/{exit} {print FILENAME":"FNR":"$0}' app/src-tauri/src/models.rs | sed 's/모델//g'
  rg -n '^(name|description):' crates/tractus-core/assets/templates | sed 's/회의록//g'  # 요약 유형 이름·설명 (회의록은 문서 이름이라 뺀다)
} | rg -v '^[^:]+:\d+:\s*(//|/\*|\*|\{/\*)' | rg -v 'words-ok|code=|eprintln!' \
  | sed -E 's#[[:space:]]//[^"`]*$##' | rg --pcre2 "$T"
```

- 검사 대상: 앱 TS/TSX(테스트·픽스처·`app/src/preview/`(개발 서버 전용 미리보기, 빌드에 들어가지 않는다) 제외. 새 파일은 자동으로 들어온다), 요약 유형 파일(`crates/tractus-core/assets/templates/*.md`)의 `name`·`description` 줄, Rust(`#[cfg(test)]` 아래 제외), 코어에서 앱·문서로 나가는 줄(오류 문구, 오류 이벤트, docx·csv 생성, 머리말 상수).
- **`모델`을 허용하는 파일은 다섯 개뿐이다**: `caps.ts`·`models.ts`·`checkupRows.ts`·`ModelsSettings.tsx`·`models.rs`(§4.15). 새 문구가 `모델`을 쓰면 이 파일 안에 둔다 (`MODELS_LABEL`·`FIX_MODELS`처럼 상수로 내보내 다른 화면이 가져다 쓴다).
- 빼는 줄: 주석, `eprintln!`(stderr 전용), `code=`를 넘기는 코어 줄(앱이 코드로 문장을 바꾼다).
- **의도한 예외**는 줄 끝에 `# words-ok` 또는 `// words-ok`를 붙이고 이유를 적는다. 예: 앱 계약 오류(`store`의 편집 형식 오류), LLM 재시도용 검증 문구, 성공 경로에서만 찍는 터미널 전용 출력. 화면에 보이는 줄에는 붙이지 않는다.
- 검사가 못 잡는 것: `S1` 라벨 노출, `아님` 같은 일반 단어, 여러 줄에 걸친 문구, `println!`로 찍는 stdout 문구. 리뷰에서 본다.
- `rg`는 PCRE2를 지원해야 한다(Homebrew `ripgrep`은 지원한다).

## 6. 결정 기록

지난 결정은 [docs/history/words-decisions.md](docs/history/words-decisions.md)에 있다. 새 문구의 이유는 커밋과 PR에 적는다.

## 7. 영어 화면 (English UI)

화면 언어는 `시스템 설정`(macOS 언어가 한국어면 한국어, 아니면 영어)·`한국어`·`English`다(설정 > 화면 > 언어). 한국어 문구가 원본이자 키이고, 영어는 `app/src/en/*.ts` 영어 문구표에 둔다: 코드는 `t("노트 {n}개", { n })`로 쓴다(`app/src/i18n.ts`). 한국어 문구를 고치면 영어 문구표의 키도 고친다. `app/src/i18n.test.ts`가 빠진 번역·쓰이지 않는 번역·자리표시자·`t()` 밖에 남은 한국어를 잡는다(언어와 상관없는 데이터는 줄 끝 `i18n-ok`).

Rust 문장은 `app/src-tauri/src/en.json`, 코어 문장·내보낸 문서는 앱이 `TRACTUS_LANG=en`을 넘기면 영어로 나오고 같은 문체·용어를 쓴다. 노트에 저장되는 문구(기본 제목 `Recording HH:MM`·`Memo HH:MM`, 요약 머리말, 예시 노트)는 만들 때의 화면 언어다. 영어 화면의 AI 요약·노트 완성은 영어로 쓰고, 택트는 질문의 언어로 답한다.

### 7.1 문체

- **Sentence case.** 단추·메뉴·제목 모두 첫 글자만 대문자다(`Move to Trash`처럼 고유한 이름·macOS 메뉴 이름만 예외). `Save`, `Open settings`, `Transcribe now`.
- **짧고 담백하게.** `Please`, 느낌표, `Oops`를 쓰지 않는다. 한국어 문장이 길어도 영어는 뜻만 옮긴다. 줄임표는 `…`(한 글자) 그대로.
- 따옴표는 `“{title}”`(곧은 따옴표 `"` 아님). 한국어의 `‘…’`도 영어에서는 `“…”`다.
- 개수는 복수형을 맞춘다: 영어 문구표의 값을 `["{n} note", "{n} notes"]`처럼 배열로 쓰면 `n`이 1일 때 앞의 것이다.
- 시각·날짜는 `locale()`(`en-US`)로 만든다. `toLocaleDateString("ko-KR")`을 직접 쓰지 않는다.
- 단축키 표기는 macOS 그대로(`⌘J`, `Esc`, `Enter`). Windows 화면은 §8이 `Ctrl+J`로 바꾼다.

### 7.2 용어

| 한국어 (§2) | English | 쓰지 않는 말 |
| --- | --- | --- |
| 노트 | note | meeting (앱의 대상으로는), record |
| 메모 (직접 쓴 노트·메모 탭) / `새 메모` | memo / `New memo` | text note, document |
| 녹음 중 메모 / 북마크 | memo during recording / bookmark | |
| 대화 내용 | transcript | |
| 대화 (개수) / `{N}번째 줄` | line (`42 lines`) / `line {N}` | segment, utterance |
| 텍스트로 변환 / 변환 중… / 변환 전 | Transcribe / Transcribing… / Not transcribed | convert |
| 참석자 / 참석자 1 / 알 수 없음 | speaker / Speaker 1 / Unknown | participant, attendee (캘린더 일정의 참석자는 `attendees`) |
| 말하는 사람 구분 | speaker detection | diarization |
| 단어 싱크 | word sync | alignment, timestamps |
| 사전 / 사전 단어 | custom vocabulary / word (화면 제목·사이드바 단추는 `Vocabulary`) | glossary, hotwords, dictionary |
| 스마트 검색 / 단어 일치 / 비슷한 뜻 | smart search / word match / similar meaning | index, embeddings, vector |
| 노트 완성 / 완성된 노트 | enhance / enhanced note | |
| 요약 / 요약 유형 / 내 유형 / 요약 방법 | summary / summary type / my types / instructions | template (설정 섹션 `Summary templates` 외에는), prompt |
| 택트 / 질문 기록 | Tact / question history | chat, AI assistant, Ask AI |
| 참고한 대화 / 근거 대화 없음 | cited lines / no supporting lines | sources, citations |
| AI 공급자 / 공급자 주소 / AI 모델 / 연결 테스트 | AI provider / provider URL / AI model / Test connection | service, endpoint, LLM |
| 이 Mac의 AI | AI on this Mac | local model |
| 변환 엔진 / 모델 (모델 화면) | transcription engine / model | weights |
| 시작 점검 | setup check | onboarding, diagnostics |
| 실시간 텍스트 변환 (미리보기) | live transcription (preview) | live captions |
| 목소리 등록 / 참석자 목소리 프로필 | register voice / speaker voice profiles | voiceprint, embedding |
| 즐겨찾기 / 태그 / 폴더 / 순서 | favorites / tags / folders / sort order | pin, star, label |
| 삭제 / 휴지통으로 이동 | Delete / Move to Trash | erase, remove permanently |
| 일시정지 / 계속 / 일시정지됨 | Pause / Resume / Paused | stop (끝내기와 겹친다) |
| 마이크 끄기 / 마이크 켜기 / 마이크 꺼짐 | Mute mic / Unmute mic / Mic muted | pause (녹음 전체가 멈춘다) |
| 전체 백업 (ZIP) | Full backup (ZIP) | bundle |
| 자세히 | Details | log, stderr |
| 시스템 설정 (테마·언어 선택지) / `시스템 설정 열기` | System / `Open System Settings` | |
| 침묵 구간 건너뛰기 / 목소리 선명하게 | Skip silence / Clear voice | |

## 8. Windows 화면 (2026-11-27, v3.152)

macOS 문구가 원본이고 `t()` 키도 그대로다. Windows에서는 화면에 내기 직전에 아래 표대로 바꾼다(앞에서부터 차례로): 화면 `t()`와 `Kbd`가 `platform.forOs`를, Rust `t()`/`tv()`가 `i18n.rs` `WINDOWS_WORDS`를 지난다. 바꾸는 것은 문구뿐이고 넣은 값(노트 제목 등)은 그대로다. macOS 화면은 한 글자도 바뀌지 않는다(`platform.test.ts`가 모든 문구로 확인한다). 판별은 `app/src/platform.ts`(`isWindows()`, 미리보기 `/preview.html?os=windows|mac`).

| macOS | Windows |
| --- | --- |
| `⌘K` / `⌥⌘B` / `⇧⌘Z` | `Ctrl+K` / `Ctrl+Alt+B` / `Ctrl+Shift+Z` (`aria-keyshortcuts`의 `Meta+`는 `Control+`) |
| `이 Mac은` / `이 Mac이` / `이 Mac` / `16 GB 미만 Mac` | `이 컴퓨터는` / `이 컴퓨터가` / `이 컴퓨터` / `16 GB 미만 컴퓨터` |
| `메뉴 막대` | `알림 영역` |
| `brew install ffmpeg` | `winget install Gyan.FFmpeg` (시작 점검의 복사 단추도. `Homebrew도 없습니다` 줄은 Windows에 없다: `doctor`가 `brew`를 내지 않는다) |
| this Mac / This Mac / on Macs with | this computer / This computer / on computers with |
| menu bar / Menu bar | notification area / Notification area |
| Trash (`Move to Trash`, `Delete (move to Trash)`, `Moved … to the Trash`) | Recycle Bin. 한국어 `휴지통`은 두 운영체제에서 같다 |

- **단축키 동작도 같은 규칙이다**: 주 수식 키는 macOS ⌘(`metaKey`), Windows Ctrl(`ctrlKey`)이다(`platform.isMod`·`isOtherMod`). Windows의 ⊞ 키는 ⌘ 대신이 아니다.
- **표로 못 바꾸는 문장은 두 문구를 함께 두고 고른다**: 끝내는 법(§4.16), 삭제 되돌리는 법(§4.9), 업데이트(§4.21). 코어는 `platform_compat.WINDOWS`로 고른다(ffmpeg 안내 `audio.require_ffmpeg`·`models_registry.build_hint`, 실시간 변환 메모리 안내 `fix_command`).
- 시작 점검의 `Apple Silicon`·`macOS 14.4 이상` 줄은 Windows에 없다. 권한(마이크·시스템 오디오)·캘린더 안내의 `시스템 설정 › 개인정보 보호 및 보안`은 아직 macOS 문구다(0.6.0 계획 13번에서 기능 잠금과 함께 본다).
- 표에 새 말을 더하면 `platform.ts`와 `i18n.rs`를 함께 고친다.
