# `tractus` 명령 계약

> [데스크톱 앱 계약](../desktop.md) 2절이다. 절 번호는 그대로 쓴다.

## 2. `tractus` 명령과 저장 형식

| 변경 | 내용 |
| --- | --- |
| `audio.ogg` | 새 회의는 `audio.ogg`(Ogg Opus 32kbps mono)로 보관한다. Obsidian은 `.opus`를 열지 못한다. `transcript.json`의 `audio.file`이 실제 파일 이름이다. 예전 `audio.opus` 회의도 그대로 읽는다 |
| `transcript.vtt` | 세그먼트마다 WebVTT 큐(큐 ID = 세그먼트 ID). Obsidian Media Extended, 브라우저 `<track>`이 그대로 읽는다 |
| `memos.json` | 녹음 중 메모·북마크 `[{"t": 초, "kind": "memo"\|"bookmark", "text": str\|null}]`. `transcript.md`에도 시각 순으로 끼워 넣는다 |
| `tractus marks <노트> save` (v3.60) | stdin `{"marks": [...]}`: 녹음 중 메모·북마크를 고치거나 지운 목록을 `memos.json`에 쓴다(`note_lock`). 항목은 기존 항목과 `t`·`kind`가 맞아야 하고(새로 남기기·시각 바꾸기 불가, 종료 코드 2 + `bad_input`), 메모 글은 한 줄·500자, 비우면 지운다. 모두 지워도 빈 `memos.json`을 남긴다(변환 전 노트가 녹음 폴더의 원래 메모를 다시 읽지 않게). `transcript.md`를 다시 그린다. → `{"marks": [...]}` |
| `tractus transcribe --recording <dir>` | `recording.json`의 트랙들을 FFmpeg `amix`로 섞어 전사한다. `marks`는 `memos.json`으로 옮긴다. 성공하면 녹음 폴더를 지운다(`--keep-tracks`면 회의 폴더의 `tracks/`로 옮김). 회의 시각은 `started_at` |
| `--progress-json` | `transcribe`·`summarize`가 stdout에 JSON Lines를 출력한다. 사람용 출력은 원래대로 stderr로 보낸다 |
| 화자 분리 (2026-10-04) | `transcribe`가 VAD 다음에 화자 분리를 한다(기본 켜짐, `--no-diarize`로 끔, `--max-speakers N`으로 상한. v3.15부터 상한 없음, Nemotron은 8명까지). 엔진은 `--diarizer auto|nemotron|fluid`(기본 auto: Nemotron이 8명을 모두 쓰면 Swift 헬퍼 `tractus-diar`로 다시 나눈다. 앱은 넘기지 않으므로 auto). 라벨은 `S1`…`Sn`이고 n은 8을 넘을 수 있다(앱 화자 색은 16칸: 잉크 8개, 9번째 슬롯부터 같은 잉크에 속 빈 점·빗금 막대, 16명이 넘으면 겹친다). `transcript.json` schema_version 2: `segments[].speaker`(`"S1"`… 또는 null), 최상위 `speakers: {"S1": {"name": null}}`, `diarization`(끄거나 모델이 없으면 null). 표시 이름 = `name`, 없으면 라벨, `speaker`가 null이면 md·vtt에 표시 안 함(앱은 화자 있는 회의에서 "알 수 없음" 참석자 칩으로 보여 주고 참석자를 고를 수 있게 한다). schema_version 1 회의는 `speakers`가 없다 ([노트 파일 형식](../design/transcript-schema.md)) |
| `tractus speakers` | 화자 편집. transcript.json을 고치고 md·vtt를 다시 쓴 뒤 검색 색인을 갱신한다. 오디오는 건드리지 않는다. 아래 §2.1 |
| 표시 텍스트 (Phase 5) | 어디서나 `corrected_text`가 null이 아니면 그것, 아니면 `text`(코어 `store.seg_text`). md·vtt·요약 프롬프트·MCP·색인·CLI 검색·내보내기가 모두 따른다. 앱도 같은 규칙으로 표시한다 |
| `tractus segments` | 텍스트 편집. 아래 §2.2 |
| `tractus glossary add\|list\|remove\|rename` | 용어집 보기·추가·지우기·고치기. 아래 §2.3 |
| `tractus export` | 내보내기. 아래 §2.4 |
| `tractus note meta`, `folders`, `notes list` (v3.20) | 즐겨찾기·태그·폴더와 목록 정렬·필터. 아래 §2.12 |
| `tractus note` (v3.18) | 직접 쓰는 메모 노트(오디오 없음)와 노트 제목 바꾸기. 아래 §2.10 |
| `tractus recording finish`, `tractus transcribe --into <노트>` (v3.25) | 녹음과 변환을 나눈다: 녹음을 변환 없이 "변환 전" 노트로 저장하고 나중에 그 자리에서 변환한다. 아래 §2.16 |
| `tractus transcribe --append-to <노트>` (v3.19) | 글만 있는 노트에 녹음을 덧붙여 녹음 노트로 바꾼다. 아래 §2.11 |
| `tractus ask` (Phase 6) | 회의 질의. 아래 §2.5 |
| 단어 타이밍 (Phase 6) | `transcribe`가 전사 뒤 `segments[].words`를 채운다(`--no-align`으로 끔). 기존 회의는 `tractus align`. 아래 §2.6 |
| 목소리 프로필 (Phase 7.1) | `transcribe`가 화자 분리 뒤 등록된 목소리와 맞춰 `speakers.S1.suggested`에 이름을 제안한다. `tractus voices`, `tractus speakers <회의> dismiss`. 아래 §2.7 |
| 실시간 자막 (Phase 7.2) | 녹음 중 `tractus live --recording <dir> --progress-json`. 미리보기 전용이고 아무것도 저장하지 않는다. 아래 §2.8 |
| 가져오기 (Phase 5) | 앱 job kind `import` = `tractus transcribe <파일> --progress-json` (다른 작업과 같은 환경변수). ffmpeg가 읽는 모든 형식을 받는다(m4a, mp3, wav, webm, mp4, mov …). 동영상은 소리만 쓴다(`-vn`) |

진행 이벤트:

```jsonc
{"event":"stage","stage":"decode"}            // decode | vad | diarize | voices | encode | load_model | transcribe | align | index | summarize
{"event":"progress","done":37,"total":145}
{"event":"stage","stage":"diarize","engine":"nemotron"}       // engine: nemotron | fluid. auto가 다시 나누면 diarize가 두 번 (nemotron → fluid)
{"event":"warning","code":"diarizer_missing","message":"…"}   // 화자 분리 모델이 없음 → 화자 없이 계속 (diarizer_failed: 실패 → 화자 없이 계속, --diarizer fluid 실패면 Nemotron으로 계속. diarizer_cap_failed: auto의 9명 이상 재시도(fluid)만 실패 → Nemotron 결과(8명)로 계속)
{"event":"warning","code":"diarizer_cap","message":"…"}       // auto: 8명을 모두 썼지만 tractus-diar 헬퍼나 모델이 없음 → Nemotron 결과(8명)로 계속. message에 빌드·받기 명령
{"event":"warning","code":"fluid_missing","message":"…"}      // --diarizer fluid인데 헬퍼나 모델이 없음 → Nemotron으로 계속
{"event":"warning","code":"fluid_short_clip","message":"…"}   // --diarizer fluid인데 클립이 60초보다 짧음 → 경고만 하고 fluid로 계속 (community-1이 짧은 클립에서 화자를 과하게 나눈다). auto는 이 경고가 없다(8명을 다 쓴 긴 노트에서만 fluid)
{"event":"warning","code":"aligner_missing","message":"…"}    // 단어 정렬 모델이 없음 → words null로 완료 (aligner_failed: 실패 → words null로 완료). 모델이 있는데 한 세그먼트만 못 맞추면 경고 없이 단어를 고르게 편 words(approx)로 완료
{"event":"warning","code":"voices_model_missing","message":"…"} // 등록된 목소리가 있는데 모델이 없음 → 제안 없이 계속 (voices_failed: 실패 → 제안 없이 계속)
{"event":"warning","code":"asr_track_fallback","message":"…"}   // --track 없이 변환할 때 메모리가 권하는 트랙의 변환 엔진이 없고 다른 쪽이 있어 그쪽으로 변환 (§2.15)
{"event":"warning","code":"platform","message":"…"}             // 등록 목록에 모델이 없는 단계(Windows 미리보기: 참석자 구분·단어 싱크)를 모델을 찾기 전에 뺐다. 한 번만, 뺀 단계 이름을 message에 (§2.15)
{"event":"warning","code":"duplicate","message":"…"}           // 이미 전사된 파일 → 바로 기존 회의의 done이 이어진다 (종료 코드 0)
{"event":"done","meeting_id":"01K…","meeting_dir":"/…/meetings/2026-10-02_…"}
{"event":"error","message":"…","code":"audio_failed"}   // 종료 코드 1 (중단은 130). code는 있을 때만
```

- **`error`의 `code`(선택, 2026-10-07).** 앱은 `code`를 WORDS.md §4.7의 문장으로 바꾸고 `message`는 `자세히`에 접는다. `code`가 있는 `message`는 CLI용이라 기술적일 수 있다. `code`가 없으면 작업별 기본 문장을 보인다. 코어가 내는 코드:

  | 코드 | 명령 | 언제 |
  | --- | --- | --- |
  | `model_missing` | transcribe, live, align | ASR·VAD·단어 정렬 모델이 없음 (`message`에 `tractus models download <id>`와 `hf download …`, §2.15) |
  | `platform` | transcribe(경고), align·voices(오류, 종료 코드 2) | 이 운영체제의 등록 목록에 없는 단계·기능(Windows 미리보기의 화자 분리·단어 정렬·목소리). 변환은 그 단계를 건너뛰고 경고 하나를 낸다 |
  | `unsupported_platform` | transcribe `--track lite`, models add | 이 운영체제에서 지원하지 않는 선택(Windows 미리보기, 종료 코드 2) |
  | `runtime_missing` | transcribe | ONNX 모델 폴더(Windows, docs/design/asr-onnx.md)인데 onnxruntime을 불러오지 못함(설치 누락, DLL·VC++ 런타임 문제) |
  | `audio_failed` | transcribe, align, recording finish | ffmpeg가 오디오를 읽지 못함, 소리 없는 파일 |
  | `ffmpeg_missing` | transcribe, align, recording finish | ffmpeg가 설치되지 않음 (`brew install ffmpeg`) |
  | `recording_missing` | transcribe `--recording`·`--into`, recording finish | `recording.json`을 읽지 못함, 녹음된 트랙이 없음. finish는 녹음 폴더가 없어도(종료 코드 2). `--into`는 아니다(아래 `note_audio_missing`) |
  | `note_audio_missing` | transcribe `--into` | 변환 전 노트에 `tracks/`도 `audio.ogg`도 없음(종료 코드 2). 마이크 안내가 아니라 노트의 문장 `이 노트의 녹음 파일을 찾을 수 없습니다.` |
  | `interrupted` | transcribe, recording finish | 전사·저장 중 중단 (종료 코드 130, 같은 명령으로 이어하기) |
  | `incomplete` | transcribe | 전사되지 않은 청크가 남아 transcript.json을 쓰지 못함 |
  | `align_interrupted` | transcribe | 단어 정렬 중 중단. 전사는 저장됨 (종료 코드 130) |
  | `no_segments` | summarize | 세그먼트가 없음 |
  | `llm_config` | summarize, ask, llm test | 공급자·키·AI 모델·주소 설정이 없거나 잘못됨 (잘못된 `TRACTUS_LLM_BASE_URL` 포함) |
  | `llm_local_only` | summarize, ask, llm test | `TRACTUS_LOCAL_ONLY`인데 주소의 호스트가 이 Mac(localhost·127.0.0.1·::1)이 아님 |
  | `llm_auth` | summarize, ask, llm test | 키가 맞지 않거나 권한이 없음 (HTTP 401·403). `message`에 서버 문구를 싣지 않는다 |
  | `llm_rate` | summarize, ask, llm test | 사용량 한도·요청 폭주 (HTTP 429) |
  | `llm_busy` (v3.33) | summarize, ask, llm test | AI 공급자가 바쁨 (HTTP 503·529, `UNAVAILABLE`·`overloaded`·`high demand`). SDK가 4회 다시 보낸 뒤에도 같을 때만 나온다 |
  | `llm_model` | summarize, ask, llm test | AI 모델을 찾을 수 없음 (HTTP 404, `model_not_found`). `message`에 서버 안내 문장을 싣는다(키 가림, 200자까지: Gemini는 "gemini-3.8-flash를 쓰라"고 알려 준다) |
  | `llm_context` | summarize, ask, llm test | 입력이 AI 모델의 컨텍스트 길이를 넘음 |
  | `llm_conn` | summarize, ask, llm test | 연결 거절·DNS·시간 초과 |
  | `llm_api` | summarize, ask, llm test | 그 밖의 AI 공급자 오류 (HTTP 5xx 등). `message`는 `호스트 HTTP 상태: 서버 문구(200자까지, 키·키처럼 긴 토큰은 `***`로 가림)` |
  | `llm_invalid` | summarize, ask | 요약 응답이 2회 연속 검증 실패(`message`는 짧은 문장, 원문은 stderr), 질의 답이 빔 |
  | `live_low_memory` | live | 메모리 16GB 미만, `--force` 없음 |
  | `live_failed` | live | 녹음 파일·WAV 형식 오류 등으로 실시간 전사를 멈춤 |
  | `platform` (v3.151) | align, voices enroll·match, live | 이 명령의 모델이 등록 목록에 없음(Windows 미리보기, 종료 코드 2). 받을 수 없으므로 `model_missing`과 다르다 |
  | `unsupported_platform` (v3.151) | models add, transcribe `--track lite` | Windows 미리보기가 받지 않는 선택(직접 추가한 변환 엔진, 목록에 없는 트랙). 종료 코드 2 |
  | `bad_input` (추가) | recording finish | 제목이 비었거나 120자 초과 (종료 코드 2, 아무것도 만들지 않음) |
  | `not_recorded` | transcribe `--into` | 대상이 "변환 전" 노트가 아님: 이미 변환했거나 메모 노트이거나, 변환하는 사이 다른 실행이 먼저 변환함 (종료 코드 2, §2.16) |
  | `not_converted` | summarize, align, speakers·segments·voices의 편집 명령 | "변환 전" 노트라 대화 내용이 없음 (종료 코드 2). `ask`는 같은 코드의 **경고**만 내고 LLM을 부르지 않는다 (§2.16) |
  | `append_note_missing`, `append_has_audio` | transcribe `--append-to` | 대상 노트가 없음 / 글만 있는 노트가 아님 (종료 코드 2, §2.11). 경고 `append_remap_failed`: 요약·질문 기록의 근거를 옮기지 못함 |

  회의를 찾지 못한 오류(`resolve_meeting`)와 ask의 입력 오류에는 `code`가 없다.

- `diarize` 단계는 모델이 있을 때만 나온다(84분 회의 약 14초, fluid는 90분 약 22초). auto가 fluid로 다시 나누면 `engine`만 다른 `diarize`가 한 번 더 나온다. 이어하기에서는 다시 하지 않는다(처음 쓴 엔진이 `.job.json`에 남는다).
- `voices` 단계는 등록된 목소리가 있고 화자 분리를 했을 때만 나온다(화자당 구간 3개 임베딩, `onnx_mlx`로 MLX). 등록된 사람이 없으면 단계도 경고도 없다. 이어하기에서는 다시 하지 않는다.
- `align` 단계는 `transcribe` 다음, `index` 전에 나온다(모델이 있고 `--no-align`이 아닐 때). `progress`는 세그먼트 단위다(`done`/`total`). 44.7분 회의 약 66초.
- `align` 중에 중단하면 전사는 이미 저장돼 있다. `error`(`code: align_interrupted`) 메시지에 `tractus align <id>` 안내가 있고 종료 코드는 130이다.
- `warning`은 종료가 아니다. 앱은 `message`를 알림으로 보여 주고 진행을 계속 표시한다.
- `transcribe`는 첫 이벤트로 `{"event":"stage","stage":"decode"}`를 낸다. 큰 파일의 SHA-256 계산(중복 확인)보다 먼저 나온다.
- 이미 전사된 파일이면 `stage(decode)` → `warning(duplicate)` → `done`(기존 회의의 `meeting_id`·`meeting_dir`) 순서다. 앱은 화면을 바꾸지 않고 "이미 텍스트로 변환한 파일입니다" 알림에 **열기**를 붙인다(고치던 문장을 잃지 않게).
- 오디오 트랙이 없는 동영상은 `{"event":"error","message":"음성 파일을 읽지 못했습니다: 소리가 없는 파일입니다. 소리 없는 동영상인지 확인하세요: …","code":"audio_failed"}`, 종료 코드 1.

### 2.1 `tractus speakers <회의>` (화자 편집)

`<회의>`는 meeting_id(일부) 또는 회의 폴더 경로다. 편집 명령은 성공하면 종료 코드 0, 잘못된 인자(없는 라벨·세그먼트, 같은 화자 병합)는 stderr에 이유를 쓰고 종료 코드 1이다. 편집 뒤 앱은 transcript.json을 다시 읽는다.

| 명령 | 동작 |
| --- | --- |
| `tractus speakers <회의> list --json` | 아래 JSON 한 줄을 stdout에 출력 |
| `tractus speakers <회의> rename S1 "김민수"` | 이름 지정. `""`이면 이름을 지운다. `` []<>*_`\ `` 문자는 빠지고, `S2`·`참석자 2`처럼 자동 이름 모양인 이름은 exit 1 |
| `tractus speakers <회의> set s0012 S2` | 세그먼트 하나의 화자 변경. `S2` 대신 `new`면 다음 라벨(예: `S4`)을 만든다 |
| `tractus speakers <회의> merge S3 S1` | S3의 세그먼트를 모두 S1으로 옮기고 S3을 없앤다. S1에 이름이 없으면 S3의 이름을 이어받는다. S3의 목소리 제안은 사라진다 |
| `tractus speakers <회의> dismiss S1` | 목소리 제안을 지운다(앱의 '다름'). 거절한 사람은 `speakers.S1.dismissed`에 남아 `voices match`가 같은 참석자에 다시 제안하지 않는다(§2.7). 제안을 받아들이는 '맞음'은 제안된 이름으로 `rename`한다. rename은 언제나 제안을 지운다(거절 기록은 지우지 않는다) |

세그먼트가 하나도 남지 않은 라벨은 `speakers`에서 지워진다.

**동시 쓰기 (`<노트>/.lock`).** transcript.json을 읽고 고쳐 쓰는 모든 명령(`speakers`·`segments edit`·`voices enroll|match|forget`·`align`의 병합·`render`)은 읽기부터 쓰기까지를 `store.note_lock`(`fcntl.flock`, 노트 폴더의 숨김 파일 `.lock`) 안에서 한다. 앱이 편집하는 동안 정렬이나 목소리 매칭이 끝나도 서로의 수정을 덮어쓰지 않는다. 잠금은 프로세스가 죽으면 OS가 푼다. `.lock`은 내용이 없는 파일이고 bundle 내보내기에 들어가지 않는다.

```jsonc
// tractus speakers 01K6X3 list --json
{"meeting_id":"01K6X3…","speakers":[
  {"label":"S1","name":"김민수","display":"김민수","suggested":null,"segments":31,"talk_sec":812.4},
  {"label":"S2","name":null,"display":"S2","suggested":{"person_id":"01K…","name":"홍길동","score":0.82},"segments":18,"talk_sec":402.0}],
 "diarization":{"engine":"nemotron","model":"mlx-community/Nemotron-3-Diarization","revision":"59ed2dbf…","params":{…}}}   // 화자 분리 안 했으면 speakers [], diarization null. engine: nemotron | fluid(model FluidInference/speaker-diarization-coreml, revision df2625ac…). 예전 회의에는 engine이 없다
```

### 2.2 `tractus segments <회의> edit` (텍스트 편집)

stdin으로 JSON 객체 하나를 받는다. 앱은 argv로 실행하고(셸 없이) `TYPER_USE_RICH=0`을 준다.

```jsonc
// stdin
{"edits":[{"id":"s0012","text":"새 문장"},{"id":"s0013","text":"원문 그대로"}]}
// stdout (한 줄)
{"changed":2}
```

- 각 편집의 `text`는 앞뒤 공백을 지우고 연속 공백·줄바꿈을 한 칸으로 줄인다. 그 값이 원문 `text`와 같으면 `corrected_text = null`(교정 해제), 다르면 `corrected_text = 그 값`이다. 원문 `text`는 그대로 둔다.
- 바뀐 세그먼트에 `words`가 있으면 새 표시 텍스트에 맞게 옮긴다(§2.6). 같은 단어는 시각을 그대로 두고, 바뀌거나 새로 생긴 단어에는 `approx: true`가 붙는다.
- 처음 고칠 때 그 세그먼트의 `words`를 `words_asr`(선택 키)에 복사해 둔다. 고친 문장이 원문과 같아지면(교정 해제) 추정한 단어 대신 `words_asr`를 `words`로 정확히 되돌리고 `words_asr`를 지운다. 앱·내보내기·MCP는 `words_asr`를 읽지 않는다.
- `changed`는 `corrected_text`가 실제로 바뀐 세그먼트 수다. 0이면 파일을 쓰지 않는다.
- 없는 id, 빈 텍스트, 형식 오류(JSON 아님, `edits`가 목록이 아님, `id`·`text`가 문자열이 아님)가 하나라도 있으면 아무것도 쓰지 않고 stderr에 이유를 쓴 뒤 종료 코드 1이다.
- 저장은 화자 편집과 같다. transcript.md·vtt를 먼저, transcript.json을 마지막에 원자적으로 쓴다. 색인은 `sync(embed=False)`로 갱신한다. 본문이 바뀐 청크는 다음 임베딩 동기화(`tractus index`, 전사·요약 뒤)까지 키워드로만 찾힌다. 그런 청크의 수는 `Index.stats()['pending']`(MCP `status`의 `hint`, `tractus index` 마지막 줄)이고, `tractus index`는 이 청크만 한 번에 임베딩한다. 임베딩 모델이 바뀌면 옛 벡터는 쓸 수 없어 `pending`이 청크 전체다.
- 편집 뒤 앱은 transcript.json을 다시 읽는다. 요약(summary.*)은 다시 만들지 않는다.

### 2.3 `tractus glossary add <용어> [<용어>…]`

`$TRACTUS_HOME/glossary.md`에 `- 용어` 줄로 덧붙인다(없으면 머리말 `# 자주 쓰는 단어`와 안내 한 줄로 만든다). 앱은 찾아 바꾸기의 `바꾼 말을 자주 쓰는 단어에 추가`와, 대화 한 줄을 직접 고쳤을 때의 제안(v3.53, `vocab.termFromEdit`: 바뀐 낱말 1~2개, 자모로 비교해 소리가 비슷함, 동사·어미로 끝나지 않음, 숫자만 바뀐 것 제외, 한 번 물은 낱말은 그 화면에서 다시 묻지 않음)에서 부른다. 앞뒤 공백을 지우고, 빈 값과 이미 있는 용어(대소문자 구분)는 건너뛴다. stdout: `{"added":N,"skipped":M}`(`skipped` = 한 용어 40자·전체 300개 한도에 걸린 것. 두 한도는 측정한 값이 아니다). 용어가 `-`로 시작할 수 있으므로 앱은 `tractus glossary add -- <용어>…`처럼 `--`를 앞에 둔다. 다음 전사부터 hotwords로 들어간다.

