# CLI 빠른 참조

데스크톱 앱 없이 터미널에서도 `tractus` 단일 네이티브 바이너리로 변환, 요약, 질문, 검색, 내보내기를 실행할 수 있습니다. 노트는 `meeting_id` 앞부분만 입력해도 찾습니다(아래 `01K6X3`). 전체 옵션은 `tractus --help` 또는 `tractus <명령> --help`로 확인합니다.

- 설치된 앱 번들 경로: macOS `/Applications/Tractus.app/Contents/Resources/runtime/bin/tractus`, Windows `%LOCALAPPDATA%\Tractus\runtime\tractus.exe`
- 소스 빌드 경로: `app/src-tauri/target/release/tractus` (Windows는 `tractus.exe`)

```bash
tractus transcribe 주간회의.m4a --title "3분기 예산 회의" -t 김철수 -t "Project Atlas"
tractus transcribe 회의.m4a --append-to 01K6X3       # 글만 있는 노트에 녹음 추가
tractus recording finish ~/Tractus/recordings/01K…   # 녹음만 저장 ("변환 전" 노트)
tractus transcribe --into 01K6X3                     # 변환 전 노트를 그 자리에서 텍스트로 변환
tractus doctor                                       # 시스템·도구·모델·기능 점검 (--json)
tractus models list                                  # 모델 설치 상태 (download · remove · prune)
tractus summarize 01K6X3                             # 회의록 요약
tractus summarize 01K6X3 --template brief            # todo | lecture | interview | ideas, templates list로 확인
echo "GPU 서버 구매는 어떻게 하기로 했어?" | tractus ask --meeting 01K6X3
tractus search "GPU 서버 구매" --from 2026-07-01 --to 2026-09-30
tractus export 01K6X3 --format docx --out 주간회의.docx   # txt | md | srt | vtt | csv | docx | bundle
tractus obsidian 01K6X3 --vault ~/Documents/MyVault [--audio] [--force]   # 볼트/Tractus/ 아래 Markdown 저장
tractus note new --title "장보기"                    # 메모 노트 (save · title · meta)
tractus render --all                                 # transcript.md·vtt 재생성
```

<details>
<summary><b>더 보기: 변환 옵션, 참석자, 목소리, 임베딩, 정리 명령</b></summary>

| `transcribe` 옵션 | 설명 |
| --- | --- |
| `--track standard\|lite` | 생략하면 메모리·플랫폼 기준 권장 엔진 사용 (`lite`는 macOS 전용 0.6B) |
| `--language auto\|ko\|en` | 기본 `auto`. `ko`로 고정하면 영어 발화를 한국어로 번역할 수 있어 권장하지 않음 |
| `-t`, `--term` | 이 노트의 사전 용어(참석자 이름, 제품명). 여러 번 지정 가능 |
| `--recording <폴더>` | 녹음 프로그램(`tractus-rec`) 폴더 변환 (`--keep-tracks`면 원본 트랙 보관) |
| `--into <노트>` | `tractus recording finish`로 저장한 "변환 전" 노트를 제자리에서 변환 |
| `--no-diarize`, `--max-speakers N` | 참석자 구분 끄기 또는 최대 인원 제한 (macOS) |
| `--diarizer auto\|nemotron\|fluid` | 기본 `auto`: Nemotron으로 구분하고 8명을 채우면 `tractus-diar`로 재실행 (macOS) |
| `--no-align` | 단어 싱크 생략 (나중에 `tractus align <노트>`로 실행 가능, macOS) |

```bash
tractus speakers 01K6X3 list                         # rename S1 "김민수" | set s0012 S2 | merge S3 S1 | dismiss S2
tractus voices enroll 01K6X3 S1 --name "홍길동" --consent   # 목소리 등록 (list · match · forget, macOS)
echo '{"edits":[{"id":"s0012","text":"새 문장"}]}' | tractus segments 01K6X3 edit
tractus glossary add 쿠버네티스 "Project Atlas"        # 사전 추가: ~/Tractus/glossary.md
echo '{"favorite": true, "tags": ["회의", "Q3"]}' | tractus note meta 01K6X3
tractus folders create --name 업무                   # list | rename | move | delete
tractus notes list --tag Q3 --sort title --order asc --json
tractus search 예산 --tag Q3 --folder 업무
TRACTUS_EMBED=kure tractus index                     # 로컬 KURE-v3(기본) | qwen(macOS 선택) 벡터 재색인 (--rebuild 처음부터)
echo '{"prompt": "결정은 번호를 붙여 정리해줘", "save_as": "결정"}' | tractus summarize 01K6X3 --custom
tractus live --recording ~/Tractus/recordings/01K… --progress-json   # 녹음 중 실시간 미리보기 (macOS, 비저장)
```

- **이어하기:** 변환 도중 중단되어도 같은 `transcribe` 명령을 다시 실행하면 완료된 청크 다음부터 이어서 처리합니다.
- **목소리 등록:** `--consent`가 필수이며, 등록된 목소리 벡터는 `$TRACTUS_HOME/voices.json`(POSIX `0600`)에만 저장하고 외부로 보내지 않습니다.
- **스마트 검색 임베딩:** `TRACTUS_EMBED`는 `kure`(기본, macOS·Windows)와 `qwen`(macOS 경량 `Qwen3-Embedding 0.6B`)만 지원합니다. 모델을 바꾸면 `tractus index`가 새 모델 기준으로 벡터를 다시 만듭니다.
- **라벨 표기:** `S1`·`S2` 같은 내부 라벨은 CLI·JSON·MCP에서 그대로 쓰고, 앱 화면과 내보낸 문서에서는 `참석자 1`로 표시합니다.
- **구조 문서:** 노트 파일 형식은 [docs/design/transcript-schema.md](design/transcript-schema.md), 앱 계약은 [docs/desktop.md](desktop.md)에 있습니다.

</details>
