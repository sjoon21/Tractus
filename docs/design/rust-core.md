# Rust 코어 전환 설계 (`crates/tractus-core`)

> **전환 완료 (v0.7.0~v0.7.1 + PR #163, 2026-12):** 아래 1·2단계 순수 Rust 전환이 모두 완료되어 Python 코어·런타임 번들 없이 6크레이트 워크스페이스(`tractus-core`, `tractus-index`, `tractus-llm`, `tractus-mlx`, `tractus-onnx`, `tractus-cli`)로 동작합니다. `PR #163`에서 Upstage 원격 임베딩을 제거하고 `tractus-core::embed`(Matryoshka 1024d `KURE-v3` 기본 + macOS 선택 `Qwen3-Embedding 0.6B`), `tractus-mlx::kure_embed`, `tractus-onnx::kure_embed`를 추가해 macOS·Windows 모두 100% 로컬 스마트 검색을 제공합니다.

## 1. 목표와 범위

Tractus는 이미 껍데기(`app/src-tauri`, 약 1.1만 줄)와 녹음기(`tractus-rec` Swift, `recorder/win` Rust)가 네이티브다. 그럼에도 일상 편집·검색이 한 박자 느리고 배포 번들이 무거운 이유는 두 가지다.

1. 매 동작마다 `tractus` Python CLI 하위 프로세스를 새로 띄워 부팅·`import` 지연을 지불한다.
2. 로컬 음성 추론을 위해 Python 인터프리터와 `site-packages`(현재 Mac 앱 469MB 중 Python 런타임 443MB)를 앱에 통째로 번들한다.

이 전환은 **1·2단계**에 집중한다. React/TypeScript/WebGL2 GUI(Tauri v2)는 그대로 유지한다.

- **1단계(비-ML 코어 흡수):** `src/tractus/`의 저장·편집·내보내기·LLM·검색·MCP·모델 설치 로직을 공용 Rust 크레이트 `crates/tractus-core`로 옮겨 Tauri 앱이 프로세스 내(In-process)에서 직접 호출하게 만든다.
- **2단계(로컬 ML 추론 전환):** 앞단(FFmpeg·Mel-fbank·HF `tokenizers`·안전장치·ITN)을 단일 Rust 코드로 공유하고, 텐서 백엔드는 Windows `ort`(ONNX Runtime)와 macOS Apple Silicon 백엔드로 이원화해 Python 번들을 완전히 걷어낸다.
  - **macOS 백엔드 선택:** Apple(`ml-explore`) 공식 C API **`mlx-c`** 직접 FFI 또는 커뮤니티 Rust 래퍼 **`mlx-rs`** 중 미니 PoC로 결정한다.
  - **현실적 배포 크기 목표:** Windows ONNX 경로는 Python 번들을 모두 걷어내면 설치본을 **30~45MB대**로 줄일 수 있다. 반면 macOS는 Python을 걷어내도 Apple GPU 커널(`mlx.metallib` 182MB + `libmlx.dylib` 20MB ≈ 202MB)은 그대로 실어야 하므로, 2단계 완료 후 **Mac `.app`은 약 220~240MB(현재 469MB의 절반 수준), DMG는 약 65~75MB(현재 166MB의 절반 이하)**가 현실적 목표다.

## 2. 확정된 구조 결정 (2026-12-04)

1. **커스텀 엔진 지원 범위:** 기본 목록의 `qwen3` + `whisper` 두 계열만 Rust로 이전한다. `sensevoice`는 제외한다.
2. **저장소 루트 Cargo 워크스페이스:** 저장소 루트 `Cargo.toml`에서 `app/src-tauri`와 `crates/tractus-core`(추후 `crates/tractus-cli`)를 묶고, Windows 전용 독립 크레이트 `recorder/win`은 `exclude`로 둔다.
   - 루트 `.cargo/config.toml`에 `target-dir = "app/src-tauri/target"`을 고정해 기존 빌드·배포 스크립트(`scripts/install.sh`, `scripts/build_app_bundle.sh`, `scripts/clean.sh`), CI 캐시, 문서 경로를 그대로 유지한다.
   - `recorder/win/.cargo/config.toml`에 `target-dir = "target"`을 두어 루트 설정이 상속되지 않게 차단한다.

## 3. 공존 규칙 (Python 코어 ↔ Rust 코어)

1단계와 2단계가 끝날 때까지 앱(Rust)과 CLI·MCP·변환 워커(Python)가 같은 `$TRACTUS_HOME` 폴더를 동시에 읽고 쓴다. 따라서 아래 세 규칙을 정확히 맞춘다.

### 3.1 파일 잠금 호환 (`fs_compat::lock_exclusive`)

| 플랫폼 | Python (`platform_compat.lock_file`) | Rust (`std::fs::File::lock`, MSRV 1.89) | 호환 근거 |
| --- | --- | --- | --- |
| macOS / Linux | `fcntl.flock(fd, LOCK_EX)` | `flock(LOCK_EX)` | 동일 커널 잠금 |
| Windows | `msvcrt.locking(fd, LK_NBLCK, 1)` (0번째 바이트) | `LockFileEx` (파일 전체 범위) | 0번째 바이트가 전체 범위에 포함되어 상호 배제 |

- 잠금 파일 경로와 권한도 동일하게 맞춘다(`.glossary.lock`, `<노트>/.lock`, Unix `0o600`).

### 3.2 원자적 쓰기 (`fs_compat::write_atomic`)

- 대상 파일과 같은 폴더에 `{파일명}.{pid}.tmp`를 만들고 UTF-8 바이트를 그대로 기록한 뒤 `sync_all()` 후 `rename`으로 교체한다.
- 줄바꿈 변환을 하지 않아 Windows에서도 `\n` 바이트가 macOS와 동일하다.

### 3.3 Python 텍스트 규칙 복제 (`pytext.rs`)

Rust 표준 라이브러리와 Python `str`의 미묘한 차이가 파일 경계에서 어긋나지 않도록 헬퍼를 둔다.

- **공백(`is_py_space`):** Rust `char::is_whitespace()`에 없는 ASCII 제어 구분자 `\x1c`–`\x1f`를 포함해 Python `str.isspace()`/`re \s`와 일치시킨다.
- **줄 나누기(`py_splitlines`):** `\r\n`(단일 경계), `\n`, `\r`, `\x0b`, `\x0c`, `\x1c`–`\x1e`, `\u{85}`, `\u{2028}`, `\u{2029}`를 모두 경계로 처리하고, 끝 줄바꿈 뒤의 빈 조각은 만들지 않는다.
- **길이·BOM:** 글자 수 제한은 항상 `chars().count()`(Python `len`)로 세고, UTF-8 BOM은 벗기지 않는다.

## 4. 골든 픽스처 검증 방식

공존 기간 동안 **Python 코어가 동작의 기준(source of truth)**이다.

1. `scripts/gen_parity_fixtures.py`가 임시 폴더에서 Python `store` 함수를 실제로 실행해 입력·결과·출력 파일 바이트를 결정적 JSON(`tests/fixtures/parity/*.json`)으로 저장한다.
2. Python 테스트(`tests/test_parity_*.py`)는 픽스처와 현재 Python 구현이 계속 일치하는지 검증한다.
3. Rust 통합 테스트(`crates/tractus-core/tests/parity_*.rs`)는 같은 픽스처를 읽어 반환값과 파일 바이트가 100% 같은지 검증한다.

옮긴 영역의 규칙을 바꿀 때는 Python과 Rust를 함께 고치고 `uv run python scripts/gen_parity_fixtures.py`로 픽스처를 다시 생성한다.

## 5. 단계별 로드맵 (Risk-First 순서)

1단계 나머지를 먼저 옮기면 공존 기간 동안 Python과 Rust 양쪽을 이중 관리하는 비용이 커진다. 따라서 기술 불확실성이 큰 로컬 ML 전환 가능성과 실제 앱 병목을 먼저 검증한 뒤 1단계 나머지를 이어간다.

| 순서 · 단계 | 범위 | 상태 | 비고 |
| --- | --- | --- | --- |
| **1-A1** | 루트 워크스페이스 · `fs_compat` · `pytext` · `glossary` · 앱 `glossary.rs` 직접 호출 | 완료 | 색인 의존성 없음, 골든 픽스처 24건 |
| **PoC (Mac MLX)** | `Qwen3-Embedding-0.6B-8bit` on 공식 `mlx-c` 직접 FFI (vs `mlx-rs`) | 통과 | 코사인 ≥ 0.99999 · 누수 0.00MB 검증 완료 |
| **병목 실측** | 실제 앱에서 사용자가 체감하는 지연 동작 프로파일링 | 생략 | 사용자 결정(2026-12-04)에 따라 실측 없이 로드맵 진행 |
| **2-A (Windows 선제)** | `tractus-core`(`itn`·`vad`·`asr`) + `tractus-onnx` (`Silero VAD` · `Qwen3-ASR ONNX`) | 완료 | `ort 2.0.0-rc.15`(`load-dynamic`), 실모델 VAD 경계 오차 0 · ASR 0.6B/1.7B 유사도 1.0 확인 (`app` 연결은 별도 단계) |
| **1-A2** | `store` · `notes` · `align` · `polish` · `calendar_event` · `crates/tractus-index` · 앱 `edits.rs` 7종 직접 호출 | 완료 | `store_notes.json`·`index_text.json` 동등성 및 Python↔Rust `index.sqlite` FTS5·`chunks_vec` 상호운용 통과 |
| **1-B** | `export` · `obsidian` · `organize` · `sample_note` · `deferred` · `attach` · 경량 OOXML `docx` · 앱 4모듈 직접 호출 | 완료 | `phase1b.json` 파리티 · `python-docx`/실제 `ffmpeg` 인터롭 통과 · `edits`/`obsidian`/`organize` `run_tractus` 0건 |
| **1-C** | `prompts` · `summary_templates` · `summary_io` · `minutes` · `polish` · `crates/tractus-llm` · 앱 LLM·요약·회의록·노트완성·교정 직접 호출 | 완료 | `reqwest 0.13` + `rustls`(`ring`), `mock_http`·`phase1c.json`·`parity_llm` 통과 (`feat/rust-core-1c`) |
| **1-D** | `ask` · `index` 검색 · 색인 갱신 (당시 Upstage 임베딩 포함 → **PR #163에서 제거**) | 완료 | `tractus-core::ask` · `tractus-index::ask_search` 구현 및 앱 프로세스 내 직결. 원격 임베딩은 PR #163에서 제거하고 `KURE-v3` 로컬 임베딩(`tractus-core::embed`)으로 단일화 |
| **1-E** | `tractus-cli` · MCP stdio · `models` · `doctor` | 완료 | `models_registry`·`models_ops`·`doctor`·`models_download`·`tractus-cli` 구현 및 앱 `models.rs` 100% 프로세스 내 직결 (`sensevoice` 제외, `feat/rust-core-1e`) |
| **2-B** | 공통 FFmpeg · Kaldi fbank + `CAM++` 목소리 프로필 | 완료 | Kaldi fbank · `CAM++` ONNX(`ort`) · 헝가리안 매칭 · `voices.json`(`0600`) · `tractus voices` CLI · 앱 `voices.rs` 100% 직결 (실모델 코사인 ≥ `0.99999994`, `feat/rust-voices-2b`) |
| **2-C1** | `tractus-mlx`(`dlopen` `mlx-c 0.8.0`) · `Silero VAD v6` · `Qwen3-Embedding` · `CAM++` ONNX-on-MLX · macOS 앱/CLI 직결 | 완료 | macOS 상주 `tractus mcp`·`tractus index` Python 하위 프로세스 및 macOS `libonnxruntime.dylib` 의존 제거 (VAD 0표본차 · Qwen3 ≥ `0.999987` & 누수 `0B` · CAM++ MLX `1.0`, `feat/rust-mlx-2c1`) |
| **2-C2** | `tractus-core`(`mel`·`align`·`live`) · `tractus-mlx`(`Qwen3-ASR`·`ForcedAligner`·`Whisper` + `AudioEncoder` Float32 정밀도 유지) | 완료 | `qwen3` + `whisper` 계열(`sensevoice` 제외), 실모델 `Qwen3-ASR` 문자 완전 일치 · `ForcedAligner` 7/7 단어 `0.000s` 차 · `Live` E2E 통과 & 해제 후 `0B` (`feat/rust-mlx-2c2`) |
| **2-C3** | `tractus-core`(`diarize`·`FluidDiarizer`·NeMo STFT) · `tractus-mlx`(`Nemotron-3-Diarization`·`NemotronSpeakerTrack`·AOSC 압축) | 완료 | `Nemotron` Offline `mean_diff=0.000173` · `Low+AOSC` `mean_diff=0.000280` · 10/10 턴 `0.00s` 일치 · `Live` `S1` · `tractus-diar` 계약 · 해제 후 `0B` (`feat/rust-mlx-2c3`) |
| **2-D** | `tractus-core`(`Job` 저장소)·`tractus-cli` 종단 파이프라인(`transcribe`·`align`·`live`·`recording`·`notes`·`engines`)·Python 없는 macOS `.app`/`.dmg` & Windows 번들 전환 | 완료 | Mac `.app` **211MB**(기존 469MB → `-55%`, `runtime/` 178MB 중 `lib` 163MB + `tractus` 15MB, Python **0개**) · `.dmg` **70MB** · `env -i` 번들 밖 Metal GPU 실전사 통과 · `real_cli_e2e` 통과 (`feat/rust-bundle-2d`) |

## 6. `crates/tractus-core` 설계 원칙

- **외부 의존성 최소화:** `crates/tractus-core`는 C 빌드 스크립트 없는 순수 Rust 크레이트(`serde`·`serde_json`·`chrono`·`ulid`·`sha2`·`unicode-normalization`·`zip`(`deflate-flate2-zlib-rs`, 순수 Rust))만 사용해 Windows 크로스 체크를 유지한다. SQLite FTS5 + `sqlite-vec` 의존성은 `crates/tractus-index`에 격리한다. 새 크레이트는 `scripts/check_licenses.py` 기준에 따라 MIT/Apache-2.0만 허용한다(`--only cargo` 패키지 633개, copyleft 0개 확인).
- **화면 문장 분리:** `tractus-core`는 사용자에게 보이는 문장이나 파일 머리말을 직접 소유하지 않고 구조화된 오류 타입을 돌려준다. 번역된 문구·머리말은 호출자(앱 `i18n.rs` 등)가 넘긴다.

## 8. `crates/tractus-index` 및 Phase 1-A2 설계

- **SQLite 스키마·토크나이저 호환 (`src/tractus/index.py` 1:1):** `crates/tractus-index`는 `rusqlite 0.32`(`bundled`, `functions`) + `sqlite-vec 0.1.9`(`sqlite3_auto_extension`)를 사용해 기존 `$TRACTUS_HOME/.tractus/index.sqlite`(`WAL`, `SCHEMA_VERSION="3"`, `TOKENIZER_VERSION="bigram-v2"`, `chunks_fts`, `chunks_vec`)를 그대로 읽고 갱신한다.
- **벡터 보존 증분 색인(`Index::sync_keywords`):** 화자 변경·편집 시 본문이 그대로인 청크의 `chunks_vec` 임베딩을 `old_vec`으로 보존한 채 `chunks_fts`만 즉시 재구축하므로, Python 임베딩 워커를 띄우지 않고도 편집 직후 키워드 검색과 기존 벡터 검색이 함께 유지된다.
- **앱 직접 호출(`app/src-tauri/src/edits.rs`):** `marks_save` · `edit_speakers` · `edit_segments` · `polish_resolve` · `note_new` · `note_save` · `note_title` 7종이 Python 하위 프로세스 생성 대신 `tractus-core` + `tractus-index::sync_keywords`를 프로세스 안에서 직접 호출한다(`note_sample` · `export_meeting`은 1-B에서 이전).
- **검증 및 실측:** `store_notes.json` · `index_text.json` 골든 픽스처 일치, Python↔Rust `index.sqlite` FTS5·벡터 보존 상호운용 통과, 10회 반복 `note save` 지연: Python CLI `166.10ms` → Rust 프로세스 `17.70ms`(앱 내 호출은 프로세스 생성 없음).

## 7. `crates/tractus-onnx` 설계 (Phase 2-A)

- **역할 분리:** 앞단 정규화(`itn`), VAD 구간 병합(`vad`), 프롬프트·언어 파싱·루프/핫워드 에코 방지·공통 `Transcriber`(`asr`)는 `crates/tractus-core`가 `std`만으로 담당한다. `crates/tractus-onnx`는 `ort 2.0.0-rc.15`(`load-dynamic` + `std`)·`rustfft`·`half`·`tokenizers`(`fancy-regex`)를 통해 실추론(`SileroVadOnnx` · `OnnxQwen3Asr`)만 구현한다.
- **동적 로드 및 무중단 테스트:** ONNX Runtime 공유 라이브러리(`libonnxruntime.dylib` / `onnxruntime.dll`)는 프로세스 단일 `OnceLock<Environment>`로 지연 로드한다. 실패 시 상태를 캐시하지 않아 재시도할 수 있으며, `VadRunner`·`EncoderRunner`·`DecoderRunner` 트레이트를 통해 ONNX Runtime 설치 없이도 단위 테스트 12건을 실행할 수 있다.
- **Zero-Copy KV 및 온디맨드 임베딩:** `decoder_init` / `decoder_step`의 `present_keys`·`present_values` `DynValue`를 복사 없이 다음 스텝 입력(`past_keys`·`past_values`)으로 직접 이동시키고, `embed_tokens.bin`(`float16`)은 `std::fs::File` seek+read로 생성 토큰 행만 읽는다.
- **실모델 검증 결과 (macOS CPU, `onnxruntime 1.32.0`, `say -v Yuna` 6.162초 발화 및 2발화 연결):**
  - `log_mel` 스펙트로그램: Python `WhisperFeatureExtractor(128 bins)` 골든 픽스처(`mel.json`) 3종 최대 오차 `< 1e-4`.
  - `Silero VAD`: Python MLX(`silero-vad-v6`)와 청크 경계 `[[32, 126439]]` 오차 `0` 표본 일치, 소요 `35.1ms`.
  - `Qwen3-ASR 0.6B INT4`: 자동 감지 `3522.3ms` (`RTF 0.572`), `ko`+사전 단어 `954.9ms` (`RTF 0.155`), MLX 및 원문 유사도 `1.0`.
  - `Qwen3-ASR 1.7B INT8`: 자동 감지 `4665.7ms` (`RTF 0.757`), `ko`+사전 단어 `4208.4ms` (`RTF 0.683`), MLX 및 원문 유사도 `1.0`.

## 9. Phase 1-B 설계 (내보내기·Obsidian·정리·예시 노트·녹음 마무리)

- **순수 Rust 모듈 9종 이식 (`crates/tractus-core`):** Python 의존성이나 C 툴체인 없이 `audio` · `organize` · `summary_io` · `docx` · `export` · `obsidian` · `sample_note` · `deferred` · `attach`를 이식했다.
  - **`pytext.rs` 확장:** Unicode `Cf` 문자 판단·제거(`is_unicode_cf`, `strip_cf_keep_zwj`), Python `str.casefold()` 1:1 이식(`py_casefold`, 체로키 및 125개 델타 범위), `parse_iso_dt`를 추가했고, `store::folder_name_for`가 `folders.json` 객체 래퍼(`{"version": 1, "folders": [...]}`)를 읽도록 `organize::folder_name_for`에 위임했다.
  - **경량 OOXML `.docx` + ZIP 묶음:** `zip 4`(`deflate-flate2-zlib-rs`, `Cargo.lock` 내 순수 Rust 백엔드)만으로 `DocxBuilder`를 구현했다. XML 1.0 제어 문자 검사(`DocxError::InvalidXmlChar`), `xml:space="preserve"`, `Apple SD Gothic Neo` `w:eastAsia`(`w:eastAsiaTheme` 생략), `python-docx` 호환 스타일(`Normal`·`Title`·`Heading1`·`ListBullet`·`ListBullet2`·`ListBullet3`·`ListNumber`)과 `word/numbering.xml`을 생성하며, `export::render_export`는 `txt`·`md`(일반/선택 내보내기)·`srt`·`vtt`·`csv`(UTF-8 BOM + RFC 4180 `\r\n` + OWASP 수식 접두사 방지)·`docx`·`bundle`(화자 `suggested`/`dismissed` 제거)을 바이트 단위로 맞춘다.
  - **Obsidian · 정리 · 예시 노트 · 녹음 마무리:** `obsidian`(`.tractus.json` 매니페스트, `resolved` 심볼릭 링크 검사, APFS 대소문자 변경 대응 Unix `(dev, ino)` 비교, 첨부 원자 복사), `organize`(폴더 생성·이름 변경·이동·삭제 및 노트 메타·재렌더), `sample_note`(`sample_note.json`·`sample_note_en.json` 내장 + `.sample.lock`), `deferred`(충돌 복구용 `.finish.json` + 다중 트랙 `ffmpeg` `amix` 디코드·Opus 인코드 + `stage` 콜백), `attach`(`remap_ids`·`remap_chat` 인용 보존/`no_evidence` 반전)을 구현했다.
- **앱 직접 호출 (`app/src-tauri/src/`):**
  - `edits.rs` (`note_sample`, `export_meeting`), `obsidian.rs` (`obsidian_send`), `organize.rs` (`note_meta`, `folders_create`, `folders_rename`, `folders_move`, `folders_delete`), `deferred.rs` (`recording_finish`: `std::thread::spawn`으로 기존 `"job"` `stage`·`done`·`error`·`exit` 이벤트와 `busy` 잠금 유지, `convert_note`만 `tractus_embed` 유지)을 `tractus-core` 직접 호출로 전환했다.
  - `edits.rs` · `obsidian.rs` · `organize.rs`의 `run_tractus` 잔여 호출 `0건`을 확인했고, `i18n.rs`의 `summary_words` · `export_words` · `obsidian_words`와 `en.json`을 동기화했다.
- **검증 결과:**
  - `cargo test --locked --workspace` 통과 (컴파일 경고 `0개`: `tractus_app_lib` 223 passed / 6 ignored, `update_signature` 1 passed, `tractus-core` 단위 17 + 파리티 8, `tractus-index` 2 passed, `tractus-onnx` 12 passed).
  - `cargo check --locked -p tractus-core -p tractus-onnx --tests --target x86_64-pc-windows-msvc` 통과, `python3 scripts/check_licenses.py --only cargo` (패키지 `633개`, copyleft `0개`), `bash scripts/check_words.sh` 통과.
  - `.venv/bin/pytest -q tests/test_parity_phase1b.py tests/test_edit_export.py tests/test_obsidian.py tests/test_organize.py tests/test_deferred.py tests/test_attach.py tests/test_sample_note.py` (`154 passed, 2 deselected`, `@pytest.mark.slow` 2건 제외) 및 `verify_1b_interop.py`(`python-docx` 텍스트·스타일·단락 동등성 + 실제 `ffmpeg` `recording_finish` 생성) 통과.

## 10. 1-C 단계 구현 (crates/tractus-llm + 요약·회의록·노트완성·스마트교정)

- **핵심 도메인 확장 (`crates/tractus-core`):**
  - `prompts`(공통/요약/다중요약/회의록/노트완성/스마트교정/질문 프롬프트 7종 내장·블록 파싱·해시), `summary_templates`(기본 유형 6종 내장·사용자 유형 CRUD·검증), `summary_io`(기본 요약·유형별 요약·노트 완성 프롬프트/JSON 스키마/근거 세그먼트 ID 검증·쓰기·삭제), `minutes`(회의록 스키마·화자/날짜/미검증 숫자 검사·칸 편집 저장·위키/짧은 판 생성), `polish`(5,000자 창 분할·문맥 창·편집 필터링/검증·저장), `pytext` Unicode `P*`/`Nd` 테이블을 순수 Rust로 구현했다.
- **OpenAI 호환 LLM 클라이언트 크레이트 (`crates/tractus-llm`):**
  - `Cargo.lock`에 이미 잠겨 있던 `reqwest 0.13`(`json`, `stream`, `rustls-no-provider`, `system-proxy`) + `rustls 0.23`(`ring`) + `tokio 1` + `futures-util`만 사용해 외부 크레이트 추가 없이(`Cargo.lock` 외부 의존성 변경 `0개`) 구현했다.
  - 공급자 레지스트리 5종(`upstage` · `openai` · `claude` · `gemini` · `custom`) 및 `.env.local`/환경변수 해석(`resolve_env_layers`, `resolve_provider`), 루프백(`.no_proxy()`)과 원격(`system-proxy`) HTTP 클라이언트 분리, 리다이렉트 차단(`Policy::none()`), 키 비노출 오류 마스킹(`safe_hint`), 총 제한 시간(`tokio::time::timeout`)·일시 오류 백오프 재시도·스키마/검증 실패 1회 재시도, SSE `stream_chat`, `PARALLEL=4` 병렬 `polish_suggest`를 포함한다.
- **앱 직접 호출 (`app/src-tauri/src/`):**
  - `llm_key.rs`(`resolve_llm`, `run_test_for`, `llm_test`, `run_models_for`, `llm_models`), `summaries.rs`(`templates_list`, `templates_save`, `templates_delete`, `summaries_delete`, `minutes_show`, `minutes_save`, `summary_start`, `polish_start` 및 기본 요약 후 `tractus_index::Index::sync_keywords` 갱신), `jobs.rs`(`job_start` `"summarize"` 분기)를 `tractus-core` + `tractus-llm` 직접 호출로 전환했다.
  - `summaries.rs`와 `llm_key.rs` 내 `run_tractus` · `spawn_streaming` 호출은 `0건`이다.
- **검증 결과:**
  - `cargo test --locked --workspace` 통과 (컴파일 경고 `0개`: `tractus_app_lib` 223 passed / 6 ignored, `update_signature` 1 passed, `tractus-core` 단위 17 + 파리티 11, `tractus-index` 2 passed, `tractus-llm` `mock_http` 6 + `parity_llm` 1, `tractus-onnx` 12 passed).
  - `cargo check --locked -p tractus-core -p tractus-onnx --tests --target x86_64-pc-windows-msvc` 통과, `python3 scripts/check_licenses.py --only cargo` (패키지 `634개`, copyleft `0개`), `bash scripts/check_words.sh` 통과.
  - `.venv/bin/pytest -q tests/test_parity_phase1c.py tests/test_llm_providers.py tests/test_summarize.py tests/test_templates.py tests/test_prompts.py tests/test_llm.py tests/test_enhance.py tests/test_minutes.py tests/test_polish.py` (`202 passed`) 통과.

## 11. 1-D 단계 구현 (검색 · 스트리밍 AI 질문 · 색인 갱신, PR #163 로컬 `KURE-v3` 갱신)

- **질의 규칙 이식 (`crates/tractus-core`):**
  - `store::stamp`와 `ask.rs`(`AskWords`·`AskError`·`ChatTurn`·`parse_request`·`trim_history`·`transcript_sources`·`memo_sources`·`with_neighbours`·`too_long`·`is_recap`·`summary_items`·`evidence`·`build_messages`·`finalize`·`turn_no_evidence`·`done_event`·`save_chat`·`cite_label`)를 순수 Rust로 구현했다(`Cargo.lock` 내 `regex 1`만 추가해 외부 의존성 변화 없음).
- **취소 가능 스트리밍 (`crates/tractus-llm`):**
  - `CancelToken`(`AtomicBool` + `tokio::sync::Notify`)과 `stream_chat_cancellable`(`futures_util::future::select` 사용, `tokio` 기능 확장 없음)을 추가했다.
  - *(PR #163 갱신)* 1-D 단계에 구현했던 `tractus-llm::embed`(Upstage `solar-embedding-2`)는 `PR #163`에서 완전히 제거했다. 대신 `crates/tractus-core::embed`(로컬 모델 규약 `LocalEmbedKind::Kure|Qwen`, `EMBED_DIM=1024`), `crates/tractus-mlx::kure_embed`(macOS `KURE-v3-mlx-8bit` + 기존 `qwen3_embed`), `crates/tractus-onnx::kure_embed`(Windows `KURE-v3-onnx-int8` MatMulNBits)로 macOS·Windows 모두 완전 로컬 스마트 검색을 제공한다.
- **검색·색인 갱신 및 파리티 (`crates/tractus-index`):**
  - 60초 벡터 검색 쿨다운(`vector_off_until`), `Index::sync_cancellable`, `Index::search_with_embedder`, `ask_search.rs`(`search_hits`·`sources_from_hits`·`search_sources`·`recap_sources`·`global_sources`)를 구현하고, `tests/fixtures/parity/phase1d.json` · `crates/tractus-index/tests/parity_phase1d.rs` · `tests/test_parity_phase1d.py`로 Python 동등성을 고정했다.
- **앱 프로세스 내 직결 및 플랫폼 분리 (`app/src-tauri/src/`):**
  - `lib.rs`·`search.rs`·`jobs.rs`·`ask.rs`·`settings.rs`·`deferred.rs`·`i18n.rs`·`en.json`을 연결했다. Upstage 임베딩 모드이거나 로컬 MLX 임베딩 모델(`qwen3-embedding-0.6b-8bit/model.safetensors`)이 설치되지 않은 환경에서는 `mcp_call`(`status`/`search_meetings`)·`ask_start`/`ask_cancel`·`index_refresh`·`delete_meeting` 색인 동기화를 100% 프로세스 내 Rust로 처리하며 Python `tractus mcp` 프로세스를 기동하지 않는다.
  - (Phase 2-C1에서 macOS `"local"` 모드 역시 `tractus-mlx` `LocalMlxCache`를 통해 프로세스 안에서 직접 처리하도록 전환되어, macOS에서는 상주 `tractus mcp`와 `tractus index` 하위 프로세스를 더 이상 띄우지 않는다.)
- **검증 결과 (Step 4 완료 시점):**
  - `cargo test --locked --workspace` 통과 (컴파일 경고 `0개`: `tractus_app_lib` 226 passed / 6 ignored, `update_signature` 1 passed, `tractus-core` 단위 22 + 파리티 11, `tractus-index` 단위 3 + 파리티 1, `tractus-llm` `mock_http` 8 + `parity_llm` 1, `tractus-onnx` 12 passed).
  - `cargo check --locked -p tractus-core -p tractus-onnx --tests --target x86_64-pc-windows-msvc` 통과, `python3 scripts/check_licenses.py --only cargo` (`634개`, copyleft `0개`), `bash scripts/check_words.sh` 통과.
  - `.venv/bin/pytest -q tests/test_parity_phase1d.py tests/test_ask.py tests/test_ask_recap.py tests/test_index.py tests/test_embed_upstage.py tests/test_mcp.py` (`133 passed`) 통과.

## 12. 1-E 단계 구현 (tractus-cli · MCP stdio 서버 · 모델 관리 · doctor 직결)

- **레지스트리·로컬 관리·점검 (`crates/tractus-core`):**
  - `fs_compat.rs`에 비차단 PID 잠금(`try_lock_exclusive_pid`), `pid_alive`, `lock_held`, `disk_free`, `physical_memory`, `same_volume`, `macos_version`/`windows_build`(`#[cfg(unix)]` `libc 0.2`, `#[cfg(windows)]` raw `kernel32`/`ntdll` FFI)를 추가해 Windows 크로스 체크(`x86_64-pc-windows-msvc`)를 유지했다.
  - `models_registry.rs`(Mac 11종·Windows 3종 카탈로그 — PR #163에서 Windows `KURE-v3` 추가, 프리셋, `inspect`, `usable`, 기능 매트릭스, `resolve_models_dir`), `models_ops.rs`(`plan`, `check_disk_space`, `unregistered`, `prune`, `remove`, `move_models`, `register_custom_entry`, `custom_id`, `missing_files`), `doctor.rs`(`DoctorEnv`, `tools_info`, `system_info`, `models_list`, `report`)를 구현했다. 사용자 결정에 따라 `engine_of_config`는 `qwen3` · `whisper`만 지원하며 `sensevoice`는 제외한다.
- **모델 다운로더 및 커스텀 엔진 (`crates/tractus-llm`):**
  - `resolve_all_env`(`provider.rs`): process env > cwd `.env.local`/`.env` > home `.env.local`/`.env` 우선순위로 전체 환경변수를 해석한다.
  - `models_download.rs`(`ModelDownloader`, `DownloadConfig`): 리다이렉트 추적(최대 10회)과 루프백 `.no_proxy()` 분리를 적용해 `HF` 206 이어받기(`.part`), `CancelToken` 중단 및 `.tractus-model.json` 마지막 기록, `URL`(`voices`) SHA-256 검증 및 완성 `.part` 재요청 생략, `tractus-diar` 도우미 실행/중단, `add_custom` API 조회를 구현했고 `tests/mock_models.rs`(4건)로 검증했다.
- **독립 CLI 및 MCP stdio 서버 (`crates/tractus-cli`):**
  - 외부 크레이트 추가 없이 `Cargo.lock` 내 기존 의존성만으로 `tractus` 바이너리(`mcp`, `doctor [--json]`, `models list|download|add|remove|move|prune`)를 구현했다.
  - `mcp.rs`는 stdout 순수 JSON-RPC 2.0과 7개 도구(`status`, `search_meetings`, `list_meetings`, `get_transcript`, `get_summary`, `list_action_items`, `save_summary`) · `stat` mtime/크기 캐시 · `meetings/` 경계 검증 · `save_summary` 추정 화자 라벨(`S1` 등) 제거를 1:1로 제공한다.
  - `tests/cli_and_mcp.rs`(실바이너리 E2E 2건)와 `tests/fixtures/parity/phase1e.json` (`crates/tractus-core/tests/parity_phase1e.rs`, `tests/test_parity_phase1e.py`)로 Python 동등성을 고정했다.
- **앱 직접 호출 (`app/src-tauri/src/`):**
  - `models.rs`의 `models_list`·`doctor`·`models_download`·`models_cancel`·`stop_download`·`models_remove`·`models_add`·`models_move`·`models_prune`을 100% 프로세스 내 Rust 직접 호출로 전환해 `models.rs` 내 `run_tractus` · `spawn_streaming` 호출을 모두(`0건`) 제거했다.
  - `settings.rs::models_dir_resolved`를 `tractus_core::models_registry::resolve_models_dir`에 위임하고(`speaker-diarization` 폴더명 통일), `i18n.rs::model_words()`와 `en.json`을 동기화했다.
- **검증 결과 (1단계 비-ML 코어 전환 완료):**
  - `cargo test --locked --workspace` 통과 (컴파일 경고 `0개`: `tractus_app_lib` 206 passed / 4 ignored, `update_signature` 1 passed, `tractus-cli` `cli_and_mcp` 2 passed, `tractus-core` 단위 28 + 파리티 13, `tractus-index` 단위 3 + 파리티 1, `tractus-llm` `mock_http` 8 + `mock_models` 4 + `parity_llm` 1, `tractus-onnx` 12 passed).
  - `cargo check --locked -p tractus-core -p tractus-onnx --tests --target x86_64-pc-windows-msvc` 통과, `python3 scripts/check_licenses.py --only cargo` (`635개`, copyleft `0개`), `bash scripts/check_words.sh` 통과.
  - `.venv/bin/pytest -q tests/test_parity_phase1e.py tests/test_models.py tests/test_mcp.py` (`96 passed, 2 deselected`) 통과.

## 13. 2-B 단계 구현 (Kaldi fbank · `CAM++` 목소리 프로필 · 앱/CLI 직결)

- **순수 Rust 특징 추출 및 도메인 (`crates/tractus-core`):**
  - `fs_compat::write_atomic_restricted`: 소유자 전용(`0o600`) 원자적 저장으로 기존 `.tmp` 잔여 권한과 무관하게 `voices.json` 권한을 보장한다.
  - `store::{apply_suggestions, forget_person}`: 이름 확정·거절(`dismissed`) 보존, 삭제된 사람(`person_id`)의 제안/거절 정리, `speakers`가 없는 옛 노트 무변경 보존을 1:1 이식했다.
  - `fbank::kaldi_fbank`: `rustfft 6`만 사용해 `kaldi_native_fbank` 설정(`16kHz`, `25ms`/`10ms`, `Povey` 창, `preemphasis 0.97`, DC 제거, `snip_edges=false`, `512` FFT, Kaldi Mel 20~7600Hz 80빈, 전역 평균 차감)을 재현했다.
  - `voices`: 3D-Speaker `CAM++` 상수·SHA-256 검증(`verify_model_file`, `model_present`), `clips`, Hungarian `linear_sum_assignment`, `dismissed` 2위 마진(`MARGIN = 0.08`) 보존 매칭(`match_speakers_with_params`), `voices.json`/`0o600`·`.voices.lock`(`note_lock → profiles_lock` 잠금 순서), `restore_profiles` 롤백, `forget_from_meetings`(`transcript.json` 무관 노트 미잠금 + `.job.json` 제안 정리)를 구현했다.
- **`CAM++` ONNX 추론 (`crates/tractus-onnx`):**
  - `campp.rs`: 순수 Rust ONNX protobuf 메타데이터/단일 입력 계약(`feature_normalize_type="global-mean"`, `normalize_samples="1"`, `sample_rate=16000`, 초기화 가중치 제외 입력 1개) 검증 및 `CamppEmbedder`(`VoiceEmbedder` 구현)를 추가했다.
  - `tests/real_campp.rs`: 로컬 모델(`3dspeaker-campplus-zh-en`) + `onnxruntime 1.32.0` 실추론 대조 테스트를 추가했다.
  - (Phase 2-C1에서 macOS `VoiceEmbedder` 구현을 `crates/tractus-mlx::onnx_mlx::CamppMlxEmbedder`로 교체해 macOS의 `libonnxruntime.dylib` 의존을 제거했다.)
- **네이티브 CLI 및 앱 100% 직결 (`crates/tractus-cli` · `app/src-tauri`):**
  - `crates/tractus-cli`: `tractus voices <list|enroll|forget|match>` 서브커맨드 및 실바이너리 E2E 테스트를 추가했다(`voices list --json` 및 API 응답에 생체 `embedding` 비노출).
  - `app/src-tauri/src/voices.rs`: `voices_list` · `voices_enroll` · `voices_forget`을 100% 프로세스 내 `tractus-core`·`tractus-onnx` 직접 호출로 전환해 `run_tractus`·`spawn_streaming` 호출 `0건`을 달성했고, 앱 내 마지막 잔여 블로킹 헬퍼 `lib.rs::run_tractus`를 제거하고 `en.json`을 동기화했다.
- **검증 결과 (브랜치 `feat/rust-voices-2b`, 미푸시):**
  - 실모델 검증(`real_campp`, macOS `say` 한국어 화자 `Yuna`·`Grandpa`): Rust vs Python `voices.VoiceEmbedder` 코사인 **`0.99999994`–`1.00000012`** (최소 `0.99999994` ≥ `0.9999`), 동일 화자 최소 코사인 `0.9391` > 다른 화자 최대 `0.2740`.
  - 골든 픽스처(`phase2b.json`): `broadband_4800` `fbank` 최대 오차 `< 1e-4` 및 전 케이스 평균 오차 `< 1e-4`, `clips`·`match`·`store`·`profiles` 100% 일치.
  - `cargo test --locked --workspace` 통과 (컴파일 경고 `0개`: `tractus_app_lib` 205 passed / 4 ignored, `update_signature` 1, `tractus-cli` 3, `tractus-core` 단위 33 + 파리티 15, `tractus-index` 단위 3 + 파리티 1, `tractus-llm` `mock_http` 8 + `mock_models` 4 + `parity_llm` 1, `tractus-onnx` 13 / 1 ignored).
  - `cargo check --locked -p tractus-core -p tractus-onnx --tests --target x86_64-pc-windows-msvc` 통과, `python3 scripts/check_licenses.py --only cargo` (`635개`, copyleft `0개`), `bash scripts/check_words.sh` 통과, `.venv/bin/pytest -q tests/test_parity_phase2b.py tests/test_voices.py` (`21 passed, 1 deselected`) 및 픽스처 재생성 diff `0건` 확인.

## 14. 2-C1 단계 구현 (`crates/tractus-mlx` · `dlopen` `mlx-c 0.8.0` · VAD · Qwen3-Embedding · `CAM++` ONNX-on-MLX)

- **`crates/tractus-mlx` (`dlopen` FFI 런타임, `Cargo.lock` 외부 크레이트 추가 `0개`):**
  - `mlx.rs`: Apple 공식 `mlx-c 0.8.0` (`libmlxc.dylib`)을 `libc::dlopen`/`dlsym`으로 지연 로드해(`TRACTUS_MLXC_LIB` → 앱 번들 `Resources/lib/` → 실행 파일 옆 `lib/` → Homebrew/usr/local → system) 빌드 스크립트·링크 플래그·하드코딩 rpath 없이 동작하며, 비-macOS(`x86_64-pc-windows-msvc`)에서는 C 빌드 없는 스텁으로 컴파일된다. 오류 콜백(`mlx_set_error_handler`)을 스레드 로컬로 받아 `MlxError::Runtime`으로 반환하며, `is_available()`은 `libmlxc.dylib` 로드와 Metal GPU 스트림 초기화를 함께 확인한다.
  - `silero_vad.rs`: `silero-vad-v6`(`vad_16k.*` 14텐서, `_reflect_pad_right(64)`, `stft_conv`, 4-Conv1d, `LSTM`, `final_conv`)을 추론하고 `tractus_core::vad::{timestamps, merge}`로 발화 구간·청크를 계산한다.
  - `qwen3_embed.rs`: `Qwen3-Embedding-0.6B-8bit`(affine 8bit `group_size=64`, 오른쪽 `eos=151643` 패딩, 인과 SDPA, 마지막 EOS 토큰 풀링, L2 정규화, Python `embed.py`와 동일한 `MODEL_ID`·`DIM=1024`)와 지연 로더 `LazyMlxEmbedder`를 구현했다.
  - `onnx_mlx.rs`: `tractus_index` 비의존 순수 Rust ONNX protobuf 로더·26연산 실행기(`Shape`/`Gather`/`Reshape`/`Slice`/`Equal`/`Where` 등은 `HostTensor`, `Conv`/`BatchNormalization`/`AveragePool` `ceil_mode` 등은 `mlx-c`)와 `CamppMlxEmbedder`(`tractus_core::voices::VoiceEmbedder` 구현)를 추가했다.
- **macOS CLI 및 앱 직접 연결 (`crates/tractus-cli` · `app/src-tauri`):**
  - `crates/tractus-cli`: `tractus voices`는 macOS에서 `CamppMlxEmbedder`를 사용해 `libonnxruntime.dylib` 없이 동작하고, `tractus mcp`·`tractus index [--rebuild]`는 `CliMlxEmbedder`로 로컬 MLX 벡터 검색·색인을 지원한다.
  - `app/src-tauri`: `voices.rs`를 macOS에서 `CamppMlxEmbedder`로 전환하고, `search.rs`에 `LocalMlxCache`(프로바이더 변경·모델 삭제 시 즉시 `clear()` 해제)와 `ask_indexed_sources`를 추가해 `lib.rs`(`setup` 예열·`mcp_call`)·`jobs.rs`(`ask_start`·`index_refresh`)에서 macOS의 상주 Python `tractus mcp` 및 `tractus index` 하위 프로세스 호출을 완전히 제거했다(로컬 `status` 조회는 가중치를 적재하지 않고 `LOCAL_EMBED_MODEL_ID`만 확인). 함께 pre-existing `models.rs` 테스트의 macOS 수용 소켓 `O_NONBLOCK` 상속 경쟁을 `st.set_nonblocking(false)`로 바로잡았다.
- **검증 결과 (브랜치 `feat/rust-mlx-2c1`, 미푸시):**
  - 실모델 대조(`real_mlx`, `BypassSandbox`):
    - `Silero VAD v6`(313창, 10.00초 음성, `1.41s`): Python 대비 프레임 확률 최대 오차 `3.755e-6`, 발화 구간 및 청크 경계 차이 `0`표본, 종료 후 active memory `0B`.
    - `Qwen3-Embedding-0.6B-8bit`(문서 4건+질의 2건, `1.44s`): Python 대비 6벡터 코사인 **`0.99998665`–`0.99999779`**, 모델 적재 `633,110,528B`(피크 `840,679,808B`) → 해제/`clear_cache()` 후 active memory **`0B`**(누수 0바이트).
    - `CAM++ ONNX-on-MLX`(`Yuna`·`Grandpa` 4클립): Python `voices` 대비 코사인 **`0.99999988`–`1.00000024`**, 동일 화자 `0.9391` > 타 화자 `0.2740`, 해제 후 active memory `0B`.
  - 워크스페이스 전체 테스트(`cargo test --locked --workspace`): 컴파일 경고 `0개` 통과 (`tractus_app_lib` 205 passed / 4 ignored, `update_signature` 1, `tractus-cli` 4, `tractus-core` 단위 33 + 파리티 15, `tractus-index` 단위 3 + 파리티 1, `tractus-llm` `mock_http` 8 + `mock_models` 4 + `parity_llm` 1, `tractus-mlx` 단위 8 / `real_mlx` 3 ignored, `tractus-onnx` 13 / 1 ignored).
  - `cargo check --locked -p tractus-core -p tractus-onnx -p tractus-mlx --tests --target x86_64-pc-windows-msvc` 통과, `python3 scripts/check_licenses.py --only cargo` (`636개`, copyleft `0개`), `bash scripts/check_words.sh` 통과, `Cargo.lock` 외부 크레이트 추가 `0개`.

## 16. 2-C3 단계 구현 (`tractus-core` `diarize`·`FluidDiarizer` & `tractus-mlx` `Nemotron-3-Diarization`, 브랜치 `feat/rust-mlx-2c3`)

- **화자 분리 후처리 · 청크 분할 · `FluidDiarizer` · NeMo STFT (`crates/tractus-core`, `2625b13`)**:
  - `mel.rs`: `build_slaney_mel_filters` 공용화 위에 `nemo_hann_window`(대칭 Hann), `nemo_slaney_fb`(Slaney 0..8kHz), `nemo_stft_power`(`preemphasis=0.97`, `pos==0`/`total_samples` 경계 및 `sample_offset` 접미 오프셋 동등성 보존, `n_fft==512` `OnceLock` FFT 캐시)를 추가했다.
  - `live.rs`: `encode_mono_wav_i16`를 추출해 `encode_wav_48k_i16`와 `diarize::encode_wav_16k_i16`가 공유하도록 정리했다.
  - `diarize.rs`: `Turn`, `DiarizationInfo`, `LabeledChunk`, `DiarizerBackend`, `fill_runs`, `tidy_runs`, `smooth`(11프레임 이진 중앙값 다수결 창 + `max_speakers` 재할당), `split_chunks`(화자 경계 중간점 분할 + 1초 미만 병합), `resolve_fluid_bin`, `parse_fluid_events`/`parse_fluid_turns`, `FluidDiarizer`(`TempDirGuard` WAV 자동 정리 + 타임아웃 시 kill/reap + JSON Lines 계약)를 이식했다.
- **`Nemotron-3-Diarization` MLX · AOSC · 실시간 화자 추적 (`crates/tractus-mlx`, `ada84f2`)**:
  - `mlx.rs`: 새 `dlsym` 심볼 없이 기존 `mlx_array_new_data(..., MlxDtype::Bool)`로 동작하는 `MlxArray::from_bool` 및 비-macOS 스텁을 추가했다.
  - `nemotron.rs`: `NemotronConfig`(오프라인/3종 지연 프리셋 및 설정 검증), `MelPreprocessor`(체크포인트 `preprocessor.fb`/`window` 사용, 없으면 `nemo_*` 폴백), `FeatureStacking`, `NemotronAttention`(RoPE `traditional=false` + `Bool` 패딩 마스크 `sdpa_masked`), `SpeakerModules`(`subpixel_upsample` `Conv1d`), `aosc_select_indices`/`compress_spkcache_aosc`(`Sortformer._compress_spkcache_aosc` AOSC 압축 및 `learnable_sil_emb` 대치), `NemotronDiarizerMlx`, `NemotronSpeakerTrack`(`Low` 프리셋 + `SpeakerTrackBuffer`)를 구현했다.
  - GPU 합성 테스트의 `cfg(target_os = "macos")` 격리 및 `load_safetensors_dir` CPU 스트림 지정으로 Windows 크로스 체크와 메모리 해제를 맞췄다.
- **검증 결과**:
  - `cargo test --locked -p tractus-mlx --test real_diarize_mlx -- --ignored --nocapture`: 4 passed, 0 failed (`Nemotron Offline` 30.44s 3,043프레임 `load=0.05s`·`run=0.79s`·`mean_diff=0.000173`·`max_diff=0.014600`·4/4 턴 `0.00s` 일치·해제 후 `0B`; `Nemotron Low+AOSC` 76.10s 7,609프레임 `mean_diff=0.000280`·`max_diff=0.039818`·10/10 턴 `0.00s` 일치·해제 후 `0B`; `Live+Nemotron E2E` `Final` `speaker=Some("S1")`·`asr_rtf=0.239`·해제 후 `0B`; `fluid_real_helper_contract_on_broken_models` 종료 코드 1 + 모델 무변경 통과).
  - `cargo test --locked -p tractus-mlx --test real_asr_mlx -- --ignored --nocapture`: 4 passed, 0 failed (`whisper_real_if_installed` 미설치 건너뛰기, `0B` 누수).
  - `cargo test --locked -p tractus-mlx --test real_mlx -- --ignored --nocapture`: 3 passed, 0 failed (`0B` 누수).
  - `cargo test --locked --workspace`: 컴파일 경고 `0개` 통과 (`tractus_app_lib` 205 passed / 4 ignored, `update_signature` 1, `tractus-cli` 4, `tractus-core` 단위 50 + 파리티 15 = 65, `tractus-index` 단위 3 + 파리티 1 = 4, `tractus-llm` `mock_http` 8 + `mock_models` 4 + `parity_llm` 1 = 13, `tractus-mlx` 단위 21 / `real_asr_mlx` 4 ignored / `real_diarize_mlx` 4 ignored / `real_mlx` 3 ignored, `tractus-onnx` 12 / `real_campp` 1 ignored).
  - `cargo check --locked -p tractus-core -p tractus-onnx -p tractus-mlx --tests --target x86_64-pc-windows-msvc` 경고 `0개` 통과, `python3 scripts/check_licenses.py --only cargo` (`636개`, copyleft `0개`), `bash scripts/check_words.sh` 통과, `Cargo.lock` 외부 크레이트 추가 `0개`.

## 15. 2-C2 단계 구현 (`tractus-core` `mel`·`align`·`live` & `tractus-mlx` ASR·강제 정렬·`Whisper`, 브랜치 `feat/rust-mlx-2c2`)

- **공용 오디오 전처리·강제 정렬·실시간 엔진 (`crates/tractus-core`, `e09dac9`)**:
  - `mel.rs`: `tractus-onnx`에 있던 Slaney log-mel을 `tractus-core`로 승격하고 `log_mel_n` (`n_mels = 128 | 80`), `log_mel`, `log_mel_whisper`, `pad_or_trim_mel_frames`로 일반화했다(`tractus-onnx/src/mel.rs`는 `pub use tractus_core::mel::*;`로 축소).
  - `align.rs`: Python `align.py` 및 `mlx-audio` `ForceAlignProcessor`와 동일한 `is_kept_char`, `clean_token`, `tokenize`, DP LIS 기반 `fix_timestamp`, `postprocess_aligned_words`, `to_absolute_words`, `WordAligner`, `align_segments`를 구현했다.
  - `live.rs`: 48kHz WAV tail(`data_offset`, `WavTail`), `Mixer`, 97-tap Hamming windowed-sinc 48k→16k `Resampler`, `Segmenter`, `SpeakerTracker`/`SpeakerTrackBuffer`, `Live`, `LiveMessages`, `find_tracks`, `encode_wav_48k_i16`을 이식했다.
- **MLX ASR·강제 정렬·`Whisper` 백엔드 (`crates/tractus-mlx`, `8d00732`)**:
  - `mlx.rs`: macOS `dlopen` `mlx-c 0.8.0` 바인딩과 비-macOS C 빌드 없는 스텁을 확장했다(`mlx_erf`, `gelu`, `mlx_exp`, `mlx_log`, `mlx_sin`, `mlx_cos`, `mlx_argmax_axis`, `mlx_softmax_axis`, `mlx_logsumexp_axis`, `mlx_full`, `arange`, `mlx_slice_update`, `mlx_fast_layer_norm`, `sdpa_masked`, `load_safetensors_dir`, `to_vec_i32`, `item_i32`).
  - `qwen3_tokenizer.rs`: `tokenizer.json` 직접 로드와 함께, `qwen3-forcedaligner-0.6b-8bit`처럼 `tokenizer.json`이 없는 모델을 위해 `vocab.json` + `merges.txt` + `tokenizer_config.json`에서 Hugging Face BPE JSON을 합성한다.
  - `qwen3_common.rs`: `LinearLayer`(양자화 zero-point `.biases`와 가산 `.bias` 구분), `EmbeddingLayer`, `KvCache`(`slice_update`, `step=256`), `AudioEncoder`, `Qwen3TextModel`, `merge_audio_embeds`, `Rng`, `sample_next_token`을 구현했다.
    - `AudioEncoder` 정밀도 승격: `mlx-audio`의 `WhisperFeatureExtractor`가 `Float32` mel을 전달해 `BF16` `audio_tower` 가중치가 `Float32`로 승격되는 동작을 재현하도록 입력·사인 위치 임베딩·마스크·스케일을 `Float32`로 유지했다(`BF16` 다운캐스트 시 근소 차이 구간에서 단어 경계가 밀리는 오차 제거).
    - `feat_extract_output_len`: 100의 배수 길이에서 Python `(-1) // 2 == -1`과 일치하도록 부호 있는 `isize::div_euclid(2)`를 사용한다(`100 → 13`).
  - `qwen3_asr.rs`·`forced_aligner.rs`: `Qwen3AsrMlx`(청크 프리필 + KV 캐시 디코드 + `AsrBackend`)와 `ForcedAlignerMlx`(5000 클래스 `lm_head` + `WordAligner`)를 구현했다.
  - `whisper.rs`·`asr.rs`: `WhisperMlx`(MLX/HF 설정 및 가중치 정규화, `WhisperEncoder`, KV/Cross-KV 캐시 `WhisperDecoder`, `SuppressBlank`/`SuppressTokens`/`ApplyTimestampRules`, 순수 Rust LZ77 `compression_ratio`, 온도 폴백, `AsrBackend`), `MlxAsrBackend`, `detect_engine_family`(`qwen3` + `whisper` 전용, `sensevoice` 거부), `load_transcriber`를 구현했다.
- **검증 결과**:
  - `cargo test --locked -p tractus-mlx --test real_asr_mlx -- --ignored --nocapture`: 4 passed, 0 failed (`qwen3-asr-1.7b-ko-8bit` auto/고정 한국어 Python `tractus.asr.Transcriber` 대비 문자 완전 일치, `load=0.80s`·`auto=1.62s`·`ko=0.99s`·`peak=3,199,894,932B`·해제 후 `0B`; `qwen3-forcedaligner-0.6b-8bit` `elapsed=0.244s` 골든 토큰 및 7/7 단어 `0.000s` 오차 완전 일치·해제 후 `0B`; `SileroVadMlx`+`Qwen3AsrMlx`+`Live` 실시간 스트리밍 E2E `Final` 수신 & `asr_rtf=0.908` & 해제 후 `0B`; `whisper_real_if_installed`는 로컬 `buzzasr-korean-mlx-8bit` 미설치로 안내 후 건너뛰기 통과).
  - `cargo test --locked -p tractus-mlx --test real_mlx -- --ignored --nocapture`: 3 passed, 0 failed (`Silero VAD` 최대 오차 `3.755093e-6`, `Qwen3-Embedding` `0.99998665`–`0.99999779` & 해제 후 `0B`, `CAM++` `0.99999988`–`1.00000024`).
  - `cargo test --locked --workspace`: 컴파일 경고 `0개` 통과 (`tractus_app_lib` 205 passed / 4 ignored, `update_signature` 1, `tractus-cli` 4, `tractus-core` 단위 45 + 파리티 15, `tractus-index` 단위 3 + 파리티 1, `tractus-llm` `mock_http` 8 + `mock_models` 4 + `parity_llm` 1, `tractus-mlx` 단위 18 / `real_asr_mlx` 4 ignored / `real_mlx` 3 ignored, `tractus-onnx` 12 / `real_campp` 1 ignored).
  - `cargo check --locked -p tractus-core -p tractus-onnx -p tractus-mlx --tests --target x86_64-pc-windows-msvc` 통과, `python3 scripts/check_licenses.py --only cargo` (`636개`, copyleft `0개`), `bash scripts/check_words.sh` 통과, `Cargo.lock` 외부 크레이트 추가 `0개`.

## 16. 2-C3 단계 구현 (`tractus-core` `diarize`·`FluidDiarizer` & `tractus-mlx` `Nemotron-3-Diarization`, 브랜치 `feat/rust-mlx-2c3`)

- **화자 분리 후처리 · 청크 분할 · `FluidDiarizer` · NeMo STFT (`crates/tractus-core`, `2625b13`)**:
  - `mel.rs`: `build_slaney_mel_filters` 공용화 위에 `nemo_hann_window`(대칭 Hann), `nemo_slaney_fb`(Slaney 0..8kHz), `nemo_stft_power`(`preemphasis=0.97`, `pos==0`/`total_samples` 경계 및 `sample_offset` 접미 오프셋 동등성 보존, `n_fft==512` `OnceLock` FFT 캐시)를 추가했다.
  - `live.rs`: `encode_mono_wav_i16`를 추출해 `encode_wav_48k_i16`와 `diarize::encode_wav_16k_i16`가 공유하도록 정리했다.
  - `diarize.rs`: `Turn`, `DiarizationInfo`, `LabeledChunk`, `DiarizerBackend`, `fill_runs`, `tidy_runs`, `smooth`(11프레임 이진 중앙값 다수결 창 + `max_speakers` 재할당), `split_chunks`(화자 경계 중간점 분할 + 1초 미만 병합), `resolve_fluid_bin`, `parse_fluid_events`/`parse_fluid_turns`, `FluidDiarizer`(`TempDirGuard` WAV 자동 정리 + 타임아웃 시 kill/reap + JSON Lines 계약)를 이식했다.
- **`Nemotron-3-Diarization` MLX · AOSC · 실시간 화자 추적 (`crates/tractus-mlx`, `ada84f2`)**:
  - `mlx.rs`: 새 `dlsym` 심볼 없이 기존 `mlx_array_new_data(..., MlxDtype::Bool)`로 동작하는 `MlxArray::from_bool` 및 비-macOS 스텁을 추가했다.
  - `nemotron.rs`: `NemotronConfig`(오프라인/3종 지연 프리셋 및 설정 검증), `MelPreprocessor`(체크포인트 `preprocessor.fb`/`window` 사용, 없으면 `nemo_*` 폴백), `FeatureStacking`, `NemotronAttention`(RoPE `traditional=false` + `Bool` 패딩 마스크 `sdpa_masked`), `SpeakerModules`(`subpixel_upsample` `Conv1d`), `aosc_select_indices`/`compress_spkcache_aosc`(`Sortformer._compress_spkcache_aosc` AOSC 압축 및 `learnable_sil_emb` 대치), `NemotronDiarizerMlx`, `NemotronSpeakerTrack`(`Low` 프리셋 + `SpeakerTrackBuffer`)를 구현했다.
  - GPU 합성 테스트의 `cfg(target_os = "macos")` 격리 및 `load_safetensors_dir` CPU 스트림 지정으로 Windows 크로스 체크와 메모리 해제를 맞췄다.
- **검증 결과**:
  - `cargo test --locked -p tractus-mlx --test real_diarize_mlx -- --ignored --nocapture`: 4 passed, 0 failed (`Nemotron Offline` 30.44s 3,043프레임 `load=0.05s`·`run=0.79s`·`mean_diff=0.000173`·`max_diff=0.014600`·4/4 턴 `0.00s` 일치·해제 후 `0B`; `Nemotron Low+AOSC` 76.10s 7,609프레임 `mean_diff=0.000280`·`max_diff=0.039818`·10/10 턴 `0.00s` 일치·해제 후 `0B`; `Live+Nemotron E2E` `Final` `speaker=Some("S1")`·`asr_rtf=0.239`·해제 후 `0B`; `fluid_real_helper_contract_on_broken_models` 종료 코드 1 + 모델 무변경 통과).
  - `cargo test --locked -p tractus-mlx --test real_asr_mlx -- --ignored --nocapture`: 4 passed, 0 failed (`whisper_real_if_installed` 미설치 건너뛰기, `0B` 누수).
  - `cargo test --locked -p tractus-mlx --test real_mlx -- --ignored --nocapture`: 3 passed, 0 failed (`0B` 누수).
  - `cargo test --locked --workspace`: 컴파일 경고 `0개` 통과 (`tractus_app_lib` 205 passed / 4 ignored, `update_signature` 1, `tractus-cli` 4, `tractus-core` 단위 50 + 파리티 15 = 65, `tractus-index` 단위 3 + 파리티 1 = 4, `tractus-llm` `mock_http` 8 + `mock_models` 4 + `parity_llm` 1 = 13, `tractus-mlx` 단위 21 / `real_asr_mlx` 4 ignored / `real_diarize_mlx` 4 ignored / `real_mlx` 3 ignored, `tractus-onnx` 12 / `real_campp` 1 ignored).
  - `cargo check --locked -p tractus-core -p tractus-onnx -p tractus-mlx --tests --target x86_64-pc-windows-msvc` 경고 `0개` 통과, `python3 scripts/check_licenses.py --only cargo` (`636개`, copyleft `0개`), `bash scripts/check_words.sh` 통과, `Cargo.lock` 외부 크레이트 추가 `0개`.

## 17. 2-D 단계 구현 (`tractus-core::store::Job` · `tractus-cli` 종단 · Python 없는 macOS/Windows 번들, 브랜치 `feat/rust-bundle-2d`)

- **`Job` 저장소 API 및 번들 동적 라이브러리 탐색 보강 (`55199fc`)**:
  - `crates/tractus-core/src/models_registry.rs`: `is_onnx_repo(repo)` 추가.
  - `crates/tractus-core/src/store.rs`: `JobChunk` (`[s, e]` 레거시 2튜플·3튜플 모두 역직렬화), `Job`(`save`/`load`/`append`/`done`, 잘린 `.chunks.jsonl` 줄 복구용 선행 개행 쓰기 + `sync_data`), `find_job`(`new`/`--append-to`/`--into` 구분 및 완료 노트 stale 작업 청소), `find_transcribed`, `build_transcript`, `write_transcript`, `runtime_of`(`onnxruntime` | `mlx-audio`), 시간 헬퍼(`now_iso`·`today_date`·`now_hhmm`)와 단위 테스트 3건 추가.
  - `crates/tractus-mlx/src/mlx.rs`: `candidate_paths()`에 `exe_dir/../lib/libmlxc.dylib`(`Contents/Resources/runtime/bin/tractus`)와 `Resources/runtime/lib/libmlxc.dylib` 탐색 추가.
  - `crates/tractus-onnx/src/runtime.rs`: Windows `platform_candidates()`에 `lib/onnxruntime.dll`, `../lib/onnxruntime.dll` 추가.
- **순수 Rust `tractus-cli` 전 명령 종단 구현 (`429c1c5`)**:
  - `crates/tractus-cli/src/main.rs`: `bundled_tool`/`bundled_ffmpeg`가 `Contents/Resources/runtime/bin/tractus` 및 Windows `runtime/tractus.exe` 레이아웃에서 `../../bin/`·`../bin/` 도구를 찾도록 수정하고 `transcribe`, `align`, `live`, `recording`, `notes`, `note`, `engines` 연결.
  - `crates/tractus-cli/src/cli_notes.rs`: `notes list [--json]`(`organize::list_notes`), `note <new|sample|save|title>`(`notes::create_memo` + 키워드 색인 동기화) 구현.
  - `crates/tractus-cli/src/cli_transcribe.rs`: macOS(`tractus-mlx`)와 비-macOS(`tractus-onnx`) 플랫폼 백엔드 추상화를 통해 `transcribe`(파일·`--recording`·`--into`·`--append-to`, `.job.json` 이어하기, `--engine`/`--track`/`--model`, glossary/event/note_terms 핫워드, VAD, Nemotron+Fluid 화자 분리, CAM++ 목소리 제안, `ForcedAlignerMlx` 정렬, Ctrl+C 종료 코드 130 이어하기 보존), `align`, `live`(16GB 메모리 점검·`Mixer`+`Live` 스트리밍·stdin `stop` 종료), `recording finish`, `engines [--json]` 구현.
- **앱 코어 경로 전환 및 Python 없는 macOS·Windows 배포 파이프라인 (`12e88ae`)**:
  - `app/src-tauri/src/paths.rs` & `app/src-tauri/src/settings.rs`: `TRACTUS` 경로를 macOS `runtime/bin/tractus`(`repo: app/src-tauri/target/release/tractus`)·Windows `runtime/tractus.exe` 직접 실행으로 전환(`core_args`는 레거시 `python.exe`에만 `-m tractus.cli` 유지), `tractus_cwd()`가 Cargo `target/{release,debug}` 저장소 루트도 인식하도록 보강.
  - `scripts/build_app_bundle.sh`: Python/uv 번들 단계를 제거하고 `cargo build --release --locked -p tractus-cli` + Homebrew `libmlxc.dylib`·`libmlx.dylib`·`mlx.metallib` 복사로 교체(`--allow-host-minos` 옵션 추가, `install_name_tool -id`/`-change @loader_path/libmlx.dylib`, `otool -L` 외부 경로 0건·Python 파일 0개 검사).
  - `scripts/build_windows_bundle.sh`: python-build-standalone/uv 대신 `runtime/tractus.exe` + 고정 ORT wheel(`onnxruntime-1.32.0-cp312-cp312-win_amd64.whl` SHA-256 `efe7456952c243a05a53d5b8732953625144642c2f3989094277f6217f0c0c40`)에서 추출한 `onnxruntime.dll`만으로 패키징.
  - `.github/workflows/{bundle-smoke,windows-bundle}.yml`: Python 파일 0개·순수 Rust 바이너리 기준 스모크 검증으로 갱신.
- **실측 번들 크기 및 검증 결과**:
  - **macOS 실측 (`build_app_bundle.sh` + `make_dmg.sh`)**: `Tractus.app` **211M**(`215,912KB`, 기존 469MB 대비 `-55%`), `Contents/Resources/runtime/` **178M**(`181,764KB`: `runtime/lib/` **163M** [`libmlxc.dylib` `872K`, `libmlx.dylib` `15M`, `mlx.metallib` `147M`] + `runtime/bin/tractus` **15M**), `tractus-rec` **452K**, `Tractus-0.6.5-20261204-arm64.dmg` **70M**(`71,540KB`). Python·`.py`·`.pyc` 파일 **0개**, `otool -L` 외부 동적 라이브러리 **0개**, `codesign --verify --deep --strict` 통과.
  - **저장소 밖 `/tmp` `env -i` 스모크**: `doctor --json`(번들 `tractus-rec` 탐지), `note new` → `notes list --json`, 그리고 번들 `runtime/lib/`의 `libmlxc.dylib`·`@loader_path/libmlx.dylib`·`mlx.metallib`만으로 실제 Metal GPU `transcribe`(WAV 디코딩 → Silero VAD → Qwen3-ASR 1.7B → 색인 `done`) 성공.
  - **테스트·점검**: `cargo test --locked -p tractus-cli` **6 passed**, `cargo test --locked -p tractus-cli --test real_cli_e2e -- --ignored --nocapture` **1 passed**(22.20s, 실모델 전사 `안녕하세요, 오늘 회의 안건은 배포 일정 확인입니다.` · `align` · `recording finish` → `--into`), `cargo test --locked --workspace` 경고 **0개**(`tractus_app_lib` 205/4 ignored, `update_signature` 1, `tractus-cli` 6/1 ignored, `tractus-core` 68, `tractus-index` 4, `tractus-llm` 13, `tractus-mlx` 21/11 ignored, `tractus-onnx` 12/1 ignored), `cargo check --locked -p tractus-core -p tractus-onnx -p tractus-mlx --tests --target x86_64-pc-windows-msvc` 경고 **0개**, `.venv/bin/pytest tests/test_bundle_scripts.py` **3 passed**, Cargo **636개** copyleft **0개**, `Cargo.lock` 변경 **0줄**, `check_words.sh` 통과.

## 18. PR 준비 마감 (레거시 번들 스크립트 정리 & 나머지 Rust CLI 서브커맨드 완성, 브랜치 `feat/rust-pr-ready`)
- **레거시 Python 번들 스크립트 정리 (`4e7181e`)**:
  - `scripts/bundle_slim.py` · `scripts/bundle_modules.txt` · `scripts/bundle_trace.py` · `tests/test_bundle_slim.py` 삭제.
  - `Brewfile`의 `uv`를 `mlx` · `mlx-c`로 교체하고, `scripts/bootstrap.sh` · `scripts/install.sh`(순수 `cargo build --release --locked -p tractus-cli`) · `scripts/release.sh`(`--allow-host-minos`)를 순수 Rust 배포 체계로 전환(`--check` 종료 코드 `0`).
- **전체 Rust CLI 서브커맨드 1:1 완성 (`e35c5c8`, `6a764d5`)**:
  - `crates/tractus-cli/src/cli_notes.rs` 확장: `note meta`, `folders <list|create|rename|move|delete>`, `marks <노트> save`.
  - `crates/tractus-cli/src/cli_edit.rs`: `glossary <list|add|remove|rename>`(`--` 분리 지원), `speakers <list|rename|set|merge|dismiss>`, `render [<노트>|--all]`, `segments <노트> edit`, `export`, `obsidian`.
  - `crates/tractus-cli/src/cli_ai.rs`: `search`(하이브리드 검색·필터·`--json`), `llm <test|models>`, `templates <list|save|delete>`, `summaries <노트> <list|delete>`, `minutes <노트> <show|save>`, `summarize`(기본·유형·`--custom`·`enhanced`·`minutes`), `ask`(단일/전체·스트리밍·`--save`), `polish <run|show|accept|reject>`.
  - `crates/tractus-cli/src/main.rs`의 `print_help()`와 라우터에 전 서브커맨드 연결(코어 크레이트 수정·`Cargo.lock` 변경 없음).
- **테스트·점검**: `cargo test --locked -p tractus-cli --test cli_and_mcp` **10 passed**, `cargo test --locked --workspace` 경고 **0개**(**334 passed, 0 failed, 17 ignored**: `tractus_app_lib` 205/4 ignored, `update_signature` 1, `tractus-cli` 10/1 ignored, `tractus-core` 68, `tractus-index` 4, `tractus-llm` 13, `tractus-mlx` 21/11 ignored, `tractus-onnx` 12/1 ignored), `cargo check --locked -p tractus-core -p tractus-onnx -p tractus-mlx --tests --target x86_64-pc-windows-msvc` 경고 **0개**, `.venv/bin/pytest tests/test_bundle_scripts.py tests/test_update_sh.py tests/test_releases_page.py` **17 passed**(13.90s), Cargo **636개** copyleft **0개**, `Cargo.lock` 변경 **0줄**, `check_words.sh` 통과.