같은 영역의 나머지 명령(`store.edit_glossary`가 `.glossary.lock` flock 안에서 읽고 쓴다: 앱 편집과 변환 중 추가가 서로 덮어쓰지 않는다. 머리말·손으로 쓴 줄·`*` 항목·들여쓰기는 그대로 남는다):

| 명령 | stdout |
| --- | --- |
| `glossary list --json` | `{"terms":[…],"max":50}` — 최근에 더한 것부터. `max`는 변환 한 번이 쓰는 개수(`asr.HOTWORDS_MAX`, 앞의 것이 먼저 남는다) |
| `glossary remove [--] <용어>…` | `{"removed":N}` — 없는 용어는 건너뜀 |
| `glossary rename <옛> <새>` | `{"changed":bool}` — 새 용어가 이미 있으면 옛 줄만 지운다. 새 용어가 1~40자가 아니면 종료 코드 2 |

앱은 v3.159부터 이 명령을 부르지 않고 `tractus-core::glossary`로 같은 규칙·같은 잠금(`.glossary.lock`)으로 직접 쓴다.

### 2.4 `tractus export <회의> --format <형식> --out <경로> [--force] [--summary KEY …] [--parts transcript,memo,marks]`

파일을 쓰고 stdout에 `{"path":"<절대 경로>"}`를 출력한다. `--out`이 이미 있으면 `--force`일 때만 덮어쓰고, 아니면 종료 코드 1이다. 모든 형식이 화자는 `store.speaker_display`(이름, 없으면 `S3` → `참석자 3`, 화자를 모르면 비움), 본문은 `corrected_text ?? text`를 쓴다. transcript.md·vtt도 같다.

| 형식 | 내용 |
| --- | --- |
| `txt` | 제목, `날짜 시각 · 길이` 줄, 빈 줄, 그다음 `[HH:MM:SS] 참석자 1: 대화 내용` (화자를 모르면 `[HH:MM:SS] 대화 내용`) |
| `md` | transcript.md와 같은 내용(메모·북마크 포함) + summary.md가 있으면 `---` 뒤에 붙인다 |
| `srt` | 번호 큐, `HH:MM:SS,mmm --> HH:MM:SS,mmm`, 본문 `참석자 1: 대화 내용` |
| `vtt` | transcript.vtt와 같다 |
| `csv` | UTF-8 BOM(utf-8-sig), 열 `시작,끝,참석자,내용`, 시각은 `HH:MM:SS` |
| `docx` | 제목, 일시·길이, `참석자 N명 (김민수, 참석자 2)`, summary.json이 있으면 요약·결정 사항·할 일, 그다음 제목 `대화 내용` 아래 시각 + **참석자** + 대화 내용. 한글 글꼴 `w:eastAsia = Apple SD Gothic Neo` |
| `bundle` | 회의 폴더의 audio.ogg(또는 audio.opus), transcript.json/md/vtt, summary.md/json, memos.json 중 있는 것을 `<회의 폴더 이름>/…`로 묶은 zip. `tracks/`는 넣지 않는다 |

**넣을 내용 고르기 (md·docx, v3.72).** `--parts`를 주면 md·docx에 고른 것만 이 순서로 넣는다: 머리(md는 frontmatter + 제목, docx는 제목·일시·참석자) → `--summary`로 준 요약들(준 순서, 여러 번 줄 수 있다. 하나도 안 주면 요약 없음) → 대화 내용(`transcript`, 메모 노트는 `메모 내용`) → 메모 탭의 메모(`memo`, 제목 `메모`) → 녹음 중 메모·북마크(`marks`, 제목 `녹음 중 메모`, 대화 사이에 끼우지 않고 따로 `[HH:MM:SS] (메모) 글`). `--parts ""`는 머리와 요약만이다. 내용이 없는 부분은 제목째 뺀다(변환 전 노트의 대화 내용 등). md는 부분 사이에 `---`를 넣고 요약의 frontmatter는 뺀다. `--parts` 없이 부르면 예전과 바이트까지 같다(`--summary` 하나 또는 없음, 녹음 중 메모는 md에서 대화 사이에 끼운다). 예외는 회의록 docx 하나로, 빠지던 칸을 채우도록 고쳤다(§2.17.1). 오류는 모두 종료 코드 2이고 파일을 쓰지 않는다: 없는 요약 key(`요약을 찾을 수 없습니다.`), 모르는 부분, `--parts` 없이 `--summary` 여러 개, 다른 형식(txt·srt·vtt·csv·bundle)에 `--parts`(`요약과 넣을 내용은 Markdown·Word에서만 고를 수 있습니다.`. `--summary` 하나는 예전처럼 무시한다).

앱(`ExportDialog.tsx`·`exportPick.ts`): 내보내기 메뉴에서 Markdown·Word를 고르면 먼저 `내보낼 내용 고르기` 창이 열린다. 항목은 이 노트에 있는 것만: 요약(`회의록` → `완성된 노트` → `이전 형식의 회의록`(옛 summary.json) → 요약 탭의 요약, 탭 순서·이름) → `대화 내용`(메모 노트는 `메모 내용`) → `메모` → `녹음 중 메모`. 처음에는 모두 고른 상태이고, 지난번에 끈 종류(요약 유형·부분. 한 번만 쓴 직접 요약은 한 종류)는 끈 채로 연다(localStorage `tractus.export`, 막히면 모두 고른 상태). 하나도 고르지 않으면 `내보내기`가 막힌다. 그다음은 예전처럼 저장 대화상자다. 다른 형식은 창 없이 바로 저장한다. Rust `export_meeting(id, format, out, summaries, parts)`는 key마다 `summaries::is_summary_key`, 부분은 `transcript|memo|marks`, `parts`는 md·docx에서만, `summaries`는 `parts`와 함께만 받는다.

### 2.5 `tractus ask` (회의 질의, Phase 6)

```text
tractus ask [--meeting <회의>] [--from YYYY-MM-DD] [--to YYYY-MM-DD] [--folder <ID|이름|none>] [--tag T]… [--provider P] [--model M] [--save] --progress-json
```

stdin으로 JSON 객체 하나를 받는다. 앱은 argv로 실행하고(셸 없이) `TYPER_USE_RICH=0`을 준다. 사람이 터미널에서 쓸 때는 질문 평문도 받는다(`{`로 시작하지 않으면 평문).

```jsonc
{"question": "오늘 결정된 예산이 얼마야?",                       // 비어 있으면 안 됨, 최대 2,000자
 "history": [{"role": "user", "content": "…"}, {"role": "assistant", "content": "…"}]}   // 생략 가능. 최근 6개 메시지, 합쳐서 12k자까지만 쓴다
```

| 범위 | 근거 | 인용 표기 |
| --- | --- | --- |
| `--meeting` 있음 | 그 회의 전사 전체(`seg_text`, 화자 표시 이름, `[s0012 00:05:31 김민수] 텍스트` 줄). 10만 자가 넘으면 그 회의 안에서 검색한 결과로 바꾼다 | `[s0012]` |
| `--meeting` 없음 | 로컬 색인 하이브리드 검색 상위 8개 청크 + 청크마다 앞뒤 세그먼트 1개. `--from`·`--to`로 회의 날짜를 거른다. 임베딩 모델이 없거나 벡터가 없는 청크는 키워드로만 찾는다(색인은 `sync(embed=False)`) | `[<meeting_id>#s0012]` |
| `--meeting` 없음 + 모아 묻는 질문 | 결정사항·할 일·기간 정리(`지난주 결정사항`, `내가 할 일`, `이번 달 회의 요약`, `what did we decide`: `ask.is_recap`)는 노트마다 저장된 요약(`summary.json`·`summaries/*.json`)에서 근거 ID가 있는 줄을 `[노트 요약]` 블록으로 보내고, 그 줄이 가리키는 세그먼트를 근거 줄로 함께 보낸다. 노트는 `--from`·`--to`가 있으면 그 기간 최근 것부터 12개, 없으면 검색에 걸린 노트 → 최근 노트 8개. 요약이 없는 노트는 검색 결과를 그대로 쓰고, 요약 있는 노트가 없으면 위 행과 같다. `sources` 이벤트에는 요약 줄을 넣지 않는다(인용할 수 있는 세그먼트만) | `[<meeting_id>#s0012]` |

인용 정리(`ask.finalize`): 나란히 붙은 인용 무리마다 같은 인용은 한 번, 노트마다 3개까지 남기고, 근거 노트가 4개 이상일 때 절반 넘는 노트를 한꺼번에 인용한 무리는 지운다(받은 근거를 다 붙인 인용이라 근거가 되지 않는다).

`--from`·`--to`는 전체 범위에서만 쓴다. `--save`는 `--meeting`과 함께만 쓸 수 있다(아니면 `error`, 종료 코드 1).

**폴더·태그 범위(v3.131).** `--folder`(폴더 ID·이름, 하위 폴더 포함, `none`이면 폴더 없는 노트)와 `--tag`(여러 번 주면 모두 붙은 노트)는 `tractus search`·`notes list`와 같은 규칙(`organize.matching_ids`)으로 노트를 고르고, 전체 범위의 **모든 근거 경로**에 건다: 검색 청크(키워드·벡터), 후속 질문에 직전 질문을 보탠 검색, 모아 묻는 질문이 요약을 읽을 노트 고르기(`recap_sources`). 맞는 노트가 없으면 오류가 아니라 LLM을 부르지 않는 근거 없는 답(`sources: []`, `no_evidence: true`)이다. 없는 폴더·잘못된 태그는 `error`(종료 코드 1). `--meeting`과 함께 주면 무시한다(기간과 같다). 범위를 좁힌 전체 범위 답의 `done`에는 `scope`가 붙는다: `{"from"?, "to"?, "folder"?: ID 또는 "none", "folder_name"?: 그때의 폴더 이름, "tag"?: [..]}`(좁히지 않았으면 키가 없다). 앱은 답 아래에 `검색 범위: ‘업무’ 폴더 · 11/3–11/10`으로 보인다. 전체 범위 답은 `chat.json`에 저장되지 않으므로(`--save`는 `--meeting` 전용) `scope`는 이벤트와 화면의 턴 상태에만 있다. 앱의 전체 노트 질문 서랍은 `기간 지정` 옆에 폴더 고르기(`모든 폴더`·`폴더 없음`·폴더 나무)를 두고 고른 폴더 ID 또는 `none`을 `ask_start`의 `folder`로 넘긴다(Rust `ask_args`가 ULID 모양·`none`만 받는다, 노트 안 질문에는 거절). 고른 값은 저장하지 않는다. 태그 고르기는 앱에 없다(CLI만).

이벤트 (stdout JSON Lines):

```jsonc
{"event":"stage","stage":"retrieve"}
{"event":"sources","sources":[{"meeting_id":"01K…","title":"3분기 예산 계획 회의","date":"2026-07-08","segment_id":"s0012","speaker":"김민수","start":176.6,"text":"…"}]}   // speaker는 표시 이름 또는 null
{"event":"stage","stage":"answer"}
{"event":"delta","text":"3분기 총 예산은 "}             // 0개 이상. 스트리밍 원문 조각 (인용 정리 전)
{"event":"done","answer":"3분기 총 예산은 … [s0012]","citations":[{"meeting_id":"01K…","segment_id":"s0012","start":176.6}],"provider":"upstage","model":"solar-pro4","no_evidence":false}
{"event":"error","message":"…","code":"llm_api"}         // 종료 코드 1. code: llm_config | llm_local_only | llm_auth | llm_rate | llm_busy | llm_model | llm_context | llm_conn | llm_api | llm_invalid (입력 오류는 없음)
{"event":"warning","code":"chat_save_failed","message":"…"}   // --save 저장 실패 (done 바로 앞). 답(done)은 그대로 나온다
```

- **앱은 `done`의 `answer`로 스트리밍 텍스트를 바꿔 표시한다.** `done`에서 인용을 정리한다: 근거(`sources`)에 있는 ID만 `[s0012]` / `[<meeting_id>#s0012]` 하나씩으로 다시 쓰고(`[s0012, s0013]` → `[s0012][s0013]`), 근거에 없는 ID는 답에서 지운다. `citations`는 답에 남은 인용을 처음 나온 순서로 중복 없이 모은 것이다.
- **`no_evidence`(v3.17)는 답에 인용이 하나도 남지 않았다는 뜻이다**(`citations`가 비었다). 거절 답이거나, 모델이 인용을 빠뜨렸거나, 인용이 모두 근거와 맞지 않은 경우다. 앱의 '근거 대화 없음' 배지는 답 문장이 아니라 이 값(옛 기록은 `citations`가 비었는지)으로 정한다. 거절 문장은 코어 버전과 질문 언어마다 달라서 비교하지 않는다. 코어에는 `ask.turn_no_evidence(turn)`이 있다: `no_evidence` 키가 있으면 그 값, 없는 옛 `chat.json` 답은 `citations`가 비었는지로 판단한다.
- 근거에 답이 없으면 답은 `노트 내용에서 답을 찾지 못했습니다.`(질문이 한국어가 아니면 같은 뜻의 질문 언어)이고 `citations`는 비어 있다. 전체 범위에서 검색 결과가 하나도 없으면 LLM을 부르지 않고 `sources: []` 다음에 바로 이 답으로 `done`을 낸다(`stage answer`·`delta` 없음).
- 공급자 해석은 `summarize`와 같다(`--provider` > `TRACTUS_LLM_PROVIDER`, `TRACTUS_LOCAL_ONLY`, 키 없음 오류 메시지 동일). 이런 오류는 첫 이벤트로 `error`가 나온다. 앱은 보내기 전에 설정된 `TRACTUS_LLM_PROVIDER`로 "질문과 관련 대화 일부가 Upstage(solar-pro4)로 전송됩니다"를 표시한다. 실제로 답한 곳(`done`의 `provider`·`model`)은 각 답 아래에 적는다. 근거가 없어 LLM을 부르지 않은 `done`은 `provider`·`model`이 `null`이다(아무것도 보내지 않았으므로 전송 안내에 쓰지 않는다).
- **전체 범위 검색은 후속 질문에 직전 사용자 질문을 보탠다**(v3.17). `그럼 그건 언제까지야?`는 단독으로 검색하면 쓸 만한 근거가 없다. 단독 질문에 모든 단어가 들어 있는 청크가 없으면, `history`의 마지막 사용자 질문 최대 2개(각 300자까지)를 앞에 붙인 질의의 결과를 단독 질문 결과와 번갈아 섞는다(`ask._hits`, 단독 결과가 앞선다). 단독 질문이 스스로 근거를 찾으면 기록을 쓰지 않는다. LLM 호출은 늘지 않고 검색은 이 Mac에서만 일어난다. 회의 범위가 10만 자를 넘어 회의 안에서 검색할 때도 같다.
- **원격 공급자로는 질문, history, `sources`의 텍스트만 보낸다.** 오디오, 요약, 다른 회의 전사는 보내지 않는다.
- 취소: 앱은 자식 프로세스를 종료한다. `chat.json`은 `done`을 내보내기 직전에 원자적으로 쓰므로, 답 도중에 끊으면 기록이 바뀌지 않고 `done`을 받았다면 이미 저장돼 있다.

`--save` (회의 범위): `done`을 내보내기 직전에 `<회의 폴더>/chat.json`에 한 쌍을 덧붙이고 최근 50개만 남겨 원자적으로 쓴다. 앱은 회의를 열 때 이 파일을 Rust에서 직접 읽어 대화 기록을 보여 준다. 파일이 없으면 새로 만든다. 깨졌거나 형식이 다르면(`schema_version` ≠ 1) 기록을 잃지 않게 덮어쓰지 않고 `warning chat_save_failed`를 낸다(답은 그대로 나온다). 색인·내보내기에는 들어가지 않는다.

```jsonc
{"schema_version":1,"meeting_id":"01K…","turns":[
  {"question":"…","answer":"… [s0012]","citations":[{"meeting_id":"01K…","segment_id":"s0012","start":176.6}],
   "provider":"upstage","model":"solar-pro4","no_evidence":false,"created_at":"2026-10-06T15:10:30+09:00"}]}
```

`--progress-json` 없이 실행하면 정리된 답을 stdout에 출력하고, 인용이 있으면 빈 줄 뒤에 `근거:`와 `[s0012 00:02:56]` 줄을 붙인다.

### 2.6 `tractus align <회의> [--force] [--progress-json]` (단어 타이밍, Phase 6)

`audio.ogg`를 디코딩해 `words`가 null인 세그먼트를 정렬하고 transcript.json·md·vtt를 다시 쓴다. `--force`면 모든 세그먼트를 다시 맞춘다. 단어는 색인하지 않으므로 색인은 갱신하지 않는다.

```jsonc
// stdout (--progress-json 없을 때, 한 줄). aligned + approximate + failed + skipped = 세그먼트 수
{"aligned":293,"approximate":1,"failed":0,"skipped":0}
// --progress-json: stage(decode) → stage(align) → progress* → done (같은 숫자를 done에 싣는다)
{"event":"done","meeting_id":"01K…","meeting_dir":"/…","aligned":293,"approximate":1,"failed":0,"skipped":0}
```

- 정렬할 세그먼트가 없으면 모델을 올리지 않고 바로 끝난다(`skipped` = 세그먼트 수).
- 모델이 없으면 `error`(`code: model_missing`, 메시지에 `hf download … --revision … --local-dir …`), 종료 코드 1.
- **정렬하는 동안 앱에서 고친 세그먼트는 덮어쓰지 않는다.** 저장 직전에 transcript.json을 다시 읽고, 표시 텍스트가 정렬을 시작할 때와 같은 세그먼트에만 `words`를 쓴다. 나머지는 `skipped`로 센다. 읽기부터 쓰기까지는 `note_lock` 안이다. `transcribe`의 align 단계도 같은 방식으로 저장한다(transcript.json이 생긴 뒤라 그 사이에 회의를 편집할 수 있다).
- **`approximate`는 모델이 단어 시각을 못 낸 세그먼트다**(60초 초과, 모델 단어 수 불일치, 모두 길이 0, 한 토큰짜리 쓰레기 출력). `words`를 null로 두지 않고 표시 텍스트의 공백 토큰을 세그먼트 전체에 고르게 펴서 **모든 단어에 `approx: true`**를 붙인다. 앱은 words가 있는 세그먼트로 그대로 보여 주고(단어 하나하나의 시각만 추정), `words[k].text == seg_text(s).split()[k]` 불변식도 그대로다. words가 있으므로 `tractus align`은 이 세그먼트를 건너뛰고, `--force`가 다시 맞춘다.
- `failed`는 표시 텍스트에 단어가 하나도 없는 세그먼트뿐이다. `words`는 null로 남는다. 스키마(required 키)는 바뀌지 않았다.
- 저장은 `store.note_lock`(`<노트>/.lock`, `fcntl.flock`) 안에서 transcript.json을 다시 읽고 쓴다. 정렬이 끝나는 순간 앱·`speakers`·`voices`가 같은 노트를 고쳐도 서로 덮어쓰지 않는다.

`words` 스키마 ([노트 파일 형식](../design/transcript-schema.md)):

```jsonc
"words": null   // 정렬 안 했거나, 표시 텍스트에 단어가 없음
"words": [{"text": "예산은", "start": 12.34, "end": 12.80}, {"text": "사억", "start": 12.80, "end": 13.20, "approx": true}]
```

- **불변식:** `words`가 null이 아니면 `words.length`가 표시 텍스트의 공백 토큰 수(Python `str.split()`, 앱은 `/\S+/g`)와 같고 `words[k].text`는 k번째 토큰과 같다. 드문 공백 문자(U+FEFF 등)에서 둘이 어긋나면 앱은 그 세그먼트를 세그먼트 단위로만 다룬다. 표시 텍스트 = `corrected_text ?? text`. 앱은 어긋나면(낙관적 편집 직후 등) 그 세그먼트의 `words`를 쓰지 않는다.
- 시각은 회의 기준 초(소수 둘째 자리)다. 세그먼트 `[start, end]` 안에 있고, 앞 단어보다 줄지 않으며, `start <= end`다. 길이 0인 단어가 있다(문장부호만 있는 토큰, 모델 출력). 실측 회의에서 6%다.
- `words_asr`(선택): 텍스트를 처음 고치기 직전의 `words` 복사본이다(같은 형식). `words`가 null이었거나 한 번도 고치지 않은 세그먼트에는 없다. 원문으로 되돌릴 때만 쓰인다(§2.2).
- `approx: true`는 텍스트 편집 뒤 시각을 추정한 단어에만 있다. 앱은 이런 단어를 클릭하면 세그먼트 시작으로 이동한다.

### 2.7 `tractus voices` (목소리 프로필, Phase 7.1)

목소리 임베딩은 생체정보(개인정보보호법 제23조 민감정보)다. `$TRACTUS_HOME/voices.json`(권한 0600)에만 저장하고 이 Mac 밖으로 보내지 않는다. 회의 폴더·transcript.json·MCP·LLM·색인·내보내기·로그·stdout 어디에도 벡터를 쓰지 않는다 ([초기 설계 기록 §2.5](../history/architecture-decisions.md)).

| 명령 | 동작 · stdout (한 줄 JSON) |
| --- | --- |
| `tractus voices list --json` | `{"people":[{"id","name","samples","created_at"}],"reenroll":false,"model_present":true}`. `reenroll: true`면 모델이 바뀌어 등록된 목소리를 매칭에 쓰지 않는다(다시 등록 필요). `model_present`: 목소리 인식 파일이 있고 sha256이 맞아 쓸 수 있다 |
| `tractus voices enroll <회의> S1 --name 홍길동 --consent` | 그 화자를 `홍길동`으로 확정(= `speakers rename`)하고 목소리 표본을 더한다. 이름이 정확히 같은 사람에 붙고(최대 5개, 넘으면 가장 오래된 것을 버림) 없으면 새 사람. `{"person_id","name","samples"}`. `--consent`가 없으면 동의 안내와 함께 **종료 코드 2**. 없는 라벨·쓸 수 없는 이름·1.5초 이상 이어 말한 구간이 없음·모델 없음은 종료 코드 1이고 아무것도 바꾸지 않는다. 임베딩 뒤 voices.json → transcript.json 순서로 쓰고, transcript.json 쓰기가 실패하면 voices.json을 이전 상태로 되돌린다 |
| `tractus voices forget <이름\|id>` | 사람을 지우고, 모든 노트에 남은 그 사람의 제안·거절 기록과 끝나지 않은 변환 작업(`.job.json`)의 제안도 지운다(확정한 이름은 그대로). 변환 중인 작업은 저장 직전에 등록 여부를 다시 확인한다. `{"forgotten":N}` |
| `tractus voices match <회의> [--progress-json]` | 기존 회의의 제안을 다시 계산한다. 이름을 확정한 화자와, 이 회의에서 이미 확정된 이름의 사람은 건너뛴다. 사용자가 `dismiss`한 사람(`speakers[라벨].dismissed`)은 그 참석자에 다시 제안하지 않는다(다른 참석자에는 제안할 수 있다). `{"suggested":N}`. `--progress-json`: `stage(decode)` → `stage(voices)` → `done{…, "suggested":N}`. 등록된 사람이 없으면 오디오를 읽지 않고 `{"suggested":0}` |

transcript.json의 제안 ([노트 파일 형식](../design/transcript-schema.md)):

```jsonc
"speakers": {"S2": {"name": null, "suggested": {"person_id": "01K…", "name": "홍길동", "score": 0.82}, "dismissed": ["01K…"]}}   // dismissed: 사용자가 '다름'으로 거절한 person_id (선택). bundle에는 name만 나간다
```

- `name`은 언제나 **사용자가 확정한 이름**이다. 제안은 이름이 없는 화자에만 있다. 앱은 배지 "홍길동 님인가요? (일치율 82%)"(`score` × 100, 반올림)와 **맞음**(→ `speakers rename S2 홍길동`)·**다름**(→ `speakers dismiss S2`)을 보여 준다.
- 표시 이름은 제안을 쓰지 않는다(`S2`). md·vtt·요약·MCP·색인·내보내기도 같다. `bundle`의 transcript.json에는 `suggested`가 없다.
- 등록은 앱의 이름 바꾸기 대화상자에서 '이 참석자 목소리 등록 (다음 녹음에서 자동 인식)'과 동의 확인("본인이거나 녹음·등록에 동의를 받은 사람입니다")을 둘 다 체크했을 때만 `voices enroll --consent`로 한다(이름 바꾸기도 같이 된다).
- 모델 파일: `$TRACTUS_MODELS_DIR/3dspeaker-campplus-zh-en/3dspeaker_speech_campplus_sv_zh_en_16k-common_advanced.onnx`. sha256이 다르면 오류(다른 모델의 벡터와 비교하지 않게).

### 2.7.1 `tractus render <노트>|--all` (문서 다시 만들기)

transcript.json은 그대로 두고 transcript.md·vtt만 다시 만든다. 표시 문구(`참석자 N` 등)가 바뀐 뒤 기존 노트에 반영할 때 쓴다. 노트마다 `note_lock` 안에서 쓰고, 읽을 수 없는 노트는 `--all`에서 건너뛰며 stderr에 알린다. stdout: `{"rendered":N}`. 노트 하나와 `--all` 중 정확히 하나만 지정한다(아니면 종료 코드 2).

### 2.7.2 끝난 노트에 남은 `.job.json`

`transcript.json`이 있으면 그 노트는 끝난 것이다. 변환 마지막에 transcript.json을 쓴 직후 끊겨 `.job.json`·`.chunks.jsonl`이 함께 남아도 이어하기 대상이 아니고, `find_job`·`find_transcribed`·`find_meeting_dir`가 그 파일들을 지운다. 앱의 삭제 거절도 같은 기준이다: `.job.json`이 있고 `transcript.json`이 **없을 때만** 거절한다(변환이 끝나지 않은 노트). 둘 다 있으면 끝난 노트이므로 삭제할 수 있다(`removal.rs`).

### 2.8 `tractus live` (실시간 자막, Phase 7.2)

```text
tractus live --recording <녹음 폴더> [--progress-json] [--speakers] [--force] [--engine lite|std]
```

녹음하는 동안 자막을 **미리보기로만** 보여 준다. Qwen3-ASR 0.6B로 발화마다 전사하고 아무것도 저장하지 않는다. 정식 전사는 녹음을 멈춘 뒤 지금처럼 `transcribe --recording`이 만든다 ([초기 설계 기록 §2.6](../history/architecture-decisions.md)).

- **입력:** tractus-rec가 쓰는 중인 `<dir>`. `recording.json`의 `tracks`를 읽는다. 아직 없으면 5초까지 기다리고, 끝내 없으면 있는 `mic.wav`·`system.wav`를 쓴다. 둘 다 없으면 `error`다. 트랙이 여럿이면 표본 위치끼리 더해 자른다(배치 전사의 amix normalize=0과 같다).
- **앱 실행:** 설정 "녹음 중 실시간 텍스트 변환 (미리보기)"을 켰을 때만 녹음이 시작되면 띄운다. argv로 실행하고(셸 없이) `TYPER_USE_RICH=0`을 준다. `<dir>`은 그 녹음의 폴더다. 회의를 여는 job으로 세지 않는다.
- **정지:** stdin `stop` 줄, stdin EOF, SIGTERM이면 남은 오디오를 마무리하고 `done`을 낸 뒤 종료 코드 0으로 끝난다(실측 0.2초, 상한 약 2초). **모델을 올리는 중에 정지가 오면** VAD·ASR 모델 사이에서 멈춘다: 아직 시작하지 않은 모델은 올리지 않고(ASR 0.6B 로드가 1–2초라 이것이 상한을 지킨다), 자막 없이 `done`(`audio_sec` 0)으로 끝난다. 이미 올리는 중인 모델 하나는 끝나기를 기다린다. 앱은 녹음을 멈출 때 먼저 `stop`을 보내고 끝나기를 기다린다(5초 넘으면 kill). 그다음 지금과 같이 `transcribe --recording`을 시작한다. 앱이 죽으면 stdin EOF로 같이 끝난다.
- **밀림 방어:** 루프는 step마다 디스크의 오디오를 모두 읽는다. 라이브 끝에서 `MAX_LAG_S`(10초)보다 뒤처진 발화는 **ASR을 돌리기 전에** 건너뛴다(`live_lagging` 경고 한 번, `done.stats.dropped_finals`). 보이던 `partial`이 있으면 그 문장으로 `final`을 내 화면에 `partial`이 남지 않게 한다. 그러므로 `final`이 나올 때 그 발화는 라이브 끝에서 약 10초 + ASR 한 번 안에 있다. 쌓인 양이 step 끝에서도 10초를 넘으면 밀린 오디오를 통째로 건너뛴다.
- **터미널:** `--progress-json` 없이 실행하면 이벤트를 내지 않고 확정된 자막만 `[mm:ss] 문장`(화자가 있으면 `[mm:ss] S1: 문장`) 줄로 stdout에 찍는다. `SIGINT`·`SIGTERM` 핸들러는 실행하는 동안만 걸고 끝나면 원래대로 되돌린다.
- **`--engine lite|std` (개발·벤치 전용, 앱은 쓰지 않는다):** 기본 `lite`(0.6B)가 위 동작 그대로다. `std`는 표준 엔진(1.7B)으로 같은 코드 경로를 돌려 실시간이 가능한지 재는 용도다. 기능 잠금(`capabilities`의 `live`)은 여전히 0.6B를 요구한다.
- **표준 엔진(1.7B)으로도 되는지 잰 결과 (2026-10-14, M3 16GB): 안 된다 (`not_feasible`). 그래서 실시간 텍스트 변환은 계속 가벼운 엔진(0.6B)만 쓴다.** 같은 코드 경로를 `--engine std`로 가상 `say` 대화(68초 두 번, 334초 한 번, 실시간)에 돌렸다. 판정 기준은 (a) `live_lagging` 경고·버려진 `final` 없음, (b) 확정 지연 p95 1.0초 이하(+25%인 1.25초까지는 단서를 달고 가능), (c) ASR 시간/오디오 길이 0.5 이하, (d) 최대 footprint 4.5GB 이하, (e) 5분 실행 중 메모리 증가 10% 이하이고 전부 통과해야 가능이다.

  | 지표 | 가벼운 엔진 (0.6B) | 표준 엔진 (1.7B) | 기준 |
  | --- | --- | --- | --- |
  | 확정 지연 p95 | 0.80–1.01초 (조용할 때 0.76초) | **1.59 · 1.73 · 1.95초** (68초 두 번·334초). p50 0.99–1.22초. 68초 실행의 p95는 발화 9개의 최댓값에 가까워 334초(발화 45개) 값이 더 믿을 만하다 | 1.0초 이하. **+59% ~ +95%라 단서 한도 1.25초도 넘는다** |
  | ASR 시간 / 오디오 길이 | 0.14–0.17 (조용할 때 0.118) | 0.29–0.33 | 0.5 이하, 통과 |
  | 최대 footprint | 1.85GB | 3.42–3.43GB (정상 상태 2.58GB, 순간 최대 3.4GB) | 4.5GB 이하, 통과 |
  | 켠 직후 점유(무음 30초) | 1.14GB | 2.54GB (**+1.40GB**) | — |
  | 334초 동안 메모리 증가 | +0.1% | +0.0% (구간별 최대 3.43 → 3.42GB) | 10% 이하, 통과 |
  | `live_lagging`·버려진 `final` | 0 · 0 | 0 · 0 (건너뛴 `partial` 2 · 2 · 9) | 없음, 통과 |
  | CER (`say` 대본 대비) | 0.150 (68초) · 0.164 (334초) | 0.186 (68초) · 0.178 (334초) | 참고. 표준이 더 낫지 않다 |

  이유: 1.7B는 호출마다 ASR 시간이 약 두 배(0.3 대 0.15)이고, 확정 지연은 설계상 무음 대기 0.51초에 ASR 한 번이 더해진다. 표준 엔진의 처리 지연 p95(무음 대기를 뺀 값)가 1.03–1.59초로 가벼운 엔진의 0.24–0.89초보다 길다. 실시간 속도(RTF)와 메모리는 문제가 없고 **확정 지연만 기준을 넘는다.** 품질에서 얻는 것도 없다(이 가상 음성 기준). 실행 중 부하 평균이 3–6이었다(백그라운드 보안 프로그램). 가벼운 엔진도 조용할 때보다 느려졌지만(p95 0.76 → 0.80–1.01초) 표준 엔진의 초과는 그걸로 설명되지 않는 크기라 다시 재지 않았다. 다시 따져 볼 길은 무음 대기를 늘리거나 미리보기 주기를 줄이는 것, 조용한 Mac에서 다시 재는 것이다. 결과 전체는 `bench/results/live_summary.json`의 `engine`·`run`.
- **메모리:** 물리 메모리 16GB 미만이면 `--force` 없이는 `error`(`code: live_low_memory`), 종료 코드 1이다. 앱과 기본 경로는 1.7B를 올리지 않는다(가벼운 엔진의 실측 최대 footprint 1.85GB. 표준 엔진은 위 실측대로 지연 때문에 쓰지 않는다).
- **화자:** 기본은 `speaker: null`이다. `--speakers`를 주면 Nemotron 스트리밍으로 `"S1"`…을 붙인다. 미리보기 안에서만 쓰는 라벨이라 최종 전사의 라벨과 다를 수 있다. GPU 사용률 증가분이 약 세 배가 되므로 앱은 쓰지 않는다([초기 설계 기록 §2.6](../history/architecture-decisions.md)).
- 모델(`silero-vad-v6`, `qwen3-asr-0.6b-8bit`)이 없으면 `error`(`code: model_missing`, 메시지에 `hf download …`), 종료 코드 1.

이벤트 (stdout JSON Lines):

```jsonc
{"event":"stage","stage":"live_load"}     // 녹음 파일을 기다리고 모델을 올린다 (약 2초). 그동안 쌓인 오디오는 뒤에 따라잡는다
{"event":"stage","stage":"live"}
{"event":"live","kind":"partial","id":"l0001","start":12.34,"end":15.40,"text":"오늘 회의는 다음 분기","speaker":null}
{"event":"live","kind":"final","id":"l0001","start":12.34,"end":16.02,"text":"오늘 회의는 다음 분기 예산 검토입니다.","speaker":null}
{"event":"warning","code":"live_lagging","message":"…"}  // 녹음을 따라가지 못해 밀린 구간을 건너뜀 (한 번만). 녹음·정식 전사에는 영향 없음
{"event":"done","stats":{"audio_sec":68.2,"asr_sec":8.1,"asr_rtf":0.119,"asr_calls":41,"finals":14,"partials":27,"skipped_partials":0,"dropped_finals":0,"peak_memory_gb":1.68}}
{"event":"error","message":"…","code":"live_failed"}   // 종료 코드 1. code: live_low_memory | model_missing | live_failed
```

- `start`·`end`는 녹음 시작 기준 초(소수 둘째 자리)다. `id`는 발화마다 `l0001`부터 늘어난다. 너무 짧아 버린 발화(기침·클릭)는 번호를 쓰지 않지만, **뒤처져 건너뛴 발화는 번호가 이미 매겨져 있어 `id`에 빈 번호가 생긴다.** `id`는 오름차순일 뿐 연속이라고 가정하지 않는다.
- **같은 `id`의 `partial`은 앞의 `partial`을 바꾸고, `final`은 그 `id`의 `partial`을 바꾼다.** `final` 뒤에는 같은 `id`가 다시 오지 않는다. `id` 순서는 시각 순서다.
- `partial`은 말이 이어지는 동안 약 3초마다, 그리고 0.19초 쉼마다 나온다. 쉼에서 나온 `partial`은 보통 0.3초 뒤 같은 문장의 `final`로 바뀐다. 뒤처지면 `partial`부터 건너뛴다.
- **`final`의 `text`가 빈 문자열이면 그 `id`의 줄을 지운다.** 보여 준 `partial`이 있을 때만 나온다(보여 준 적 없는 빈 발화는 아무 이벤트도 내지 않는다).
- `warning`은 종료가 아니다. 이 밖에 `--speakers`에서만 `diarizer_missing`·`diarizer_failed`가 나올 수 있다(화자 없이 계속).
- `done.stats`는 측정용이다. 앱은 쓰지 않아도 된다. 키는 늘어날 수 있다.

### 2.9 노트·녹음 삭제 (앱 전용, 코어 변경 없음)

삭제는 **앱만** 한다. `tractus delete`도, MCP 삭제 도구도 만들지 않았다. 이유:

- 검색 색인은 이미 폴더가 사라지면 스스로 정리한다(`Index.sync`: 없어진 노트의 청크·키워드 색인(`chunks_fts`)·벡터(`chunks_vec`)를 지운다, 임베더는 올리지 않는다.). `tractus index`·`search`·`ask`·MCP 모두 동기화부터 하므로 지워진 노트는 검색·질문에 나오지 않는다.
- 에이전트(MCP·CLI)가 사용자의 노트를 지우게 할 이유가 없다. 지우는 일은 확인 대화상자를 거치는 사람의 동작이다.

Tauri 명령 (`src-tauri/src/removal.rs`, `lib.rs`):

| 명령 | 인수 | 하는 일 |
| --- | --- | --- |
| `delete_meeting` | `id` (meeting_id) | `$TRACTUS_HOME/meetings/<폴더>`를 macOS 휴지통으로 옮긴다. 반환값 없음 |
| `delete_recording` | `dir` (녹음 폴더 절대 경로) | 변환 전 녹음 `$TRACTUS_HOME/recordings/<ULID>`를 휴지통으로 옮긴다 |

- **휴지통:** `trash` 크레이트(MIT) + `NSFileManager trashItemAtURL`. Finder 자동화 권한이 필요 없고 entitlement도 필요 없다(앱은 샌드박스가 아니다). 일부 시스템에서는 'Put Back'이 보이지 않을 수 있으므로 앱 안내는 "휴지통에서 폴더를 꺼내 원래 폴더에 다시 넣으세요"라고 쓴다. 영구 삭제는 하지 않는다.
- **검사(전부 통과해야 옮긴다):** ID는 영숫자만(`..`·`/`·`\` 거절) → `find_dir`로 폴더를 찾고(없으면 "노트를 찾을 수 없습니다") → 폴더가 `meetings/` 바로 아래의 진짜 폴더여야 한다(`symlink_metadata`로 링크 거절, 정규화한 부모가 정규화한 `meetings/`와 같아야 한다. `meetings/` 자체가 다른 곳으로 연결돼 있어도 그 아래 폴더는 허용) → `.job.json`이 있고 `transcript.json`이 없으면 거절(변환이 끝나지 않은 노트. 둘 다 있으면 끝난 노트라 허용, §2.7.2) → 그 노트를 쓰는 작업이 있으면 거절 → `transcript.json`의 `meeting_id`가 같아야 한다. 녹음은 `is_recording_dir`(ULID, `recordings/` 바로 아래) + 같은 폴더 검사 + 녹음·변환 중이면 거절.
- **쓰는 중 표시(`AppState.busy`):** `job_start`(`summarize`·`align`은 노트 ID, `transcribe`는 녹음 폴더, `import`는 `<import>`), `ask_start`(`--meeting`이 있는 질문은 그 노트), `rec_start`(녹음 폴더)가 프로세스 시작 때 대상을 올리고 `exit` 이벤트에서 내린다. 짧은 명령(`edit_segments`·`edit_speakers`·`export_meeting`·`voices_enroll`)도 호출하는 동안 그 노트를 올린다(`BusyGuard`, 끝나면 Drop으로 내림). 전체 질문(`--meeting` 없음)은 표시하지 않는다.
- **삭제와 저장 줄(앱):** 노트마다 하나의 저장 줄(`editQueue.ts`)에 문장 수정·참석자 편집·목소리 등록·내보내기가 선다. 삭제 확인을 누르면 줄을 막고(새 수정은 `노트를 삭제하는 중이라 지금은 수정할 수 없습니다`) 저장 중인 작업이 끝나길 기다린 뒤 `delete_meeting`을 부른다. Rust의 쓰는 중 표시는 그 사이를 뚫은 호출에 대한 방어선이다(없는 노트로 실패하지 않고 `이 노트를 처리하는 중이라 …` 문장으로 거절).
- **색인 정리:** 성공하면 백그라운드로 MCP `status`를 부른다(= `sync(embed=False)`). 실패해도 삭제는 성공이다(검색·질문이 먼저 동기화하므로 지워진 노트는 나오지 않는다).
- **오류 문자열:** 첫 줄이 화면 문장, 둘째 줄부터가 원래 오류(앱이 `자세히`로 접는다).
- **건드리지 않는 것:** 목소리 프로필(`voices.json`)과 자주 쓰는 단어(`glossary.md`)는 노트 데이터가 아니다. 노트를 지워도 그대로다.

### 2.10 `tractus note` (메모 노트와 제목 바꾸기, v3.18)

노트 제목을 바꾸고, 녹음 없이 직접 쓰는 **메모 노트**를 만든다. 세 명령 모두 stdout에 JSON 한 줄을 쓰고, 입력 오류는 종료 코드 2와 stderr 마지막 줄의 문장(WORDS.md §4.7)이다. 성공하면 키워드 색인을 조용히 갱신한다(`sync(embed=False)`, 바뀐 청크의 벡터는 대기 상태이고 앱의 조용한 색인 작업이 채운다).

| 명령 | stdin | stdout | 오류 (종료 코드 2, 아무것도 쓰지 않음) |
| --- | --- | --- | --- |
| `tractus note new [--title T]` | 선택. `{"title"?: str, "body"?: str, "event"?: 일정}`. 비었거나 터미널이면 빈 메모 | `{"meeting_id": "01K…", "meeting_dir": "<절대 경로>"}` | 입력 형식, 제목 120자 초과, 본문 200,000자·5,000줄 초과, 일정이 `clean_event`를 통과하지 못함(`일정 정보가 올바르지 않습니다`) |
| `tractus note save <노트>` | `{"body": str}` (필수, 본문 통째로) | `{"saved": true, "segments": N, "changed": bool, "kind": "memo"\|"recording"}` (`N`: 메모의 줄 수. 메모 노트는 세그먼트 수와 같다) | 입력 형식, 한도 초과, 노트 없음. **메모 노트와 녹음 노트 모두 된다**(녹음 노트는 아래 "녹음 노트의 메모") |
| `tractus note title <노트>` | `{"title": str}` (필수) | `{"title": "<정리된 제목>"}` | 비었음, 120자 초과, 입력 형식, 노트 없음 |

- **제목 우선순위(`note new`):** `--title` > stdin의 `title` > 일정 제목(`event`가 있을 때, 120자로 자름) > `메모 HH:MM`(이 Mac의 현지 시각).
- **일정 메모(`note new`의 `event`, v3.132):** 녹음 폴더의 `event.json`과 같은 꼴(§2.19)이고 `calendar_event.clean_event`로 검사한다. 노트 폴더에 `event.json`을 transcript.json보다 먼저 쓴다: 녹음으로 만든 노트와 똑같이 이번 주 띠가 일정과 잇고(§3.6), 나중에 이 노트에 녹음을 추가하면(§2.11) 참석자 이름이 hotwords가 된다. 폴더는 `$TRACTUS_HOME/meetings/<YYYY-MM-DD>_<제목>_<ULID>/`(기존 `meeting_dir_name` 규칙).
- **제목 정리(`store.one_line` + 길이):** 공백·줄바꿈은 한 칸, 제어 문자는 뺀다. 1–120자(코드 포인트 기준, 이모지 하나는 1자). `note title`은 녹음·메모 모두 된다. **폴더 이름은 바꾸지 않는다**(찾는 기준은 ULID, 앱도 meeting_id로 찾는다). `note_lock` 안에서 transcript.json(+ md·vtt 다시 쓰기), `summary.json`의 `title`, `summary.md`의 첫 `# ` 줄을 새 제목으로 바꾸고(요약이 없으면 건너뜀), 색인을 갱신한다. 같은 제목이면 아무것도 다시 쓰지 않는다.
- **본문 정리(`note save`·`note new`):** `\r\n`·`\r` → `\n`, `\n`·`\t` 외의 제어 문자(C0·C1·DEL)는 뺀다. 줄 앞뒤 공백은 본문에 그대로 두되 세그먼트 텍스트에서는 `strip()`한다.

**메모 노트의 transcript.json** (schema_version 2, 평범한 노트 폴더다):

```jsonc
{ "schema_version": 2, "kind": "memo", "meeting_id": "01K…", "title": "장보기", "created_at": "2026-10-13T13:09:21+09:00",
  "audio": { "file": null, "duration_sec": 0, "source": "memo", "sha256": null },
  "body": "우유\n\n계란",          // 사용자 글 그대로 (\n 줄바꿈)
  "seg_seq": 2,                     // 마지막으로 낸 세그먼트 번호 (지워도 줄지 않는다)
  "speakers": {}, "diarization": null,
  "segments": [ { "id": "s0001", "start": 0.0, "end": 0.0, "text": "우유", "lang": null, "speaker": null, "corrected_text": null, "words": null, "line": 1 },
                { "id": "s0002", "start": 0.0, "end": 0.0, "text": "계란", "lang": null, "speaker": null, "corrected_text": null, "words": null, "line": 3 } ] }
```

- **`kind`가 없으면 녹음 노트다.** 옛 파일을 고치지 않는다. 판별은 `store.is_memo(t)`.
- **세그먼트 = 본문의 비어 있지 않은 줄**(`notes.derive_segments`). `line`은 본문을 `\n`으로 나눴을 때의 1부터 센 줄 번호(빈 줄 포함, 입력창의 줄과 같다). 앱은 `body`가 진실이고 `segments`는 거기서 만든 파생물이다.
- **ID 유지:** `note save`는 옛 세그먼트 텍스트 목록과 새 줄 목록을 `difflib.SequenceMatcher`로 맞춘다. 같은 줄은 ID를 이어받고, 같은 자리에서 고친 줄(`replace` 구간의 앞 `min(옛, 새)`개)도 ID를 이어받는다(**지시서에서의 변경:** 고친 줄에 새 ID를 주면 타자 한 번마다 ID가 소진돼 요약의 근거가 금방 끊긴다). 그 밖의 새 줄은 `seg_seq` 다음 번호를 받는다. 번호는 `s9999` 다음에 처음으로 돌아가 쓰이지 않는 번호를 고른다(ID 형식이 `s\d{4}`라 5자리를 쓰지 않는다. 그래서 줄 수 한도가 5,000이다). 줄이 지워지면 그 ID를 가리키던 요약 근거는 앱이 "없는 대화"로 처리한다.
- **요약이 낡았는지**는 앱이 정한다(앱이 센 편집 횟수). 코어는 `note save`가 `"changed": true`를 돌려줄 때만(본문 또는 세그먼트가 실제로 바뀜) 앱이 편집 횟수를 올릴 수 있게 한다.
- **md:** frontmatter `meeting_id`·`title`·`created_at`·`kind: memo`(`duration`·`asr_model` 없음), `# 제목`, 줄마다 빈 줄로 나눈 문단. **vtt는 만들지 않는다**(`render_files`가 메모는 건너뛴다).
- **다른 기능과의 관계:** 색인·검색(`Hit.segments[].line`, `start`·`end`는 0), `ask`(근거·인용에 `line`, 프롬프트 줄은 `[s0003] 내용`), `summarize`(시각 없는 프롬프트 `메모 제목: …`/`[s0001] …`와 메모용 시스템 문구, `summary.md`에 시각 없음), `export`(아래), MCP(`list_meetings.kind`, `search_meetings`·`get_transcript`의 시각 자리는 `n번째 줄`, 안내문에 한 줄 추가), 삭제(폴더째 휴지통, 변경 없음)가 그대로 동작한다.
- **export:** `txt`(제목, 일시, 빈 줄, 본문 그대로), `md`(transcript.md + 요약), `csv`(`줄,내용`), `docx`(일시만, 제목 `메모 내용`), `bundle`(audio·vtt 없음)은 된다. **`srt`·`vtt`는 종료 코드 2 + `메모는 자막 파일로 내보낼 수 없습니다.`** (`export.UnsupportedFormat`, `MEMO_FORMATS`).
- **거절하는 명령(종료 코드 2):** `align`(`no_audio` 코드), `speakers rename|set|merge|dismiss`, `segments edit`, `voices enroll`. `voices match`·`render`·`index`·`search`는 그대로 돌고 메모에는 할 일이 없다. `live`·`transcribe`는 녹음 전용이다.
- **한도:** 본문 200,000자(`notes.MAX_BODY`), 비어 있지 않은 줄 5,000개(`notes.MAX_LINES`), 제목 120자.
- **동시성:** `note save`·`note title`은 `edit_transcript`(= `note_lock`) 안에서 읽고 쓰므로 앱의 다른 편집과 서로 덮어쓰지 않는다. 같은 노트에 저장이 겹치면 나중 것이 이긴다(본문을 통째로 쓴다). 앱은 노트마다 저장 줄(`editQueue`)로 직렬화한다.

#### 녹음 노트의 메모 (오른쪽 패널 메모 탭, v3.18)

녹음 노트(`kind` 없음)도 사용자가 직접 적은 메모를 가질 수 있다. 앱은 오른쪽 패널의 마지막 탭(요약 / 회의록 / 택트 / 메모)에서 쓰고, 같은 `tractus note save <노트>`로 저장한다. 메모 노트가 입력창이 본문 전체인 노트라면 이것은 **녹음 옆에 붙는 글**이다. 녹음 중 남기는 메모·북마크(`memos.json`)와는 다른 것이다.

```jsonc
// transcript.json (녹음 노트)에 선택 키 "memo"가 생긴다. 없으면 메모가 없는 것이다 (옛 노트는 migration 없이 그대로)
"memo": { "body": "예산은 동결합니다\n\n견적은 김철수 님이 받습니다",   // 사용자 글 그대로 (\n 줄바꿈, clean_body를 거친 것)
          "lines": [ { "id": "m0001", "line": 1, "text": "예산은 동결합니다" },    // 비어 있지 않은 줄마다 하나, line = 1부터 센 줄 번호(빈 줄 포함)
                     { "id": "m0002", "line": 3, "text": "견적은 김철수 님이 받습니다" } ],
          "seq": 2 }                                                                // 마지막으로 낸 번호 (지워도 줄지 않는다)
```

- **저장:** `note save`는 `edit_transcript`(= `note_lock`) 안에서 `memo` 블록만 쓴다. `segments`·`words`·`speakers`·`summary`·오디오는 건드리지 않는다. **본문이 비었거나 공백뿐이면 `memo` 키를 지운다**(`changed`는 지울 것이 있었을 때만 true). 그래서 비운 뒤 다시 쓰면 번호가 `m0001`부터 새로 시작한다(요약에 남은 옛 `m` 근거가 새 줄과 겹칠 수 있음 — `ponytail` 주석). 한도·정리(`clean_body`, 200,000자, 5,000줄, 제어 문자, `\r\n`)와 오류 문장은 메모 노트와 같다. 같은 본문이면 다시 쓰지 않는다.
- **줄 ID `m####`**는 ASR 세그먼트 ID `s####`와 **다른 번호 공간**이다. 유지 규칙은 메모 노트와 같은 코드(`notes.derive_lines(body, old, seq, prefix)`: 같은 줄·같은 자리에서 고친 줄·끼워 넣으며 고친 줄(닮은 정도 0.5 이상)은 ID를 잇고, 새 줄은 `seq` 다음 번호, `m9999` 다음은 처음으로 돌아가 빈 번호). `store.memo_lines(t)`가 `[{id, line, text}]`를 돌려주고, 키가 없거나 형식이 달라도(손상·옛 노트) 빈 목록이다. 메모 노트(`kind: memo`)에는 `memo` 키가 없다(세그먼트가 메모).
- **transcript.md:** 대화 내용 뒤에 `## 메모` 절(줄마다 문단). **transcript.vtt는 그대로**(자막만).
- **색인·검색:** 메모 줄은 ASR 청크와 섞이지 않는 **자기 청크**(`store.memo_segments`: `start=end=0`, `line`, `source: "memo"`)로 같은 노트의 청크 뒤에 들어간다. 스키마는 그대로다(청크의 `segments` JSON에 `source`가 실린다). `Hit.segments[]`에 `{"id": "m0003", "line": n, "source": "memo", "start": 0.0, "end": 0.0, "text", "speaker": null}`, `Hit.source`는 `"memo"` \| `"transcript"`. 본문이 바뀌면 transcript.json이 바뀌어 다시 색인되고, 본문이 그대로인 청크는 벡터를 옮겨 쓴다.
- **MCP:** `search_meetings`의 세그먼트에 `source`(`"transcript"`\|`"memo"`)가 더해지고 메모 줄은 `id` `m0003`, `line` n(메모 본문의 줄 번호, 메모 노트의 줄에도 붙는다. 그 밖에는 null), `time` `메모 n번째 줄`, `cite` `[meeting_id#m0003 메모 n번째 줄]`이다. 앱은 `line`을 먼저 읽고, 없으면 `time`에서 줄 번호를 읽는다. `get_transcript`는 **마지막 쪽(`(끝)`) 뒤**에 `memo (사용자가 직접 적은 메모, 음성 인식 아님, N줄):` 구간과 줄마다 `[m0003 메모 n번째 줄] 텍스트`를 붙인다(중간 쪽에는 없다, 쪽 나누기는 ASR 세그먼트 기준). `list_meetings`(`segments` = ASR 세그먼트 수)는 그대로. `save_summary`는 `segment_ids`를 ASR ID ∪ 메모 ID로 검증하고, `list_action_items`의 `cite`는 전사 근거가 있으면 그 시각, 메모 줄뿐이면 `메모 n번째 줄`이다.
- **택트에게 하는 질문:** 노트의 근거에 메모 줄이 **따로 라벨 붙은 블록 `[내가 적은 메모]`**(줄마다 `[m0003] 내용`)로 들어가고(노트 제목 줄 다음, **대화 기록보다 앞**이다. 뒤에 두었더니 solar-pro4가 20회 중 5회 메모를 못 보고 '근거 없음'으로 답해 앞으로 옮겼다(0/40). 메모와 대화가 함께 있으면 대화에는 `[대화 기록]` 라벨이 붙는다), 이때만 시스템 프롬프트에 메모 규칙(`ask.MEMO_PROMPT`)이 붙는다(메모 없는 노트의 프롬프트는 글자 하나 다르지 않다). 근거 형식 `{"segment_id": "m0003", "line": n, "source": "memo", "start": 0.0, …}`. `finalize`는 `[m0003]`·`[meeting_id#m0003]`을 근거와 대조해 받고, 인용은 `{"meeting_id", "segment_id": "m0003", "start": 0.0, "line": n, "source": "memo"}`(`source`는 메모 줄에만)다. 전체 범위 검색은 메모 청크를 포함하고 메모 줄도 앞뒤 1줄씩 함께 보낸다(ASR 대화와는 따로). 원격으로 나가는 것은 근거로 고른 줄뿐이라 데이터 최소화 규칙은 그대로다. `tractus ask`의 터미널 인용은 `[m0003 메모 n번째 줄]`.
- **요약:** 프롬프트 끝에 `사용자가 적은 메모:` 블록(줄마다 `[m0003] 내용`, 시각 없음)이 붙고 시스템 프롬프트에 `RECORDING_MEMO_PROMPT`가 붙는다. 요약 항목은 `segment_ids`에 `m` ID를 쓸 수 있다. 검증은 ASR ID ∪ 메모 ID. `summary.md`의 위치는 전사 근거 `[HH:MM:SS]`(주제는 `[시작–끝]`), 메모 근거 `메모 n번째 줄`(여러 줄이면 `메모 n–m번째 줄`), 섞이면 `[00:00:03–00:01:05, 메모 3번째 줄]`. 요약 JSON의 `segment_ids`에는 `m0003`이 그대로 남는다(앱은 현재 줄 번호를 다시 찾는다). 요약이 낡았는지는 앱이 정한다(메모 저장도 편집 횟수를 올린다, 코어가 더하는 것은 없다).
- **내보내기:** `txt`(대화 뒤 빈 줄, `메모`, 빈 줄, 줄마다), `md`(transcript.md와 같은 `## 메모` 절), `csv`(**표 모양 그대로 4열**, 대화 행 뒤에 `메모 n번째 줄,,,내용` 행: 시작 칸이 위치 표시. utf-8-sig 유지), `docx`(`대화 내용` 뒤 제목 `메모`, 줄마다 문단), `bundle`(transcript.json·md에 이미 포함). `srt`·`vtt`는 그대로(자막에 메모를 넣지 않는다).
- **위치 표기:** `store.stamp(s)`는 `source == "memo"`면 `메모 n번째 줄`, 메모 노트의 줄(`line`만)이면 `n번째 줄`, 그 밖에는 `HH:MM:SS`.
- **동시성:** 메모 저장과 문장 교정·참석자 편집·목소리 등록·정렬 병합이 모두 `note_lock` 안에서 읽고 쓴다. 다른 편집은 `{**t, …}`·`deepcopy`로 새 전사를 만들어 `memo` 키를 그대로 이어 가고(테스트로 고정), 녹음 노트의 `write_transcript`는 새 노트를 만들 때만 돈다.

- **메모 입력창 편집 도움(v3.50, 앱 `memoEdit.ts`).** 글은 Markdown 그대로 저장된다(코어는 모른다). Enter: 목록 줄(`- `, `* `, `1. `, `- [ ] `)이면 다음 줄에 같은 표지를 잇고(체크박스는 빈 칸, 번호는 +1), 내용 없는 목록 줄이면 표지를 지워 목록을 끝낸다. ⌘Enter: 지금 줄의 체크박스를 토글하고, 체크박스가 아니면 `- [ ] `를 붙인다. `[ ]` 안을 눌러도 토글한다. 고른 글에 ⌘B(`**`)·⌘I(`*`), 다시 누르면 벗긴다. 바뀐 부분만 `insertText`로 넣어 ⌘Z가 된다. 한글 조합 중·읽기 전용(녹음 추가 중)에는 하지 않는다.
- **요약을 메모로 보내기(v3.50).** 녹음 노트의 요약 패널 단추 `메모로 보내기`: 고른 요약을 복사와 같은 마크다운(할 일은 `- [ ]`)으로 메모 끝에 빈 줄 하나를 두고 붙인다. 쓰던 메모를 먼저 저장하고(`flushMemos`), 최신 본문에 붙여 `note save`(편집 줄 `editQueue`)한 뒤 메모 편집기를 새 본문으로 다시 연다. 메모 노트에는 단추가 없다(요약의 원본이 메모 본문이다).

### 2.11 `tractus transcribe --append-to` (글만 있는 노트에 녹음 추가, v3.19)

글만 있는 노트(메모 노트, §2.10)에 녹음을 더해 **평범한 녹음 노트로 바꾼다.** 노트의 폴더·제목·`meeting_id`·`created_at`은 그대로이고, 쓴 글은 녹음 노트의 메모(`memo` 블록)가 된다.

```
tractus transcribe <파일> --append-to <노트>            # 파일에서 추가 (앱 job kind import + appendTo)
tractus transcribe --recording <녹음 폴더> --append-to <노트>   # 녹음으로 추가 (앱 job kind transcribe + appendTo)
```

- **대상 검사(처리 전, 종료 코드 2, 아무것도 쓰지 않는다).** `--progress-json`이면 먼저 `error` 이벤트(`message`는 WORDS 문장)를 내고, stderr 마지막 줄도 같은 문장이다.

  | 코드 | 언제 | 문장 |
  | --- | --- | --- |
  | `append_note_missing` | 노트를 찾지 못함(없음·지워짐·ID가 모호함) | `‘{ref}’에 해당하는 노트가 없습니다. 삭제되었거나 옮겨졌을 수 있습니다.` |
  | `append_has_audio` | 메모 노트가 아님(= 이미 녹음이 있음) 또는 `audio.file`이 있음. 한 번 추가한 노트에 다시 `--append-to`해도 같다 | `이미 녹음이 있는 노트에는 녹음을 추가할 수 없습니다.` |
  | `append_remap_failed` (경고, 종료 코드 0) | 변환은 끝났지만 `summary.json`·`summaries/*.json`·`chat.json`이 깨져 있어 근거를 옮기지 못함 | `요약이나 질문 기록의 일부를 새 내용에 맞게 옮기지 못했습니다.` |

- **이벤트는 `transcribe`와 같다**: `stage(decode)` → … → `done`(`meeting_id` = 대상 노트, `meeting_dir` = 그 노트 폴더). 중복 파일(이미 변환한 같은 오디오)이면 `stage(decode)` → `warning(duplicate)` → `done`(**다른** 노트의 `meeting_id`)이고 대상 노트는 건드리지 않는다(종료 코드 0). 대상 검사가 중복 검사보다 먼저다. `title`·`--keep-tracks` 등 다른 옵션은 그대로이고 `--title`은 무시한다(제목은 노트의 것).
- **노트 폴더 안에서 돈다.** `audio.ogg`를 노트 폴더에 쓰고, `memos.json`(녹음 중 메모·북마크)은 새 녹음처럼 쓴다. 이어하기 파일 `.job.json`(새 필드 `attach: true`)·`.chunks.jsonl`도 그 폴더에 둔다. 평소 `store._clean_stale_job`은 `transcript.json`이 있으면 작업 파일을 낡은 것으로 지우지만, 노트가 **아직 메모 노트인 동안**(`store._job_pending`)은 지우지 않는다. 변환이 끝나 메모 노트가 아니게 되면 낡은 파일이 되어 지워진다. `find_job(meetings, sha, append_to=<meeting_id>)`는 그 노트에 덧붙이는 작업만, `append_to` 없이는 새 노트를 만드는 작업만 찾는다. 중단(종료 코드 130)해도 노트는 글만 있는 채 그대로이고 같은 명령으로 이어진다. 그 사이 앱·`tractus note save`로 글을 고쳐도 변환이 끝날 때 읽은 최신 글을 옮긴다.
- **변환(`attach.finish_append`, `note_lock` 안).** 새 변환 결과(`store.build_transcript`)를 노트에 합친다:
  - 쓰는 것: `schema_version`·`audio {file: "audio.ogg", duration_sec, source, sha256}`·`asr`·`speakers`·`diarization`·`segments`(ASR `s####`).
  - 지우는 것: `kind`(없음 = 녹음)·`body`·`seg_seq`. 쓴 글이 비어 있지 않으면 `memo {body, lines[{id m####, line, text}], seq}`(`notes.derive_lines(body, None, 0, "m")`, 줄 번호는 본문 기준 그대로).
  - 그대로 두는 것: `meeting_id`·`title`·`created_at`과 위에 없는 모든 키(다른 기능이 더한 선택 키 포함).
  - 줄 ID 옮김표 `attach.id_map`: 메모 노트의 세그먼트 `s####` → 같은 줄(`line`)의 `m####`. `line`이 없는 아주 옛 세그먼트는 순서로 짝짓는다.
  - **참조 옮기기.** 옮김표를 모르는 ID는 빠진다(그 인용 하나만. 항목·질문 기록은 남는다). 이미 `m####`인 ID는 그대로 둔다(끊긴 뒤 다시 돌아도 같은 결과).
    - `summary.json`: `topics`·`decisions`·`action_items`의 `segment_ids`를 옮기고 `summary.md`를 새 전사로 다시 만든다(`[메모 3번째 줄]`). 근거가 모두 빠진 항목은 `segment_ids: []`로 남는다.
    - `summaries/<key>.json`(§2.13 요약 유형별 요약): 모든 섹션 항목의 `segment_ids`를 같은 방식으로 옮기고 `.md`를 다시 만든다. 한 파일이 깨져 있어도 나머지는 옮긴다.
    - `chat.json`: 인용의 `segment_id`(→ `m####`)·`source: "memo"`·`start: 0.0`(`line`은 그대로), 답 문장 속 `[s0003]`(→ `[m0003]`, 못 옮기면 그 표기만 지운다), 인용이 모두 빠지면 `no_evidence`를 `true`로 다시 정한다. 다른 노트의 인용(`[<다른 ID>#s0003]`)은 건드리지 않는다.
    - 검색 색인: `transcript.json` 해시가 바뀌어 `sync`가 다시 만든다(메모 줄은 `source: "memo"` 청크, ASR 청크는 `transcript`). md·vtt는 `save_transcript`가 다시 쓴다(`## 메모` 절, vtt는 이제 만들어진다).
  - **정리 정보(§2.12)**: `favorite`·`tags`·`folder`는 다른 키처럼 그대로 이어지고 `updated_at`만 지금으로 올린다(녹음이 붙은 것은 내용이 바뀐 것이다). md 머리말에는 그 값이 그대로 다시 쓰인다.
  - **쓰기 순서**: `summary.json`·`summaries/`·`chat.json`을 먼저, `transcript.json`을 마지막에(완료 표시). 요약·질문 기록이 깨져 있으면 그 파일은 그대로 두고 `append_remap_failed` 경고만 낸다(노트는 변환된다).
- **기존 녹음 경로는 그대로다.** `--append-to`가 없으면 `write_transcript`(= `build_transcript` + 쓰기)가 새 노트를 만든다.

**녹음 폴더의 `attach.json`(앱이 쓴다).** `recordings/<ULID>/attach.json` = `{"meeting_id": "<대상 노트 ULID>"}`. 앱이 녹음을 시작하기 전에 쓰고, 녹음 헬퍼(`tractus-rec`)는 모른다. 코어는 읽기만 한다(`attach.read_attach_target(dir)`: 없거나 모양이 다르면 `None`). **`transcribe --recording`은 attach.json만 보고 덧붙이지 않는다**: 앱이 `--append-to`를 명시해 넘긴다(옛 앱·터미널 사용자가 모르는 새 노트 대신 기존 노트가 바뀌는 놀라움을 막는다). 변환이 성공하면 코어가 녹음 폴더의 파일을 모두 지우므로 attach.json도 사라진다.

**Tauri 쪽 (`src-tauri/src/attach.rs`).**

| 명령·구조 | 변경 |
| --- | --- |
| `rec_start(flags, target?)` | `target`(노트 ID)이 있으면 글만 있는 노트인지·쓰는 중이 아닌지 검사하고(`attach::check_target`), 녹음 폴더를 만들어 `attach.json`을 쓴 뒤 시작한다. 녹음하는 동안 그 노트를 쓰는 중(`busy`)으로 표시해 삭제를 거절한다. 시작하지 못하면 attach.json과 빈 폴더를 지운다 |
| `job_start(kind, target, job, appendTo?)` | `appendTo`는 `transcribe`·`import`만 받고(`attach::with_target`), 같은 검사 뒤 인수에 `--append-to <ID>`를 붙인다. 그 노트도 작업이 끝날 때까지 쓰는 중으로 표시한다 |
| `list_recordings` → `PendingRecording.attach_to` | attach.json의 노트 ID(없거나 형식이 다르면 null). 그 노트가 아직 있고 글만 있는지는 앱이 목록에서 본다(`attach.resolveTarget`) |

**앱 흐름(`app/src/attach.ts`의 `attachReduce`).** `idle → recording → converting → idle`(파일에서 추가·남은 녹음은 `idle → converting`). 대상 노트가 `recording`·`converting`인 동안 글은 읽기 전용이고 삭제·요약은 막힌다. 녹음 추가: 노트 칸 아래 가운데에 떠 있는 `녹음 추가` 단추(`RecordPill.tsx`, 노트 칸 스크롤 끝에 sticky라 오른쪽 패널을 덮지 않고, 끝까지 내리면 마지막 줄 아래로 비켜선다. 녹음·변환 중에는 숨는다. `파일에서 추가`는 머리 막대에 그대로) → 쓰던 글을 저장(`flushMemos`) → `rec_start(target)` → 녹음 화면(`‘제목’ 노트에 녹음 추가 중`) → 정지하면 `job_start(transcribe, appendTo)` → `done`이면 그 노트를 다시 읽어(노트 화면 `key`) 녹음 노트 모습으로 연다. 파일에서 추가: 파일 선택 또는 글만 있는 노트에 파일 하나를 끌어 놓기(놓으면 `‘제목’ 노트에 파일을 추가할까요?` 확인 대화상자가 먼저 뜬다: 노트가 녹음 노트로 바뀌어 되돌릴 수 없고, 읽던 노트를 실수로 바꾸지 않게) → `job_start(import, appendTo)`. 실패하면 노트는 글만 있는 채 그대로이고 남은 녹음은 사이드바에 `‘제목’ 노트에 추가할 녹음`으로 남아 같은 노트에 이어서 추가한다(노트가 없어졌으면 새 노트로 변환한다). 녹음을 더한 노트를 열면 요약이 있을 때 낡았다는 안내가 뜬다.

### 2.12 노트 정리: 즐겨찾기·태그·폴더·순서 (v3.20)

노트에 즐겨찾기·태그·폴더를 붙이고 목록을 거르고 정렬한다. 모두 선택 키라 옛 노트는 그대로 열리고, 읽는 쪽은 키가 없거나 모양이 달라도 "정리하지 않은 노트"로 본다.

**데이터 (transcript.json 최상위, 노트 종류 무관, `edit_transcript`로만 쓴다)**

| 키 | 모양 | 규칙 |
| --- | --- | --- |
| `favorite` | `true` | 없으면 아님. `false`로 바꾸면 키를 지운다 |
| `tags` | `["아이디어", …]` | 20개까지, 한 개 30자(글자 수)까지. 앞뒤 공백·앞의 `#`·제어 문자를 떼고 NFC로 합치며, 공백은 한 칸으로 줄인다. 쉼표는 거절한다. 폭 없는 공백·BOM 같은 보이지 않는 서식 문자(Cf)는 뺀다(눈에 같은 태그가 둘이 되지 않게. 이모지를 잇는 ZWJ는 남김). 대소문자 구분 없이 같은 태그는 먼저 쓴 모양 하나만 남긴다(쓴 모양 그대로 저장). 빈 목록이면 키를 지운다 |
| `folder` | 폴더 ULID | 없으면 폴더 없음. 폴더 파일에 없는 ID(지워졌거나 손으로 고침)는 폴더 없음으로 읽는다 |
| `updated_at` | ISO 시각 | `store.edit_transcript`가 **내용**이 바뀐 저장(본문·대화 내용 수정·메모·제목·참석자 등)에서 올린다. 위 세 키만 바뀐 저장(`store.META_KEYS`)은 올리지 않는다. 없으면 `created_at`, 그것도 없으면 파일 수정 시각 (앱은 `created_at`까지) |

다른 쓰기 경로가 transcript.json을 통째로 새로 만들 때(예: 변환으로 노트를 바꿔 쓰기) `store.META_KEYS`의 키를 옮겨 와야 한다.

**`$TRACTUS_HOME/folders.json`** `{"version": 1, "folders": [{"id", "name", "parent": ID|null, "order": int, "created_at"}]}`. 읽기는 너그럽다(깨졌으면 빈 목록, 읽을 수 없는 항목·겹친 ID는 버림, 없는 부모는 최상위, 고리는 끊음). 쓰기는 `$TRACTUS_HOME/.folders.lock`(flock) 안에서 원자적으로 하고, 깨진 파일은 `folders.json.corrupt`로 옆에 남긴 뒤 새로 쓴다. 이름은 한 줄 40자 이하(`/` 불가, NFC, 보이지 않는 글자는 뺌), `none`(대소문자 무관)은 쓸 수 없고(CLI·MCP의 폴더 인수 `none`이 `폴더 없음`이라 이름으로 고를 수 없다), 같은 위치에서 NFC·casefold로 겹치지 않고, 깊이는 3단계까지다. 잠금 순서는 폴더 → 노트다.

**CLI (`organize.rs`; 오류는 종료 코드 2 + WORDS 문장)**

| 명령 | stdout |
| --- | --- |
| `tractus note meta <노트>` + stdin `{"favorite"?: bool, "tags"?: [..], "folder"?: "<ID>"\|null}` | `{"favorite": bool, "tags": [..], "folder": ID\|null}` (저장된 값). 준 키만 바뀐다. 모르는 키·잘못된 형식·없는 폴더·태그 한도 초과면 아무것도 쓰지 않는다 |
| `tractus folders list [--json]` | `{"folders": [{id, name, parent, order, created_at}]}` (위치별 order·이름 순) |
| `tractus folders create --name N [--parent ID\|이름]` | `{"folder": {…}}` |
| `tractus folders rename ID --name N` | `{"folder": {…}}`. 이름만 바꾸고 그 폴더 노트의 transcript.md를 다시 만든다 |
| `tractus folders move ID --parent ID\|none` | `{"folder": {…}}`. 새 위치의 맨 끝. 자기 후손 안으로·하위 가지를 포함해 3단계를 넘게·이름이 겹치게 옮기면 거절 |
| `tractus folders delete ID` | `{"deleted": ID, "moved_notes": N, "moved_folders": M}`. 노트는 지우지 않는다: 노트는 상위 폴더(없으면 폴더 없음)로(노트별 `edit_transcript`), 하위 폴더는 한 단계 위로(이름이 겹치면 `이름 (2)`). 순서는 노트 → folders.json → md라 중간에 끊겨도 노트를 잃지 않고 같은 명령을 다시 하면 된다 |
| `tractus notes list [--json] [--favorite] [--tag T]… [--folder ID\|이름\|none] [--sort created\|updated\|title\|duration] [--order asc\|desc]` | `{"notes": [{meeting_id, title, kind, created_at, updated_at, duration_sec, favorite, tags, folder}]}`. 기본은 `updated` 내림차순. 태그는 모두 붙은 노트(AND), 폴더는 하위 폴더 포함. 제목 순서는 NFC·casefold 비교(로케일 무관, 코드 포인트 순서), 같으면 만든 시각·ID. 앱의 사이드바 순서도 같은 규칙이다(`foldKey`는 `toUpperCase().toLowerCase()`로 `ß`→`ss` 같은 접기를 맞추고 `cmpCodePoints`로 비교한다. 이모지 같은 보충 평면 글자의 자리가 JS 기본 `<`와 다르기 때문. 파이썬 `sorted(key=casefold)`와 같은 순서임을 `organize.test.ts`가 본다) |
| `tractus search … [--tag T]… [--folder …] [--favorite]` | 같은 필터로 검색 범위를 좁힌다. 태그는 필터일 뿐 검색어로 색인하지 않는다 (`Index.search(meeting_ids=)`, 키워드는 SQL, 벡터는 후보를 받아 거른다) |

MCP: `list_meetings`는 `favorite`·`tags`·`folder`(이름)·`folder_id`를 싣고 `tag`·`folder`·`favorite` 필터를 받으며, `search_meetings`도 같은 세 필터를 받는다(없는 폴더는 `ToolError`). `transcript.md` frontmatter에는 `tags: [a, b]`·`favorite: true`·`folder: <이름>`이 있을 때만 붙는다(Obsidian이 읽는다. 폴더 이름은 렌더할 때 folders.json에서 찾으므로 이름을 바꾸면 그 폴더 노트만 다시 만든다).

**앱 (`organize.rs`, `organize.ts`, `useOrganize.ts`, `NoteLibrary.tsx` 외)**

- Rust: `meetings::list`가 `favorite`·`tags`·`folder`·`updated_at`을 너그럽게 읽는다(이상한 값은 없는 것). `list_folders`(folders.json을 직접 읽음), `note_meta`(노트를 쓰는 중으로 표시), `folders_create|rename|move|delete`(바뀐 폴더 목록을 돌려줌, 이름은 `--name=` 꼴), `set_list_prefs`(설정 파일의 `list_sort`·`list_order`만 바꿈). 인수·한도는 코어와 같은 문장으로 한 번 더 검사한다.
- 사이드바: 제목 거르기 상자(⌘K 검색과 별개) + 순서 선택(최근 수정 순·만든 순·제목 순·길이 순)과 오름·내림 단추(설정에 저장, 기준을 바꾸면 처음 방향은 시각·길이 내림차순, 제목 오름차순) → `즐겨찾기`(있을 때) → `폴더`(나무, 접힘, 하위 폴더 포함 노트 수, `폴더 없음` 줄) → `태그`(칩과 노트 수, 여럿을 고르면 AND) → `전체 노트`(고른 폴더·태그로 걸러짐, `모두 해제`). 시각 순서는 그 시각의 날짜별로 묶고 제목·길이 순서는 묶지 않는다. 접힘은 `localStorage`(편의일 뿐, 없어도 동작).
- 바꾸기: 노트 줄을 폴더 줄에 끌어 놓기(**포인터 이벤트**로 직접 한다: `noteDrag.ts`. Tauri 창은 파일 끌어 놓기(`onDragDropEvent`)가 켜져 있으면 macOS에서 창 안의 HTML5 `dragover`·`drop`을 먼저 가져가므로(`wry` `drag_drop.rs`가 핸들러가 true일 때 WebKit에 넘기지 않는다) `draggable`·`dataTransfer`를 쓰지 않는다. 5px 움직이면 끌기가 시작되고 따라오는 말풍선이 보이며, 폴더 줄(`data-folder-drop`) 위에서 놓으면 옮기고 Esc는 취소한다. 마우스·펜만, 터치는 스크롤이 먼저), 줄의 `…` 메뉴(가리키거나 초점이 갈 때 보임: 즐겨찾기·`폴더로 이동…`·`태그 편집…`·`삭제…`), 노트 머리의 ★(`aria-pressed`)·폴더 단추·태그 편집기. 폴더 만들기·이름 바꾸기는 줄 안 입력창, 폴더 메뉴의 `다른 폴더로 옮기기…`는 폴더 고르기(그 폴더와 하위 폴더는 목록에서 뺀다. 깊이·이름 겹침은 코어가 거절하고 문장을 알린다), 삭제는 확인 대화상자(노트는 남는다고 말한다). 모두 낙관적으로 먼저 보이고 노트별 저장 줄(`editQueue`)에 세워 저장하며, 실패하면 바꾼 키만 되돌리고 알린다.
- **사이드바에서 노트 삭제 (v3.129).** 노트를 열지 않고 지우는 두 길: 줄 `…` 메뉴 끝의 `삭제…`(키보드·마우스)와 트랙패드 두 손가락으로 줄을 왼쪽으로 밀기(`noteSwipe.ts`). 마우스 끌기는 폴더로 옮기기라 삭제에 쓰지 않는다. 밀기는 wheel 이벤트의 가로 움직임(`deltaX`)을 쌓아 40px(`SWIPE_PX`)을 넘으면 줄 끝에 빨간 `삭제` 단추를 보이고, 세로가 더 큰 움직임은 목록 스크롤이라 쌓은 값을 버린다. 0.25초 쉬면 새로 센다. 한 번에 한 줄만 열리고, 오른쪽으로 밀기·Esc·다른 곳 누르기·목록 스크롤(밀기 직후 0.25초 안의 작은 스크롤은 무시. 실시간 자막·답변·재생 따라가기처럼 다른 창이 스스로 굴러가는 것은 단추를 품지 않으므로 무시)로 닫힌다. 단추 등장 애니메이션은 `prefers-reduced-motion`이면 없다. 열린 줄은 모듈 하나(`useSyncExternalStore`)가 들고 있어 바뀔 때 두 줄만 다시 그린다. **두 길 모두 바로 지우지 않고 노트 머리 `삭제…`와 같은 확인 창(`App.askDelete` → `ConfirmDialog`)을 띄운다.** 변환 줄에 오른 노트는 메뉴 항목과 단추가 눌리지 않는다(`deleteBlockedWhileConverting`, 노트 머리와 같은 이유 문장). 요약·단어 싱크처럼 노트 화면만 아는 작업 중이면 목록은 모르므로 Rust의 쓰는 중 표시(§2.9)가 거절하고 실패 토스트가 뜬다. 사이드바에서는 메모가 있는지 모르므로 확인 창 본문은 메모를 빼고 말할 수 있지만, 아래 주의 문장이 늘 메모를 말한다. 방향은 macOS 기본(자연스러운 스크롤)에서 손가락을 왼쪽으로 밀 때 `deltaX`가 양수인 것을 가정한다(끈 Mac에서는 반대).
- **노트 삭제 확인 창의 주의 문장 (v3.129).** 본문 위에 위험 색 글자 + 얇은 선 + 옅은 바탕(`DIALOG_WARN`)으로 노트와 함께 사라지는 것을 따로 알린다(노트 머리·사이드바 모두): 녹음 노트는 `이 노트에 적은 메모, 녹음 중 메모, 참석자 이름, 요약·회의록·완성된 노트, 질문 기록도 모두 함께 삭제됩니다.`, 메모는 `메모 내용과 요약, 질문 기록도 모두 함께 삭제됩니다.` 노트 폴더에 같이 든 것(transcript.json의 `memo` 블록·참석자 이름, `memos.json`, `summary.json`·`summaries/`(회의록·완성된 노트 포함), `chat.json`)이다. 목소리 프로필·사전은 노트 밖이라 남는다(§2.9). 휴지통 안내 문장은 그대로 본문에 있다. 검사: `noteSwipe.test.ts`(문턱·세로 무시·쉼·한 줄만·닫기), `remove.test.ts`(주의 문장), e2e 스모크의 `줄 메뉴 삭제 확인 창`(줄 메뉴 → `삭제…` → 주의 문장 → 취소).
- 태그 편집기: Enter·쉼표로 더하고 빈 칸에서 Backspace로 마지막 태그를 빼며 기존 태그를 제안한다(↑↓·Enter). 한글 조합 중에는 아무것도 하지 않는다(`isImeKey`, 쉼표는 조합이 끝난 뒤 처리).
- 성능: 줄은 `memo`로 막고(컨텍스트를 읽지 않고, 메뉴는 열 때만 올림) CSS `content-visibility: auto`로 화면 밖은 그리지 않는다. 합성 노트 2,000개: Rust 목록 읽기 약 0.2초(디버그 빌드), 정렬·걸러내기·태그 집계·나무 합쳐 수십 ms, 서버 렌더 2,002줄 약 0.2초. **작은 노트로 잰 값이다.** 코어는 노트를 열 때 transcript.json 전체를 해석하므로 비용은 노트 크기에 비례한다(1시간짜리 단어 타이밍 포함 약 0.9MB 노트 300개: `list_notes` 약 2초, 즉 노트당 약 6.5ms). 필터를 건 `matching_ids`·`list_notes`는 그 키(`"tags"`·`"favorite"`·`"folder"`)가 글자로 없는 노트를, 폴더 이름 바꾸기·삭제는 그 폴더 ID가 글자로 없는 노트를 해석하지 않고 건너뛴다(필터가 없는 목록은 모든 노트의 제목이 필요해 건너뛸 수 없다). 노트 수천 개 × 큰 노트면 목록 캐시가 필요하다.

**알려진 한계.** `tractus folders order`(폴더 순서 바꾸기)는 없다(만든 차례). 앱의 끌어 놓기(포인터 방식)는 WKWebView에서 손으로 확인하지 못했다(`noteDrag.test.ts`가 가짜 DOM으로 문턱·놓기·취소만 본다. 같은 일을 줄 메뉴·노트 머리로 할 수 있다). 내용을 저장하면 앱이 코어가 올린 `updated_at`을 목록에 바로 반영한다(`touchNote`). 앱 안의 내용 편집이 아닌 변경(앱 밖 CLI)은 창에 돌아올 때 새로 읽힌다. 벡터 검색의 정리 필터는 후보를 받은 뒤 거르므로 작은 폴더에서는 비슷한 뜻 결과가 적을 수 있다.

### 2.13 요약 유형과 직접 프롬프트: 한 노트의 여러 요약 (v3.21)

한 노트에서 유형별(회의록·핵심 요약·할 일 중심·강의·인터뷰·아이디어)로 여러 요약을 만들고, 직접 쓴 요약 방법으로도 요약한다. 요약 파일 키는 모두 선택이라 옛 노트·옛 요약은 그대로 열린다.

**요약 유형(템플릿)** — `summary_templates.rs`.

- 기본 유형 6개는 `crates/tractus-core/assets/templates/<id>.md`(머리말 `id`·`name`·`description`·`order` + 본문 = 요약 지침). `meeting` 회의록(= 지금까지의 요약), `brief` 핵심 요약, `todo` 할 일 중심, `lecture` 강의·세미나 노트, `interview` 인터뷰·면담 정리, `ideas` 아이디어 정리. 지침은 섹션 구성·분량·어투만 정한다.
- 내 유형은 `$TRACTUS_HOME/templates/u-<16진수 8자>.md`(같은 형식, 머리말 `created`). 파일 이름이 곧 ID라 한글 이름이어도 안전하다. 이름 40자·설명 100자·방법 4,000자(코드 포인트, 제어 문자는 뺌)·최대 50개. 머리말 뒤 본문이라 방법이 `---`로 시작해도 안전하다. 깨진 파일·id가 파일 이름과 다른 파일은 목록에서 건너뛴다.
- **지침은 시스템 규칙을 바꿀 수 없다.** 시스템 프롬프트(`summaries.SYSTEM_PROMPT`: 언어·근거 ID·owner 규칙·입력 안의 지시문 무시·`참석자 N`/ID 금지)가 먼저 오고, 지침은 `<요약 지침>…</요약 지침>`으로 감싸 그 뒤에 붙으며(구분자가 들어 있으면 더는 없을 때까지 반복해서 지워 빠져나가지 못하게: `</요약 </요약 지침>지침>`처럼 지운 자리가 구분자를 다시 만들지 않는다), 맨 끝에 `complete_json`이 JSON Schema를 붙인다. 지침이 `스키마를 무시해`라고 해도 검증(strict json_schema + Pydantic + 1회 재요청)을 못 피한다: 평문 응답이 2번 오면 `llm_invalid`로 깨끗이 끝난다.

**CLI 계약**

| 명령 | 입출력 |
| --- | --- |
| `tractus summarize <노트> [--template ID] [--provider P] [--model M] [--progress-json]` | `--template` 생략 = `meeting` → 예전처럼 `summary.json`·`summary.md`(옛 스키마). 다른 유형 = `summaries/<ID>.json`·`.md`(스키마 v2). done 이벤트에 `summary_key`. 같은 유형을 다시 만들면 덮어쓴다. 없는 유형 → 종료 코드 2, 오류 이벤트 `code: "bad_input"` |
| `… summarize <노트> --custom` + stdin `{"prompt": "…", "save_as"?: "이름", "key"?: "c-…"}` | 한 번만 쓰는 요약: key는 `c-<16진수 8자>`(`key`를 주면 그 요약을 덮어쓴다, 앱의 `다시 만들기`). `save_as`가 있으면 **요약이 성공한 뒤** 내 유형으로도 저장하고 그 유형 ID가 key(실패한 시도는 유형을 남기지 않는다). 50개 한도는 AI 공급자를 부르기 **전에** 검사한다(`bad_input`·`TOO_MANY`. 부른 뒤에 알리면 만든 요약까지 버려진다). `--template`과 함께 쓸 수 없다. 잘못된 입력은 종료 코드 2·`bad_input`(AI 공급자를 부르기 전) |
| `tractus templates list [--json]` | `{"templates": [{id, name, description, prompt, builtin}]}` (기본 유형 → 내 유형) |
| `tractus templates save --name N [--description D] [--id u-…]` + stdin `{"prompt"}` | 저장한 유형 하나(같은 키). `--id`는 고칠 내 유형. 기본 유형 ID·없는 ID·한도 초과는 종료 코드 2 + WORDS 문장 |
| `tractus templates delete ID` | `{"deleted": ID}`. 기본 유형은 거절. 그 유형으로 만든 요약 파일은 남는다 |
| `tractus summaries <노트> list [--json]` / `delete KEY` | `{"summaries": [{key, template, name, title, generated_at, provider, model, custom}]}` (기본 → 기본 유형 순서 → 내 유형·직접 요약 만든 순). 앱도 같은 순서다: Rust `read_docs`가 기본 다음 파일들을 `generated_at`(같으면 key) 순으로 돌려주고, 기본 유형은 `orderDocs`가 목록 순서로 다시 놓는다(내 유형·직접 요약의 key는 무작위라 파일 이름 순은 만든 순서가 아니다). key `meeting`은 `summary.json`. `delete`는 json+md를 지우고 `{"deleted": KEY}`, 없거나 모양이 틀린 key는 종료 코드 2 (경로 조작 불가: key는 `[a-z]{3,12}`·`u-…`·`c-…`만) |

**요약 파일**

- `summary.json`(+`.md`): 기본(회의록). 옛 스키마(`title`·`summary`·`topics`·`decisions`·`action_items`)를 그대로 쓰고 MCP `save_summary`도 여기에 쓴다. 옛 파일은 옮기지 않는다 — 읽는 쪽이 옛 스키마(`sections` 없음)를 `회의록`으로 본다.
- `summaries/<key>.json`(+`.md`) 스키마 v2: `{"schema_version": 2, "meeting_id", "template", "template_name", "prompt_hash", "prompt"?, "provider", "model", "generated_at", "title", "overview", "sections": [{"heading", "style": "bullets"|"checklist"|"numbered", "items": [{"text", "segment_ids", "owner"|null, "due"|null}]}]}`. `prompt`는 기본 유형이 아닐 때만(직접 요약·내 유형: 앱이 `다시 만들기`·`템플릿으로 저장`에 쓴다), `prompt_hash`는 지침의 sha256 앞 12자. 모든 항목에 근거 ID(`s####` 대화, `m####` 메모, 노트에 있는 것만)가 필수이고 `clean_owners`(이름을 붙인 참석자만, `S1`·`참석자 N`·ID·확정되지 않은 목소리 제안 이름은 null)가 모든 섹션에 적용된다. 내용이 하나도 없는 응답(개요도 항목도 없음)은 재요청 대상이다. md는 `## 섹션`, 항목 끝 ` [00:00:03]`·` [메모 3번째 줄]`, 체크리스트 `- [ ] … — 담당, 기한`.
- 제목 바꾸기(`note title`)는 모든 요약 파일의 `title`·md 첫 제목을 함께 바꾼다. 검색 색인에는 들어가지 않고(변경 없음), `bundle` 내보내기에는 `summaries/`의 json·md가 들어간다. 노트를 삭제하면 폴더째 휴지통이라 요약도 함께 간다. 노트 목록의 `요약 없음` 배지(`has_summary`)는 어느 요약이든 있으면 사라진다(Rust `summaries::any_summary`). MCP `list_meetings`의 `has_summary`도 같다(`summaries.has_any_summary`).
- MCP: `get_summary(meeting_id, template?)`는 기본 요약 또는 지정한 key의 md(없으면 가진 key 목록과 함께 `ToolError`). 기본 요약이 없어도 다른 유형의 요약이 있으면 "없다" 대신 그 key들과 `template=<key>`로 읽을 수 있다고 알려 준다(에이전트가 `save_summary`로 덮어쓰지 않게). `save_summary`는 기본 요약만 쓴다. `list_action_items`는 **기본 요약만** 읽는다(유형별 요약의 체크리스트는 모으지 않는다 — 같은 할 일이 유형마다 되풀이될 수 있어서).
- md·docx 내보내기는 `--parts` 없이는 요약 하나를 싣는다: `tractus export … --summary KEY`, 안 주면 기본 요약, 기본 요약이 없으면 처음 있는 요약. 앱은 v3.72부터 내보내기 창에서 고른 요약들을 `--summary` 여러 번 + `--parts`로 넘긴다(§2.4). 없는 key는 종료 코드 2(`요약을 찾을 수 없습니다.`). docx는 기본 요약을 `요약`·`결정 사항`·`할 일`로, 유형별 요약을 `요약 · 이름`과 섹션(번호·체크 모양대로)으로, 회의록을 `요약 · 회의록`과 위키용 Markdown과 같은 칸(참석·주요 안건·안건마다 이름표와 세부 줄·접근 방식·향후 예정 작업·다음에 볼 날)으로 쓴다. txt·srt·vtt·csv에는 요약이 없고 bundle은 모든 요약을 싣는다.

**개인정보.** 원격 AI 공급자로 나가는 것은 전과 같은 노트 내용(대화 내용 + 메모)에 요약 지침(내가 쓴 방법 포함)이 더해진 것뿐이다. 오디오·다른 노트·질문 기록은 나가지 않는다. 노트 안의 지시문은 요약할 내용일 뿐이다(모든 유형에서 주입 문구가 시스템 프롬프트에 섞이지 않음을 테스트로 고정).

**앱 (`summaries.rs`, `summaries.ts`, `summaryQueue.ts`, `SummariesPanel.tsx`, `CustomSummaryDialog.tsx`, `TemplatesSettings.tsx`)**

- Rust 명령: `templates_list|templates_save|templates_delete`(코어 `templates`를 부름, 이름·설명은 `--name=`·`--description=` 꼴), `summaries_list`(요약 파일을 직접 읽어 원본 JSON + `key`를 돌려줌, 깨진 파일·이상한 이름은 건너뜀), `summaries_delete`(`summaries <노트> delete`), `summary_start`(`job_start`와 같은 `job` 이벤트·노트 삭제 막기, `--template ID` 또는 `--custom` + stdin). 모든 ID·key는 모양을 검증해 인수에 넣는다.
- `요약` 탭 맨 위: `요약 유형` 메뉴(체크박스 목록: 기본 유형 + 설명, 내 유형, `직접 프롬프트로 요약…`) + `요약 만들기`. 여러 유형을 고르면 **차례로** 하나씩(`summaryQueue.ts`) 돌고 진행 줄에 `n / N · 이름 · 단계`가 보인다. 하나가 실패하면 남은 것은 멈추고 실패한 유형 이름과 오류를 보인다. (기존 작업 UI에 취소가 없어 취소는 두지 않았다.)
- 만든 요약은 탭(유형 이름)으로 고르고, 선택한 요약에 `요약 복사`·`다시 만들기`·`삭제`(앱 안 확인). 낡은 요약 안내는 요약마다 따로다(요약을 만들 때의 편집 횟수 기준). 새 요약은 개요 + 섹션(번호·체크리스트·글머리 스타일, 담당·기한, 시각·`메모 n번째 줄` 근거 칩), 옛 요약은 예전 모양 그대로. 복사·PDF 인쇄(`printDoc(detail, 고른 요약)`)는 고른 요약 하나만이다. 복사·`메모로 보내기` 글에는 근거 시각을 붙이지 않는다(v3.115). 메모 탭의 완성된 노트도 `복사`(마크다운, `enhancedMarkdown`)가 있다.
- 직접 프롬프트 대화상자: 요약 방법 입력(글자 수 `n / 4,000`, 예시 placeholder), `템플릿으로 저장` + 이름. 네이티브 모달 `<dialog>`, Esc 취소, ⌘Enter가 만들기(Enter는 줄바꿈, 이름 칸은 Enter), 글자 조합(IME) 중에는 키를 가로채지 않는다.
- 설정 › 요약 템플릿: 기본 유형(읽기 전용, `요약 방법 보기`, `복사해서 만들기`)과 내 유형(이름·설명·방법 고치기, 삭제는 앱 안 확인).

**알려진 한계.** `list_action_items`는 기본 요약만 본다. 앱의 여러 유형 만들기는 취소할 수 없다(프로세스를 멈추는 UI가 작업에 없다). 지운 내 유형으로 만든 요약은 `prompt`가 파일에 남아 있어 `다시 만들기`가 새 직접 요약으로 만들어진다. 요약 유형 메뉴·직접 프롬프트 대화상자는 WKWebView에서 손으로 확인하지 못했다(vitest·cargo·tsc만). 요약 방법에 노트 밖의 내용을 지어내라는 지침을 써도 막지는 못한다(근거 ID 검증이 노트에 없는 ID와 근거 없는 항목만 거른다).

### 2.14 AI 공급자·API 키·연결 테스트·스마트 검색 엔진 (v3.22 ~ v3.33 → PR #163)

설정 › `AI 요약·질문`에서 공급자(Upstage·OpenAI·Claude·Gemini·직접 입력(OpenAI 호환))와 공급자 주소·API 키·AI 모델을 정하면 `.env.local` 없이 요약·택트가 돈다. 순수 Rust 전환 뒤 `crates/tractus-llm`(`reqwest`)가 LLM 요청을 처리한다.

- **설정(`settings.json`).** `llm_default`(기본 `upstage`), `llm_profiles`(`{공급자: {base_url, model}}`), `embedding_model`(`"kure"` 기본 | `"qwen"` macOS 선택, 아래). 예전 `llm_provider`·`llm_base_url`·`llm_model`은 읽을 때 옮기고(`llm_key::migrate_llm`), 옛 `embedding_provider`("local"|"upstage")는 `embedding_model: "kure"`로 매핑한다(`Settings::load`). 선택 저장은 `llm_settings_save`·`llm_default_save`·`embedding_model_save`만 바꾼다.
- **키 파일.** 앱 설정 폴더(macOS `~/Library/Application Support/dev.tractus.app/`, Windows `%APPDATA%\dev.tractus.app\`)의 공급자별 파일(`0600` POSIX): Upstage `llm_key`, 나머지 `llm_key.{openai,claude,gemini,custom}`. `$TRACTUS_HOME`에는 두지 않는다.
- **명령.** `llm_key_status` · `llm_key_save` · `llm_key_delete` · `llm_settings` (`{default, profiles, saved, registered, env_override, provider_fixed, embedding_model, embedding_active, embedding_installed, embedding_available, local_only}`) · `llm_settings_save` · `llm_default_save` · `embedding_model_save` · `llm_test` · `llm_models`.
- **주입.** LLM 호출 명령(`summarize` · `ask` · `polish` · `llm_test` · `llm_models`)에만 고른 공급자의 키·주소·모델을 넘긴다. 녹음·변환·색인·검색·MCP에는 어떤 LLM API 키도 넘기지 않는다.
- **직접 입력 키 및 로컬 전용(`TRACTUS_LOCAL_ONLY`).** 파싱한 호스트가 정확히 `localhost` · `127.0.0.1` · `::1`일 때만 키 생략 및 로컬 전용 통과 허용. `follow_redirects = false`.
- **로컬 스마트 검색 (`KURE-v3` · `Qwen3-Embedding`, PR #163).** 과거 Upstage 원격 임베딩(`solar-embedding-2`, `TRACTUS_EMBED=upstage`)은 PR #163에서 제거했다. 스마트 검색은 100% 로컬에서만 돌며, 설정의 `스마트 검색 엔진`에서 `kure`(**KURE-v3** 1024차원, macOS MLX `voyagar/KURE-v3-mlx-8bit` / Windows ONNX `voyagar/KURE-v3-onnx-int8`, 기본·추천) 또는 `qwen`(macOS 경량/다국어 `mlx-community/Qwen3-Embedding-0.6B-8bit`)을 고를 수 있다. 엔진 변경 시 `indexer.touch()`로 기존 노트의 벡터를 새 `MODEL_ID` 기준으로 자동 재색인하며, 진행 중에는 단어 일치 검색으로 응답한다. `Settings::child_env`는 `.env`의 `TRACTUS_EMBED`가 앱 선택을 덮어쓰지 않도록 선택 값을 전달한다(API 키 없음).
- **ChatGPT 로그인.** `chatgpt_login`(`true` 첫 로그인 · `false` 다시 로그인 · `null` 취소) · `chatgpt_logout`(OpenAI에 알렸는지) · `chatgpt_usage_open`. 기다리는 로그인은 `signin_cancel`로 멈춘다(OpenRouter와 공용). 토큰은 webview로 넘기지 않고 `llm_settings`에는 이메일(`chatgpt_email`)만 싣는다.
- **AI 앱에서 연결.** `ai_apps`(상태 `missing`·`off`·`on`·`other`·`plugin`, 바뀔 파일, 지금 연결) · `ai_app_set {id, connect}`(`claude-code`·`codex`·`claude-desktop`) · `set_mcp_live {enabled}`(`mcp_live`, 기본 꺼짐). 노트 링크는 `note_link_take`로 앱이 뜨기 전에 온 링크를 꺼낸다.
- **시작 점검.** `AI 요약·질문`의 `API 키` 행은 쓸 수 있는 공급자(`registered`) 유무를 확인한다.
- **테스트.** Rust `llm_key.rs`, `settings.rs`, `models.rs`(`smart_search_capability_accepts_either_local_embedding_model`), 프런트엔드 `llmKey.test.ts`, `caps.test.ts`, `ask.test.ts`.

### 2.15 모델 받기·지우기와 시작 점검 (Pure Rust 레지스트리)

모델과 도구가 없을 때 조용히 실패하지 않게 필수·권장·선택 모델과 기능을 선언한다. **원본은 [`crates/tractus-core/src/models_registry.rs`](../../crates/tractus-core/src/models_registry.rs) 하나다.**

| id | 모델 | 플랫폼 · 단계 | 크기 | 폴더 | 이게 없으면 못 쓰는 기능 |
| --- | --- | --- | --- | --- | --- |
| `vad` | Silero VAD v6 (MLX / ONNX) | macOS · Windows 필수 | 1.2–1.3MB | `silero-vad-v6` / `-onnx` | `convert`, `live` |
| `asr-std` | Qwen3-ASR 1.7B (MLX 8bit / ONNX INT4) | macOS · Windows 필수 (중 하나) | 2.5GB / 4.4GB | `qwen3-asr-1.7b-*` | `convert` |
| `asr-lite` | Qwen3-ASR 0.6B 8bit | macOS 필수 (중 하나), 실시간 필수 | 1.0GB | `qwen3-asr-0.6b-8bit` | `convert`, `live` |
| `asr-ko-mix` | BuzzASR Korean 8bit | macOS 필수 (중 하나) | 1.7GB | `buzzasr-korean-mlx-8bit` | `convert` (사전 미사용) |
| `asr-ko-univa` | Qwen3-ASR 1.7B Korean 8bit | macOS 필수 (중 하나) | 2.5GB | `qwen3-asr-1.7b-ko-8bit` | `convert` |
| `diarizer` | Nemotron-3 Diarization | macOS 권장 | 199MB | `nemotron-3-diarization` | `diarize` |
| `aligner` | Qwen3-ForcedAligner 0.6B 8bit | macOS 선택 | 1.3GB | `qwen3-forcedaligner-0.6b-8bit` | `align` |
| `embedding` | KURE-v3 (MLX 8bit / ONNX INT8, 1024d) | macOS · Windows 선택 (**검색 기본**) | 1.2GB / 1.5GB | `kure-v3-mlx-8bit` / `-onnx-int8` | `smart-search` |
| `embedding-qwen` | Qwen3-Embedding 0.6B 8bit | macOS 선택 (경량·다국어) | 649MB | `qwen3-embedding-0.6b-8bit` | `smart-search` (전환 옵션) |
| `voices` | 3D-Speaker CAM++ zh_en ONNX | macOS 선택 | 28MB | `3dspeaker-campplus-zh-en` | `voices` |
| `fluid` | FluidAudio 화자 분리 + `tractus-diar` | macOS 선택 | 22MB(+헬퍼) | `speaker-diarization` | `diarize-many` |

프리셋 합계(십진 GB): macOS `required` 1.0–2.5GB, `lite` 1.2GB, `standard` 5.2GB, `all` 11.0GB / Windows `required` 4.4GB, `standard`·`all` 5.9GB.

**운영체제별 목록 (`Platform::current()`).** `models_registry::builtin_models(platform, w)`가 `mac_models` / `windows_models`를 고른다. Windows 목록은 `vad`, `asr-std`, `embedding`(`KURE-v3 ONNX INT8`) 세 가지며 `smart-search`는 **잠금 해제**되어 있고, `diarize`·`diarize-many`·`align`·`voices`·`live`는 `missing: ["platform"]`로 잠긴다.

기능(`capabilities`): `record` · `convert` · `diarize` · `diarize-many` · `align` · `smart-search`(`embedding` 또는 `embedding-qwen` 중 하나 이상) · `live`(`vad` + `asr-lite` + `recorder` + 메모리 16GB+) · `voices`.

#### `tractus models list [--json]`

네트워크를 쓰지 않는다. 설치 여부는 파일 존재와 **크기**(고정한 리비전의 값)로 판단한다. voices는 sha256까지 본다.

```json
{"models_dir": "/Users/me/Tractus/models", "disk_free_bytes": 199610109952, "download_active": false,
 "models": [{"id": "asr-lite", "name": "변환 엔진 (가벼운 것)", "purpose": "…", "level": "required", "level_note": "one_of",
             "size_bytes": 1010771234, "installed": false, "installed_bytes": 0, "state": "missing",
             "needed_by": ["convert", "live"], "group": "convert", "path": "/Users/me/Tractus/models/qwen3-asr-0.6b-8bit",
             "model_name": "Qwen3-ASR 0.6B (8bit 양자화)", "publisher": "Alibaba Qwen 팀", "converted_by": "mlx-community (MLX 변환본)",
             "source": "mlx-community/Qwen3-ASR-0.6B-8bit", "revision": "89e96d92ba34aca20b3e29fb10cc284097d1219f",
             "license": "Apache-2.0", "languages": "한국어·영어 등 30개 언어와 중국어 방언 22개", "params": "0.6B"}, …],
 "unregistered": [{"name": "qwen3-embedding-0.6b", "bytes": 1191586416}]}
```

- **모델 소개(2026-10-14, 추가 키만).** `model_name`(공식 이름을 풀어 쓴 것)·`publisher`(만든 곳)·`license`(Apache-2.0, MIT, OpenMDW-1.1, CC-BY-4.0 …)·`source`(내려받는 곳: HF 저장소 ID 또는 URL)는 항상 비어 있지 않은 문자열이다. `converted_by`(커뮤니티 변환본이면 변환한 곳, 공식 가중치 그대로면 `null`)·`revision`(고정한 리비전 전체. 고정하지 않은 voices·fluid는 `null`)·`languages`·`params`(카드에 적혀 있을 때만)는 `null`일 수 있다. 앱은 `revision`의 앞 8자만 보이고 전체는 `title`에 둔다. 값은 모델 카드(HF API·README)·NOTICE로 2026-10-14에 확인했고, 확인하지 못한 값은 추측하지 않고 `null`이다. 이름·만든 곳 같은 문구의 기준은 WORDS.md §4.14다.

- **`unregistered`(추가 키, 2026-10-15).** 모델 폴더 바로 아래의 **등록되지 않은 폴더**(옛 버전 모델 등)의 `[{name, bytes}]`(이름순, 없으면 `[]`). 파일·숨김 항목(`.tractus-models.lock` 포함)·심볼릭 링크는 세지 않는다. `bytes`는 폴더 안 파일 크기의 합이다. `models prune`이 지우는 목록과 같다. **모델 모양(완료 표시·`config.json`·`*.safetensors`가 있는) 폴더만** 나오고, 모델 폴더에 등록된 모델이 하나도 없거나 노트 폴더(`TRACTUS_HOME`이거나 `meetings/`·`recordings/`를 품은 곳)면 항상 `[]`다: 모델 폴더를 문서·노트 폴더로 잘못 골랐을 때 사용자 폴더가 지워지지 않게 한다.
- `state`: `installed`(파일이 모두 있고 크기가 맞음) · `missing`(없음) · `partial`(일부만, 또는 받다 만 `.incomplete`·`.part`가 있음. `installed_bytes`에 받은 바이트) · `corrupt`(파일 크기가 다름, voices는 sha256 불일치). fluid는 모델 폴더와 도우미 프로그램이 모두 있어야 `installed`(모델만 있으면 `partial`).
- `group`: `convert` · `speakers` · `words` · `search`. `level`: `required` · `recommended` · `optional`. `level_note`(추가 키, 2026-10-14): 같은 기능의 필수 모델 여럿 중 하나만 있으면 될 때 `"one_of"`, 아니면 `null`. 지금은 등록된 변환 엔진(`asr-std`·`asr-lite`·`asr-ko-mix`)과 직접 추가한 엔진만 `one_of`이고(레지스트리의 `ONE_OF`) `level`은 그대로 `required`다: **`level` 값을 바꾸지 않아 옛 소비자는 그대로 읽는다.** 앱은 `level: required` + `level_note: one_of`를 `필수 (엔진 중 하나)`로 보이고, 하나라도 설치됐으면 `변환 엔진: 설치됨`으로 본다(WORDS.md §4.15). `tractus models list`(사람용 출력)도 같은 글자를 쓴다. `doctor`의 `models` 항목에도 같은 키가 있다. `download_active`: 다른 프로세스가 이 폴더에서 받는 중.
- 받기를 마치면 HF 모델 폴더에 `.tractus-model.json`(`{id, revision, files, completed_at}`)을 **맨 마지막에** 쓴다. 상태 판단은 파일 크기가 기본이고, 이 표시가 있으면 `revision`이 레지스트리와 같은지도 본다(다르면 `partial`: 다시 받으면 새 리비전으로 채운다). 표시가 없는 폴더(직접 받은 것)는 파일이 맞으면 설치로 본다. 내용 해시는 voices만 확인한다.

#### `tractus models download [ID …] [--preset required|standard|lite|all] [--progress-json]`

ID와 프리셋을 함께 주면 합친다(중복 제거, 레지스트리 순서). 이미 설치된 모델은 건너뛴다. HF 모델은 `huggingface_hub.snapshot_download(repo, revision, local_dir, allow_patterns=<레지스트리의 파일 목록>)`로 받고(이어받기), voices는 URL에서 받아 sha256을 검증하며(`.part`에서 Range로 이어받기. 이미 크기가 다 찬 `.part`는 요청 없이 sha256만 확인한다), fluid는 도우미 `tractus-diar download --models <폴더>`를 부른다.

| 프리셋 | 모델 |
| --- | --- |
| `required` | `vad` + 메모리가 권하는 엔진(16GB 이상 `asr-std`, 미만 `asr-lite`) |
| `standard` | `vad` `asr-std` `diarizer` `aligner` `embedding` `voices` (실시간 텍스트 변환을 쓰려면 `asr-lite`를 더한다: 표준 엔진은 실시간 지연이 길어 못 쓴다, §2.8) |
| `lite` | `vad` `asr-lite` `diarizer` |
| `all` | 전부. `tractus-diar`가 없으면 fluid는 건너뛰고 경고 `fluid_skipped` |

- **받기 전 확인.** 받을 바이트(이미 받은 만큼 뺀 값)의 1.1배보다 남은 공간이 적으면 아무것도 받지 않고 `disk_full`. `corrupt`인 모델이 있으면 `corrupt`(받기는 아무것도 지우지 않는다: `models remove <id> --yes` 뒤에 다시 받는다).
- **한 번에 하나.** 모델 폴더의 `.tractus-models.lock`을 `flock`으로 잡고 PID를 적는다. 이미 받는 중이면 `busy`. 프로세스가 죽으면 잠금은 저절로 풀린다. `models list`의 `download_active`는 잠금을 잡아 보지 않고 이 PID가 살아 있는지만 본다(확인이 받기를 막지 않는다).
- **SIGTERM·SIGINT.** HF 받기는 `hf_xet`을 끄고(`HF_HUB_DISABLE_XET`) 일반 HTTP로 받는다: xet은 진행을 자기 스레드에서 알려서 취소가 전송을 멈추지 못한다. 받던 파일(`.incomplete`·`.part`)을 남기고 잠금을 놓고 `{"event":"cancelled"}`, 종료 코드 130. 같은 명령을 다시 돌리면 이어받는다. 두 번째 신호는 즉시 종료한다.
- 종료 코드: 성공 0, 오류 1, 인수 오류 2, 중단 130.

이벤트(`--progress-json`, stdout JSON Lines):

```jsonc
{"event":"warning","code":"fluid_skipped","message":"…"}                       // preset all인데 도우미가 없음
{"event":"stage","stage":"download","model":"asr-std","index":2,"count":3,"size_bytes":2467856503}
{"event":"progress","model":"asr-std","file":"model.safetensors","bytes_done":123456,"bytes_total":2467856503,
 "overall_done":1361779,"overall_total":2469094826}                              // 0.25초에 한 번 이하. file은 최선(아직 덜 받은 가장 큰 파일, 없으면 null)
{"event":"model_done","model":"asr-std"}
{"event":"done","models":["vad","asr-std"],"already":["diarizer"]}              // models: 이번에 받음, already: 이미 설치돼 건너뜀
{"event":"error","message":"…","code":"no_network","model":"asr-std"}           // model은 있을 때만. 종료 코드 1
{"event":"cancelled"}                                                           // 종료 코드 130
```

오류 코드: `no_network`(연결·DNS·시간 초과·`HF_HUB_OFFLINE`) · `disk_full`(사전 확인 또는 `ENOSPC`) · `auth`(HTTP 401·403, 비공개·약관 동의가 필요한 저장소) · `hash_mismatch`(sha256 또는 받은 뒤 크기 불일치. voices는 받은 파일을 지운다) · `helper_missing`(fluid인데 `tractus-diar`가 없음, `message`에 빌드 명령) · `corrupt`(받기 거부, 먼저 remove) · `busy`(다른 받기 진행 중) · `bad_argument`(모르는 ID·프리셋, 종료 코드 2) · `unknown`. 오류 문구는 `자세히`에 접는다.

#### `tractus models remove ID [--yes]`

모델 폴더 하나를 지운다. 모델 폴더(`TRACTUS_MODELS_DIR`) 바로 아래의 실제 폴더만 지우고(심볼릭 링크나 바깥을 가리키면 `unsafe_path`. 폴더가 아닌 파일이어도 같다), 받기 잠금을 잡을 수 없으면 `busy`. `--yes` 없이는 확인한다. 출력: `{"id": "vad", "removed": true, "freed_bytes": 1238323}`(폴더가 없으면 `removed: false`). fluid는 모델 폴더만 지우고 도우미 프로그램은 그대로 둔다. 이 명령 말고는 코어가 모델 파일을 지우지 않는다.

#### `tractus models prune [--yes] [--json]`

등록되지 않은 폴더(`models list`의 `unregistered`: 모델 모양인 폴더만, 노트 폴더·모델 없는 폴더에서는 비어 있다)를 모두 지운다. 모델 폴더(`TRACTUS_MODELS_DIR`) 바로 아래의 실제 폴더만 대상이다: 파일·숨김 항목·심볼릭 링크는 건드리지 않고, 지우기 직전에 `remove`와 같은 검사(링크 아님, 부모가 모델 폴더)를 다시 한다. 받기 잠금을 잡을 수 없으면 `busy`(받는 중이면 거부). `--yes` 없이는 폴더 목록과 크기를 **stderr**에 보이고 확인한다(stdout은 결과뿐이다). 출력(stdout, `--json`일 때 JSON; 없으면 한 줄 요약): `{"removed": [{"name", "bytes"}], "freed_bytes": N}`. 지울 것이 없으면 `{"removed": [], "freed_bytes": 0}`. 레지스트리가 폴더 이름을 바꾸면(예: 2026-10-15 임베딩 bf16 → 8bit) 옛 폴더가 여기에 나타나므로 새 버전으로 올린 사용자가 용량을 되찾는 길이다.

#### `tractus doctor [--json]`

없는 것이 있어도 종료 코드 0이다. 앱은 시작할 때, 받기·지우기 뒤, 창에 초점이 돌아올 때 부른다.

```json
{"system": {"arch": "arm64", "macos_version": "15.2", "memory_gb": 16.0, "meets_min": true, "problems": [],
            "standard_recommended": true, "disk_free_bytes": 199610109952, "models_dir": "…"},
 "tools": {"brew": {"found": true, "path": "/opt/homebrew/bin/brew", "version": null},
           "ffmpeg": {"found": true, "path": "/opt/homebrew/bin/ffmpeg", "version": "8.1.1"},
           "recorder": {"found": true, "path": "…/recorder/.build/release/tractus-rec"},
           "diar_helper": {"found": false, "path": "…/recorder/diar/.build/release/tractus-diar"}},
 "models": [{"id": "vad", "level": "required", "level_note": null, "state": "installed"}, …],
 "capabilities": [{"id": "convert", "name": "텍스트로 변환", "ready": false, "missing": ["asr-std", "ffmpeg"],
                   "hint": "tractus models download asr-std; brew install ffmpeg"}, …],
 "recommended_track": "standard", "effective_track": null}
```

- 최소 사양: macOS는 Apple Silicon(`arm64`), macOS 14.4 이상, 메모리 8GB 이상(`not_apple_silicon` · `macos_too_old` · `memory_low`), Windows는 x64(`AMD64`/`x86_64`), Windows 10 빌드 19041 이상, 메모리 8GB 이상(`unsupported_arch` · `windows_too_old` · `memory_low`). 못 미치면 `meets_min: false`와 `problems`. 표준 엔진은 16GB 이상을 권한다(`standard_recommended`).
- 도구 위치: `brew`는 `PATH` 또는 `/opt/homebrew/bin`·`/usr/local/bin`(ffmpeg 설치 안내용, 기능에는 쓰지 않는다), `ffmpeg`는 `PATH`, `recorder`는 `$TRACTUS_REC_BIN` → 앱 번들(`sys.executable`이 `<앱>/Contents/Resources/runtime/bin`에 있을 때 `../../bin/tractus-rec`, Windows 설치본은 `<설치 폴더>\runtime\python.exe`일 때 `..\bin\tractus-rec.exe`) → 저장소에서 빌드한 `recorder/.build/release/tractus-rec`(Windows는 `recorder/win/target/release/tractus-rec.exe`) 순으로 찾고, `diar_helper`는 같은 규칙으로 `$TRACTUS_DIAR_BIN` → `bin/tractus-diar` → `recorder/diar/.build/release/tractus-diar`다(`paths.tool_bin`, 존재하는 첫 후보. 하나도 없으면 저장소 배치일 때 저장소 경로, 아니면 번들 경로를 `path`로 알린다). **코어는 저장소 위치를 가정하지 않는다**: `capabilities[].hint`와 `helper_missing`의 빌드 명령(`cd <저장소>/recorder … swift build`, Windows 녹음 프로그램은 `cargo build --release`)은 저장소 배치(`recorder/Package.swift`가 있음)일 때만 나오고, 아니면 `TRACTUS_REC_BIN`·`TRACTUS_DIAR_BIN`으로 위치를 알리라는 일반 안내가 나온다(`paths.build_hint`). 앱이 다른 위치를 쓰면(설정의 녹음 프로그램 경로) 환경변수로 넘긴다. 마이크·시스템 오디오 권한은 macOS가 첫 녹음에서 물으므로 미리 확인할 방법이 없다.
- `capabilities[].missing`은 채울 모델 ID와 도구 이름(`ffmpeg` · `recorder` · `diar_helper`), 그리고 못 채우는 `memory`(live, 16GB 미만)와 `platform`(v3.151: 요구 모델이 이 운영체제의 등록 목록에 없음, Windows 미리보기, docs/design/asr-onnx.md 4.2. 이때 `missing`은 `["platform"]` 하나이고 `hint`는 이유 문장)이다. 앱(`caps.ts` `decide`)은 `platform`을 다른 이유보다 먼저 보고, 모델 화면 대신 이유 한 문장(`Windows 미리보기에서는 아직 쓸 수 없는 기능입니다. 다음 판에서 하나씩 엽니다.`)만 보인다. 모델 화면의 구성 단추·엔진 고르기와 점검의 모델 행도 등록 목록에서 만든다(목록에 없는 구성·행은 숨긴다, WORDS.md §4.15). `vad`+엔진이 둘 다 없으면 엔진은 메모리가 권하는 쪽만 적는다. `partial`·`corrupt`인 모델은 없는 것으로 친다. `hint`는 개발자용 명령이다(`tractus models download <id>`, `brew install ffmpeg`, 빌드 명령).
- `recommended_track`: 메모리가 권하는 트랙(`standard`|`lite`). `effective_track`: 지금 `--track` 없이 변환하면 쓸 트랙, 쓸 수 있는 엔진이 없으면 `null`.

#### 변환 엔진 자동 선택 (`transcribe`)

`--track`이 없으면 메모리가 권하는 트랙의 모델이 있으면 그것을 쓴다. 없고 다른 트랙의 모델이 있으면 그것으로 변환하고 경고 `{"event":"warning","code":"asr_track_fallback","message":"…"}`를 낸다(진행 중 작업의 이어하기는 기록된 트랙을 그대로 쓴다). 둘 다 없으면 지금처럼 `model_missing`(종료 코드 1, `message`에 `tractus models download <id>`와 `hf download …`). 고른 트랙은 지금처럼 `transcript.json`의 `asr.track`에 남는다. `--track`을 직접 주면 그 트랙만 쓴다. "쓸 수 있다"는 설치가 끝났거나(§위), 가중치 없이 `config.json`만 있는 폴더(직접 만든 폴더·테스트 픽스처)이고 받다 만 파일이 없는 경우다. `local_model`(변환·실시간이 모델을 열기 전)도 같은 검사를 하므로, 받다 만 모델은 트레이스백 대신 `model_missing`으로 알린다.

- **알려진 한계.** 허브가 파일 이름을 알려 주지 않아 `progress.file`은 추정이다. 이어받기 때 `bytes_done`은 허브 막대의 값이라 이미 받은 바이트를 빼고 시작할 수 있다. `fluid`의 받기 진행은 도우미가 이벤트를 내지 않아 `stage`와 `model_done`뿐이다. 받는 중에 앱 프로세스가 강제 종료되면 `.incomplete`가 남는다(다시 받으면 이어받는다). 설치 판정은 크기만 보므로 같은 크기로 바뀐 가중치는 못 잡는다(voices는 sha256 확인, 리비전이 다른 폴더는 완료 표시로 잡는다).

#### 변환 엔진 고르기·직접 추가 (v3.59, docs/design/asr-engines.md)

- **고르기.** `tractus transcribe … --engine <모델 ID>`(변환 엔진이 아닌 ID는 종료 코드 2). 받아 두지 않은 엔진이면 경고 `asr_engine_missing` 뒤 메모리가 권하는 기본 엔진으로 변환한다. `--track`보다 우선한다. 엔진을 정하지 않으면 메모리가 권하는 기본 엔진 → 다른 기본 엔진 → 받아 둔 다른 엔진(등록 순서) 순이다. 이어 할 작업의 엔진을 지웠으면 같은 노트 폴더에서 지금 엔진으로 처음부터(`asr_engine_changed`). 엔진을 불러오지 못하면 오류 `model_load_failed`.
- **기록.** `transcript.json`·`.job.json`의 `asr.engine`(계열 `qwen3`·`whisper`·`sensevoice`, 없으면 예전 Qwen), `asr.track`(기본 두 엔진은 `standard`·`lite`, 나머지는 모델 ID), `asr.model`(저장소 ID).
- **직접 추가.** `tractus models add <저장소> [--revision R]` → `{"id", "repo", "revision", "engine", "size_bytes", "license"}`. 허브에서 파일 목록·크기·커밋 해시를 읽어 모델 폴더의 `custom-models.json`(`{"models": [{id, repo, revision, engine, files, name, license, added_at}]}`)에 넣는다. ID는 `custom-<저장소를 소문자·하이픈으로>`(40자까지, 겹치면 `-2`), 폴더 이름은 ID다. 맨 위 폴더의 `*.json`·`*.safetensors`·`*.npz`·`*.txt`·`*.tiktoken`·`*.model`·`am.mvn`만 받는다. 거부(종료 코드 2): `bad_repo`, `unsupported_model`(config.json·가중치·계열별 필수 파일이 없음), `unsupported_engine`(지원하지 않는 `model_type`), `not_found`. 같은 저장소를 다시 추가하면 같은 ID로 리비전·파일을 새로 고친다. 받기는 `models download <ID>`, 지우기 `models remove <ID>`는 목록에서도 뺀다. `prune`은 직접 추가한 폴더를 지우지 않고, `move`는 목록 파일도 옮긴다.
- **`models list --json`** 줄에 `engine`(변환 엔진 계열, 아니면 null)·`custom`(직접 추가)을 더했다. 직접 추가한 엔진은 `level: required`, `level_note: one_of`, `needed_by: ["convert"]`.
- **앱.** 설정 `asr_engine`(모델 ID, 비면 자동)을 `set_asr_engine(id|null)`이 `patch_settings`로 바꾸고, 변환(바로 변환·파일 가져오기·나중 변환)을 띄울 때 Rust가 `--engine`을 붙인다(`Settings::with_asr_engine`). `models_add(repo)`는 저장소 ID 모양을 먼저 검사한다(`models::valid_repo`). 모델 화면이 지금 쓰는 엔진을 코어와 같은 순서로 계산해 `기본 엔진`을 표시한다(`models.engineInUse`). 실시간 텍스트 변환은 Qwen3-ASR 0.6B 그대로다.

### 2.16 녹음과 변환 나누기: `tractus recording finish`, `tractus transcribe --into` (v3.25)

지금까지는 녹음을 멈추면 곧바로 텍스트 변환이 돌았다. 이제 **저장**과 **변환**이 따로다: 녹음을 멈추고 변환 없이 노트로 저장해 두었다가(**변환 전** 노트) 나중에 같은 노트를 그 자리에서 텍스트로 변환한다. 바로 변환하는 길(`transcribe --recording <폴더>`)은 그대로이고 한 바이트도 달라지지 않는다.

```
tractus recording finish <녹음 폴더> [--title T] [--progress-json]     # 변환 없이 "변환 전" 노트로 저장
tractus transcribe --into <노트> [--track …] [--language …] [--term …] [--keep-tracks] [--no-diarize] [--max-speakers N] [--diarizer …] [--no-align] [--progress-json]   # 변환 전 노트를 그 자리에서 변환
```

**"변환 전" 노트의 transcript.json** (schema_version 2, `kind`는 없다 = 녹음 노트):

```jsonc
{ "schema_version": 2, "state": "recorded",            // 선택 키. 변환이 끝나면 키가 없어진다. 판별은 store.is_recorded(t)
  "meeting_id": "01K…", "title": "녹음 14:00", "created_at": "2026-10-02T14:00:00+09:00",   // created_at = 녹음 시작 시각
  "audio": { "file": "audio.ogg", "duration_sec": 8.0, "source": "<녹음 폴더 이름>", "sha256": "<원본 트랙 해시>" },
  "speakers": {}, "diarization": null, "segments": [] }  // asr 키는 없다 (변환 뒤에 생긴다)
```

노트 폴더: `audio.ogg`(Opus 32kbps, 바로 들을 수 있다), `memos.json`(녹음 중 메모·북마크, 있으면), `tracks/`(원본 `mic.wav`·`system.wav`·`recording.json`, 손실 없는 변환용), `transcript.json`, `transcript.md`(머리말 `state: recorded`, 본문은 `아직 텍스트로 변환하지 않았습니다.`와 녹음 중 메모·북마크·`## 메모`. **`transcript.vtt`는 없다**, 변환하면 생긴다). 변환이 끝나면 `state`가 사라지고 `tracks/`가 지워진다(`--keep-tracks`면 남긴다).

#### `recording finish`

- `<녹음 폴더>` = `tractus-rec`가 만든 폴더(`recordings/<ULID>`). `--title`이 없으면 `녹음 HH:MM`(녹음을 시작한 이 Mac의 시각), 폴더는 `meetings/<날짜>_<제목>_<새 ULID>/`. 제목은 `notes.clean_title`(공백 정리, 1–120자, 아니면 종료 코드 2 `bad_input`). 녹음 폴더의 `attach.json`(§2.11)은 보지 않는다: 항상 새 노트다(덧붙일 녹음은 앱이 `transcribe --recording --append-to`를 쓴다).
- 이벤트: `stage(decode)`(원본 해시·길이 계산) → `stage(encode)`(`audio.ogg`가 이미 있으면 생략) → `done {meeting_id, meeting_dir}`. `--progress-json`이 없으면 stdout에 `{"meeting_id": "01K…", "meeting_dir": "<절대 경로>"}` 한 줄.
- 오류(코드는 위 표): `recording_missing`(폴더 없음·소리 없음, 종료 코드 2), `bad_input`(2), `ffmpeg_missing`·`audio_failed`(1), `interrupted`(130). **오류가 나도 녹음 폴더는 지우지 않는다.**
- **순서와 안전.** 노트 폴더 만들기(+표시 파일 `.finish.json` = 녹음 폴더 이름·`meeting_id`·제목·원본 해시·길이) → `audio.ogg`(`audio.part.ogg`로 만들어 이름 바꾸기) → `memos.json` → 트랙·`recording.json`을 `tracks/`로 **복사**(`.part`로 복사한 뒤 이름 바꾸기) → **`transcript.json`(마지막, 완료 표시)** → 녹음 폴더 비우기(원본은 여기서 지운다) → `.finish.json` 지우기. `transcript.json`이 없는 폴더는 노트가 아니다(목록·검색·`find_meeting_dir`에 나오지 않는다). 어디서 끊겨도(SIGKILL 포함) 같은 명령을 다시 실행하면 `.finish.json`으로 같은 노트 폴더를 찾아 이어서 끝낸다. 끊겨도 녹음 폴더는 온전해서(복사이므로) 앱의 `변환 대기 중인 녹음` 목록(`recording.json`이 있는 폴더)에서 사라지지 않고, 그 목록의 `변환`이 트랙 일부만 변환하는 일도 없다. 디스크 부족 같은 `OSError`는 코드 없는 오류 이벤트(`녹음을 저장하지 못했습니다: …`, 종료 코드 1)로 알린다. `transcript.json`까지 쓰고 끊겼으면 다시 실행했을 때 녹음 폴더 정리만 한다. 이미 정리된 녹음 폴더(없음)는 `recording_missing`이다.
- 소리 길이는 녹음의 오디오 시계(`recording.json`의 `duration`과 같다, §1)가 아니라 트랙을 실제로 디코딩해 잰다(충돌한 녹음은 `duration`이 null일 수 있다). 일시정지(`pauses`, §1)는 WAV에 이미 빠져 있어 코어가 할 일이 없다: `memos.json`의 `t`는 `marks[].t` 그대로 오디오 시계이고 `audio.ogg`·원본 트랙과 같은 시각이다.
- 끊긴 녹음 폴더(충돌로 `duration`이 null)도 그대로 저장한다. 바로 변환하는 길과 마찬가지로 `recording.json`의 `tracks`와 `started_at`만 필요하다.

#### `transcribe --into <노트>`

- `<노트>` = 폴더 또는 `meeting_id`(일부). 파일·`--recording`·`--append-to`와 함께 쓰면 종료 코드 2(`BadParameter`). `--title`은 무시한다(제목은 노트의 것). 나머지 옵션은 `transcribe`와 같다.
- **입력.** `tracks/`의 원본 트랙을 `recording.json` 순서대로 `amix`(normalize=0)해 변환한다(바로 변환하는 길과 같은 소리 → 같은 결과). `tracks/`가 없거나 비었으면 `audio.ogg`를 디코딩해 변환하고 경고 `tracks_missing`을 낸다(음질이 조금 낮을 수 있다). 둘 다 없으면 `note_audio_missing`(종료 코드 2).
- **검사(처리 전, 종료 코드 2, 아무것도 쓰지 않는다).** 노트를 못 찾으면 `code` 없는 `error`(`resolve_meeting`과 같다). 변환 전이 아니면 `code: not_recorded` + 문장 `이미 텍스트로 변환한 노트입니다.`(메모 노트는 `녹음이 없는 노트라 텍스트로 변환할 수 없습니다.`). 중복 파일 검사(`duplicate`)는 하지 않는다.
- **이벤트는 `transcribe`와 같다**: `stage(decode)` → `vad` → (`diarize`) → (`voices`) → `load_model` → `transcribe` + `progress` → `align` → `index` → `done {meeting_id, meeting_dir}`. 이미 `audio.ogg`가 있으므로 `encode` 단계는 나오지 않는다. 중단하면 종료 코드 130 `interrupted`.
- **노트 폴더 안에서 돈다.** 이어하기 파일 `.job.json`(새 필드 `convert: true`)·`.chunks.jsonl`을 그 폴더에 둔다. 변환 전 노트는 `transcript.json`이 있으므로 평소 `store._clean_stale_job`은 작업 파일을 낡은 것으로 지우지만, **노트가 아직 `state: recorded`인 동안**(`store._job_pending`, §2.11의 덧붙이기와 같은 방식)은 지우지 않는다. `find_job(meetings, sha, append_to=…, into=<meeting_id>)`는 작업을 세 종류(새 노트 / 덧붙이기 / 변환)로 가르므로 서로 이어받지 않는다. 중단해도 노트는 변환 전 그대로이고 같은 명령으로 이어진다(VAD·화자 분리·끝난 청크는 다시 하지 않는다). 해시는 저장할 때 잰 원본 트랙의 것을 쓴다.
- **합치기(`deferred.finish_convert`, `note_lock` 안).** 끝난 청크로 만든 결과(`build_transcript`)의 `schema_version`·`audio`·`asr`·`speakers`·`diarization`·`segments`를 **다시 읽은** transcript.json에 쓰고 `state`를 지우고 `updated_at`을 올린다. 그 밖의 키(`title`·`memo`·`favorite`·`tags`·`folder`·알 수 없는 키)는 다시 읽은 쪽 그대로라서 **변환하는 동안 앱에서 고친 제목·메모·태그가 살아남는다**. `align`의 단어 시각 저장(`_save_words`)도 같은 방식이다. `transcript.json`이 마지막, 끝나면 `.job.json`·`.chunks.jsonl`을 지운다. 변환하는 사이 다른 실행이 먼저 변환했으면 덮어쓰지 않고 `not_recorded`(종료 코드 2)다.
- **결과는 바로 변환한 노트와 같다.** 같은 녹음을 `transcribe --recording`으로 바로 변환한 노트와 `meeting_id`·`updated_at`을 뺀 transcript.json·`memos.json`·파일 구성이 같다.

#### 변환 전 노트를 읽는 쪽 (대화 0개, 오디오 있음)

| 기능 | 동작 |
| --- | --- |
| 검색·색인 | 대화가 없으니 **메모 줄만** 색인된다(§2.10 `source: "memo"`). 메모도 없으면 청크가 없다. 오류 없음 |
| `summarize` | 종료 코드 2, `code: not_converted`, `먼저 텍스트로 변환하세요.` 파일은 만들지 않는다 |
| `ask --meeting` | 근거가 메모 줄뿐(또는 없음). 근거가 없으면 경고 `not_converted`를 내고 LLM을 부르지 않고 `근거 없음` done(`provider`·`model` null)으로 끝난다. 메모가 있으면 메모로 답한다 |
| `export` | `txt`·`md`·`csv`·`docx`·`bundle`은 된다(대화 내용은 비고 메모 절은 있다. `bundle`은 `audio.ogg`·transcript.json·md·memos.json이고 `tracks/`는 넣지 않는다). **`srt`·`vtt`는 종료 코드 2** + `아직 텍스트로 변환하지 않아 자막 파일로 내보낼 수 없습니다. 먼저 텍스트로 변환하세요.` (`export.NO_SUBTITLES_RECORDED`) |
| MCP | `list_meetings`에 `state`(`"recorded"` 또는 null)가 있다. `get_transcript`는 `변환 전` 머리 줄 + 안내 한 줄 + 메모 구간을 돌려준다. `save_summary`는 ToolError |
| `notes list --json` | 한 줄마다 `"state": "recorded" \| null`가 더해진다(`organize.note_row`) |
| 앱 `list_meetings`·`load_meeting`(Rust `MeetingInfo`) | 변환 전 노트에만 `tracks_bytes`(노트 폴더 `tracks/` 아래 파일 크기의 합, 없으면 0)가 더해진다. 코어 JSON이 아니라 앱이 폴더를 읽어 만든다. 화면은 이 크기를 보여 주기만 한다(WORDS §4.18) |
| `render` | `transcript.md`만 다시 쓴다(vtt 없음). 몇 번 돌려도 같다. `asr` 블록이 없어도 죽지 않는다 |
| `align`, `speakers rename/set/merge/dismiss`, `segments edit`, `voices enroll/match` | 종료 코드 2, `code: not_converted`, `먼저 텍스트로 변환하세요.` (`speakers list`는 빈 목록) |
| `note save`, `note title`, `note meta`, `folders` | 그대로 된다. `note save`는 `memo` 블록을 쓴다(`kind: "recording"`) |
| 삭제 | 폴더째 휴지통(§2.9)이라 `tracks/`도 함께 간다. 변환 중이던 작업이 끊겨 `.job.json`·`transcript.json`이 둘 다 있으면 "끝난 노트"로 보아 앱의 삭제 검사를 통과한다(§2.7.2) — 변환 중(실행 중)에는 앱의 `BusyGuard`가 막는다 |
| `transcribe <파일>`·`--recording`·`--append-to` | 변환 전 노트의 해시는 `find_transcribed`(중복 검사)에서 제외된다. `--append-to`는 `append_has_audio`로 거절한다 |

문장(`먼저 텍스트로 변환하세요.` 등)은 WORDS.md §4.7이고 코어는 `store.NOT_CONVERTED`·`store.NOT_CONVERTED_NOTE`·`deferred.NOT_RECORDED_*`·`export.NO_SUBTITLES_RECORDED`에 둔다.

**"이어서 녹음"(`recording attach`)은 만들지 않았다.** 변환 전 노트에 녹음을 더하려면 트랙을 여러 부분(`tracks/part2/…`)으로 두고 `audio.ogg`·변환 입력·길이·`memos.json`의 시각(두 번째 녹음의 `t`에 첫 부분의 길이를 더해야 한다)을 이어 붙여야 한다. 일시정지 후 계속(§1)이 같은 녹음 안에서 "끊었다 이어서"를 이미 해결하므로 따로 두고 필요해지면 만든다.

### 2.17 노트 완성: `tractus summarize <노트> --template enhanced` (v3.36)

설계: [docs/design/enhanced-notes.md](../design/enhanced-notes.md). 문구: WORDS.md §4.22.

- **입력:** 대화 내용(요약과 같은 줄 모양) + `내가 적은 메모`. 메모 탭 줄(`m####`)을 적은 순서로 먼저, 녹음 중 메모·북마크(`memos.json`)를 시각 순으로 그 뒤에 둔다. 녹음 중 메모에는 저장하지 않는 ID `r####`를 시각 순으로 매번 같은 규칙으로 붙인다. 기존 요약 프롬프트는 바뀌지 않는다(녹음 중 메모는 노트 완성에만 쓴다).
- **출력:** `summaries/enhanced.json`(요약 v2) + `kind: "enhanced"`, 섹션마다 `part`(`memo` | `extra` | `todos`)·`source`(`m####`·`r####`, memo만)·`at`(녹음 중 메모·북마크의 초). `overview`는 비고, `prompt`는 없다(`prompt_hash`만). 순서는 내 메모(입력 순서) → 메모에 없던 내용 → `할 일`.
- **검증(1회 재요청):** 근거는 대화 줄 `s####`만이고 비어 있지 않다. 모든 메모 ID가 블록 `source`에 빠짐없이 한 번씩 나온다. 없는 메모 ID를 쓰지 않는다. **후처리(재요청 없음):** 메모 원문을 제목으로 덮어쓰고(북마크는 `북마크 m:ss`) 입력 순서로 다시 정렬한다. owner 정리는 요약과 같다.
- **거절:** 메모 노트 → 종료 코드 2, code `no_recording`. 변환 전 → `not_converted`. 대화 없음 → `no_segments`. `--custom`과 함께 쓰면 `bad_input`. `templates list`에는 나오지 않는다.
- **이벤트:** 요약과 같다(`stage summarize` → `done`의 `summary_key: "enhanced"`). 검색 색인은 갱신하지 않는다.
- **앱:** 메모 탭의 `EnhancedNote`가 `summary_start`(template `enhanced`)로 만든다. `내 메모 | 완성된 노트` 전환이 있고, 내 메모 편집기는 숨기기만 하고 언마운트하지 않는다. 요약·택트 답변의 `메모 n번째 줄` 칩이 사용자의 마지막 보기 전환보다 나중이면 내 메모를 보인다(`memoTabShowing`, 그리는 시점에 정해야 편집기가 보이는 채로 줄을 고른다). 세부를 못 찾은 내 메모 줄은 화면·`enhanced.md`·docx 모두 `대화에서 관련 내용을 찾지 못했습니다`로 남는다. 낡음은 요약과 같은 편집 횟수 비교다. 요약 탭 목록에도 한 칸으로 보이고, `다시 만들기`는 같은 명령이다(`rerunSpec`). 만드는 동안 노트 삭제를 막는다. 내보내기·MCP는 요약 key `enhanced`로 읽는다.

**알려진 한계.** 완성된 노트는 읽기 전용이다(고치려면 내 메모를 고친 뒤 `다시 완성`). 녹음이 길면 대화 전체를 한 번에 보낸다(요약과 같다). 메모가 대화보다 단정적인 표현으로 바뀌는 경우가 있다(가상 회의에서 '모으면 좋겠다'를 '모으기로 했다'에 가깝게 씀). WKWebView에서 손으로 확인하지 못했다(미리보기·vitest·tsc만).

### 2.17.1 회의록: `tractus summarize <노트> --template minutes`, `tractus minutes <노트> show|save` (v3.56)

설계·형식은 docs/design/meeting-minutes.md, 문구는 WORDS.md §4.26이다.

- **코어 `minutes.rs`:** 녹음 노트만(메모 노트 `no_recording`, 변환 전 `not_converted`, 대화 없음 `no_segments`). AI는 근거가 달린 칸만 낸다(strict JSON, 근거 ID 검사 1회 재요청). 담당·팀·기한·다음에 볼 날은 근거 문장과 대조해 없으면 지우고, 근거에 없는 숫자는 `unverified`로 표시한다. 결과는 `summaries/minutes.json`(요약 v2 + `kind: minutes`·`minutes`·`attendees`·`edited_at`, 기존 소비자용 `sections`)과 `minutes.md`(위키용 Markdown)다. 다시 만들면 `edited_at`이 지워진다.
- **`minutes <노트> show`** → `{"minutes", "attendees", "title", "generated_at", "edited_at", "markdown", "short"}` (없으면 `{"minutes": null}`). **`minutes <노트> save`**(stdin `{"minutes": …}`, show의 `minutes` 모양): 비운 줄은 지우고, 근거 ID는 노트에 있는 것만 받고, 숫자 표시를 새 문장으로 다시 잰다. 사람이 고친 담당·기한은 대조하지 않는다. 형식이 틀리면 종료 코드 2. 출력은 show와 같다.
- **앱:** `회의록` 탭(`MinutesPanel`, 녹음 노트만, 처음 열 때 만든다). `summary_start`(template `minutes`)로 만들고 Rust `minutes_show`·`minutes_save`로 읽고 고친다(저장은 차례로, 실패하면 화면을 되돌린다). `복사`는 `markdown`, `짧게 복사`는 `short`를 클립보드에 넣는다. 고친 적이 있으면 다시 만들기 전에 묻는다. 만드는 동안 노트 삭제를 막는다. 요약 탭은 `summaryTabDocs`·`summaryTemplates`로 회의록(옛 `summary.json`과 `minutes`)과 유형 `회의록`을 뺀다.
- 내보내기·MCP·Obsidian은 요약 key `minutes`로 읽는다(md는 `minutes.md`, docx는 `minutes` 칸(v3.72, 예전에는 `sections`라 이름표만 있는 안건과 세부 줄이 빠졌다), MCP 구조는 `sections`).

### 2.18 Obsidian으로 보내기: `tractus obsidian <노트> --vault <폴더>` (v3.37)

설계: [docs/design/obsidian-export.md](../design/obsidian-export.md). 문구: WORDS.md §4.23.

- **명령:** `tractus obsidian <노트> --vault <볼트> [--summary KEY] [--audio] [--force]` → stdout `{"status": "created|updated|unchanged|edited", "path": <절대 경로>, "audio": <첨부 경로>|null}`. `edited`면 아무것도 쓰지 않았다(볼트에서 고친 파일). 없는 요약 key는 종료 코드 2, 볼트가 없거나 `<볼트>/Tractus`가 데이터 폴더와 겹치면 종료 코드 2·code `obsidian_vault`, 쓰기 실패는 code `obsidian_write`.
- **위치:** `<볼트>/Tractus/<Tractus 폴더 이름 경로>/<YYYY-MM-DD 제목>.md`. 파일 이름에 못 쓰는 글자(`/\:*?"<>|`, 제어 문자, 앞의 `.`)는 공백. 같은 이름의 남의 파일이 있으면 ` (2)`부터. 오디오(`--audio`)는 `<볼트>/Tractus/attachments/<meeting_id>.<확장자>`(크기가 같으면 다시 복사하지 않는다)이고 노트 위에 `![[…]]`로 붙인다.
- **내용:** frontmatter(`tractus_id`·`title`·`created`·녹음이면 `duration`·확정된 이름만 `participants`·`tags`·`favorite`·`folder`) → `# 제목` → 완성된 노트(`summaries/enhanced.md`, 없으면 `내 메모`) → `요약 · {이름}`(`--summary`, 없거나 `enhanced`면 기본 요약, 그것도 없으면 처음 있는 요약) → 접힌 상자 `> [!note]- 대화 내용`. 요약 md는 frontmatter·제목 줄을 빼고 제목 단계를 하나 내린다. 메모 노트는 본문이 곧 노트다.
- **기록:** `<볼트>/Tractus/.tractus.json` `{"notes": {<id>: {"path": <Tractus/ 기준>, "sha256", "body_sha256", "summary"?}}}`. 기록된 위치에 없으면 `Tractus/` 아래에서 frontmatter `tractus_id`로 찾는다. 기록이 없거나 본문(frontmatter 아래) 해시 `body_sha256`이 다르면 `edited`이고 `--force`로만 덮어쓴다(`body_sha256`이 없는 예전 기록은 파일 전체 `sha256`으로 본다). 위치가 바뀌면 새 위치에 쓰고, 고치지 않은 옛 파일만 지운다. `summary`는 `--summary`로 보낸 요약 key이고, `--summary` 없이 다시 보내면 이 노트에 그 요약이 있을 때 그것을 쓴다. 기록이 같으면 파일을 다시 쓰지 않는다.
- **사람이 넣은 속성:** 다시 쓸 때 예전 파일 frontmatter에서 Tractus가 쓰지 않는 키(위 **내용**의 키 말고, 들여 쓴 줄·`- ` 목록 줄 포함)를 새 frontmatter 끝에 그대로 붙인다. 속성만 더한 파일은 `edited`가 아니다.
- **앱:** 설정 `obsidian_vault`(비면 안 고름)·`obsidian_audio`(기본 꺼짐)·`obsidian_auto`(기본 꺼짐)는 `set_obsidian(vault, audio, auto)`이 바로 저장하고 `save_settings`는 지금 값을 지킨다. 내보내기 메뉴의 `Obsidian`은 쓰던 메모를 저장한 뒤 `obsidian_send(id, summary, force)`(요약 탭에서 고른 요약), 볼트를 안 골랐으면 먼저 폴더를 고르게 하고, `edited`면 묻고 `force`로 다시 부른다. `obsidian_open(path)`는 `<볼트>/Tractus` 안의 `.md`만 `obsidian://open?path=…`로 연다. 직접 보내기와 자동 보내기는 앱 안에서 한 번에 하나씩 쓴다(`.tractus.json`을 함께 고치지 않게).
- **자동 보내기 (`obsidian_auto`, 2026-12-08):** 앱 시작 때 뜨는 스레드(`obsidian::start_auto`)가 3초마다 `meetings/*/`를 본다. 노트의 바뀐 시각은 노트 폴더·그 안 파일·`summaries/` 안 파일과 `folders.json`의 가장 늦은 수정 시각이다(문장·메모·제목·태그·폴더·요약·완성된 노트·변환 끝이 모두 잡히고, CLI·MCP가 고친 것도 잡힌다). 지난번 보낸 뒤 바뀌었고 3초 동안 조용하면 `force` 없이 그 노트를 보낸다(요약은 기록의 `summary`, 없으면 기본 요약). 쓰는 중(`busy`)인 노트는 끝난 뒤에, `transcript.json`이 없는 폴더는 보내지 않는다. `edited`는 건너뛰고 앱 로그에 노트 ID만 남긴다(`obsidian auto: skipped <id>, edited in the vault`). 켜거나 볼트·오디오 설정을 바꾸거나 앱을 시작하면 모든 노트를 한 번 본다(바뀌지 않았으면 `unchanged`라 파일을 쓰지 않는다). 볼트 폴더가 없으면(외장 디스크) 돌아올 때까지 기다린다. 휴지통으로 옮긴 노트의 볼트 파일은 지우지 않는다.

### 2.19 캘린더 일정으로 녹음하기: 녹음 폴더의 `event.json` (v3.38)

설계: [docs/design/calendar.md](../design/calendar.md). 문구: WORDS.md §4.24.

- 앱이 녹음을 시작할 때 녹음 폴더에 `event.json` `{"title", "start", "end", "calendar", "attendees": ["이름"]}`을 쓴다. 코어는 `calendar_event.load_event`로 검사해 읽고(제목 1~200자, ISO 8601 시각, 참석자 한 줄 80자 이하·중복 제거·50명까지, 깨졌으면 없는 것), 노트 폴더로 옮긴다(`memos.json`처럼, 이미 있으면 그대로). transcript.json은 바뀌지 않는다.
- **제목:** `transcribe --recording`·`recording finish`의 기본 제목이 `녹음 HH:MM` 대신 일정 제목이다(`--title`이 이긴다).
- **hotwords:** 참석자 이름을 그 노트의 변환에만 더한다(v3.51부터 맨 앞, 그다음 `--term` → 자주 쓰는 단어 → 노트의 제목·메모에서 고른 낱말(v3.53, `asr.note_terms`), 앞의 50개). `transcribe --into`는 노트 폴더의 `event.json`을 읽는다. `glossary.md`에는 쓰지 않는다.
- **읽는 곳:** Obsidian frontmatter `attendees`, 내보내기 ZIP, 앱의 노트 상세 `attendees`(참석자 이름 고르기).

### 2.20 예시 노트: `tractus note sample` (v3.39)

첫 사용자 온보딩용 가상 회의 하나(`crates/tractus-core/assets/sample_note.json`, 내용은 tests/fixtures/sample_meeting.json의 가상 회의)를 만든다. 모델·AI 키 없이 돈다.

- stdout `{"meeting_id", "meeting_dir", "created"}`. 이미 있으면(`transcript.json`의 `"sample": true`) 그것을 돌려주고 `created: false`(하나만). 지우면(앱은 휴지통) 다시 만들 수 있다.
- 들어 있는 것: 대화 10줄과 확정한 참석자 이름 3명, 메모 탭 3줄(`memo`), 녹음 중 메모·북마크(`memos.json`), 회의록(`summary.json`), 완성된 노트(`summaries/enhanced.json`, `enhance.check`를 통과한다). 요약·완성된 노트의 provider·model은 `예시`다. 오디오는 없다(`audio.file`은 있지만 파일이 없어 재생 칸이 그렇게 말한다).
- **`"sample": true`인 노트는 검색 색인(`Index.sync`)과 MCP `list_meetings`에 넣지 않는다**: 전체 노트에 하는 질문·검색·에이전트가 가상 회의를 사실로 쓰지 않게. 노트 안의 질문·요약·내보내기는 다른 노트와 같다.
