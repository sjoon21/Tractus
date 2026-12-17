# 노트 파일 형식 (`transcript.json`)

노트 폴더의 `transcript.json`이 대화 내용의 원본이다. 선택 키는 없을 수 있으므로 읽는 쪽은 없는 경우를 다뤄야 한다. 자세한 명령은 [docs/desktop/commands.md](../desktop/commands.md)에 있다.

```jsonc
{
  "schema_version": 2,          // 2: 화자 (2026-10-04). 1(화자 없음)도 그대로 읽는다
  "meeting_id": "01J9X...",
  "created_at": "2026-10-01T14:00:00+09:00",
  "title": "주간회의",
  // v3.18 메모 노트(선택 키): "kind": "memo" | 없음(= "recording"), "body": "사용자 글 그대로", "seg_seq": 마지막으로 낸 세그먼트 번호.
  //   메모는 audio = {"file": null, "duration_sec": 0, "source": "memo", "sha256": null}, asr 없음, segments[].line(본문 줄 번호, 1부터)·start=end=0. docs/desktop.md §2.10
  // v3.18 녹음 노트의 메모(선택 키, 없으면 메모 없음): "memo": {"body": "사용자 글", "lines": [{"id": "m0001", "line": 1, "text": "…"}], "seq": 마지막으로 낸 번호}. ID m####는 s####와 다른 번호 공간
  // v3.19 글만 있는 노트에 녹음을 더하면(`transcribe --append-to`) kind·body·seg_seq가 사라지고 글은 위의 "memo" 블록이 된다 (제목·id·created_at은 그대로). docs/desktop.md §2.11
  // v3.20 노트 정리(선택 키): "favorite": true, "tags": ["…"], "folder": "<폴더 ULID>", "updated_at": ISO 시각. 폴더 목록은 $TRACTUS_HOME/folders.json. docs/desktop.md §2.12
  "audio": { "file": "audio.ogg", "duration_sec": 3612.4, "source": "주간회의.m4a", "sha256": "…" },  // sha256: 같은 파일 재전사 방지·이어하기 식별
  "asr": { "model": "mlx-community/Qwen3-ASR-1.7B-8bit", "track": "standard", "runtime": "mlx-audio", "language": "auto", "hotwords": ["WTO"] },
  "speakers": {                 // 세그먼트에 쓰인 라벨만. 화자 분리를 안 했으면 {}
    "S1": { "name": "김민수" },   // tractus speakers <회의> rename S1 김민수
    "S2": { "name": null },
    "S3": { "name": null, "suggested": { "person_id": "01K…", "name": "홍길동", "score": 0.82 } }  // 목소리 제안 (v3.13, §2.5). 이름이 없을 때만
  },
  "diarization": {              // 화자 분리를 안 했거나 모델이 없었으면 null
    "engine": "nemotron",       // v3.15: nemotron | fluid. fluid면 model FluidInference/speaker-diarization-coreml, params는 min_turn_s·fill_gap_s·min_piece_s·max_speakers만. 예전 회의에는 없다(= nemotron)
    "model": "mlx-community/Nemotron-3-Diarization",
    "revision": "59ed2dbfc1346dcea9d423c71306a3a2499c568f",
    "params": { "threshold": 0.5, "median_frames": 11, "min_turn_s": 1.0, "fill_gap_s": 1.0, "min_piece_s": 1.0, "max_speakers": null }
  },
  "segments": [
    {
      "id": "s0001",
      "start": 12.34,
      "end": 18.90,
      "text": "다음 분기 budget 부터 보겠습니다",
      "lang": "ko",
      "speaker": "S1",          // speakers의 라벨. 모르면 null
      "corrected_text": null,   // 사용자 교정 (tractus segments edit). 표시 텍스트 = corrected_text ?? text. 원문 text는 보존
      "words": [                // 단어 시각 (v3.12). 정렬 안 했거나 실패하면 null
        { "text": "다음", "start": 12.34, "end": 12.71 },
        { "text": "분기", "start": 12.71, "end": 13.10, "approx": true }   // approx: 텍스트 편집 뒤 시각을 추정한 단어
      ],
      "words_asr": null         // 선택. 처음 고치기 직전의 words 복사본. 원문으로 되돌리면 words로 복원하고 지운다
    }
  ]
}
```

- **표시 이름**은 `speakers[라벨].name`, 없으면 라벨(`S1`), `speaker`가 null이면 표시하지 않는다. `transcript.md`는 `[00:00:12] **김민수**: …`, `transcript.vtt`는 `<v 김민수>…`.
- **목소리 제안** `suggested`는 표시 이름이 아니다. rename(앱의 '맞음')·dismiss('다름')가 지우고, merge하면 없어지는 화자의 제안도 사라진다. dismiss한 사람은 `speakers[라벨].dismissed`(person_id 목록)에 남아 같은 참석자에 다시 제안하지 않는다. 벡터는 여기에 없다(`voices.json`에만).
- **화자 편집** (`tractus speakers <회의> rename|set|merge|dismiss`)은 transcript.json을 고친 뒤 md·vtt를 다시 쓰고 검색 색인을 갱신한다. 오디오는 건드리지 않는다. 편집하면 schema_version 1 전사도 2가 된다.
  - 이름에서 `` []<>*_`\ `` 문자는 뺀다(md 굵게·VTT `<v>`·MCP 줄 `[s0012 00:05:31 이름]`이 깨지지 않게). `S2`처럼 라벨 모양인 이름은 거부한다.
  - 화자 편집은 청크 본문을 바꾸지 않으므로 색인은 기존 벡터를 그대로 옮겨 쓰고 임베딩 모델을 올리지 않는다(`sync(embed=False)`). 본문이 바뀐 청크만 다음 임베딩 동기화에서 다시 임베딩한다.
- **텍스트 편집** (`tractus segments <회의> edit`)은 `corrected_text`만 바꾸고 원문 `text`는 그대로 둔다. 원문과 같게 고치면 null로 돌린다. md·vtt·요약·검색·MCP·내보내기는 모두 `corrected_text ?? text`를 쓴다. 화자 편집처럼 md·vtt를 다시 쓰고 `sync(embed=False)`로 색인한다(본문이 바뀐 청크는 다음 임베딩 동기화까지 키워드로만 찾힌다).
- **단어 시각** `words[k]`는 `seg_text(s).split()[k]`와 1:1이다. 시각은 회의 기준 초(소수 둘째 자리), 세그먼트 안, 줄지 않음, `start <= end`. 텍스트를 고치면 `align.remap_words`가 difflib으로 같은 단어의 시각은 그대로 두고, 바뀌거나 새로 생긴 단어는 앞뒤 단어 사이에 고르게 펴서 `approx: true`를 붙인다. 원문으로 되돌려도 불변식은 지켜지지만 추정한 시각은 남는다(`tractus align --force`로 다시 맞춘다). 단어는 색인하지 않는다.
- **이어하기 파일** `.job.json`의 `chunks`는 `[시작 표본, 끝 표본, 화자]`이고, `diarizer`에 위 `diarization` 값을, `suggestions`에 목소리 제안을 둔다. 예전 `[시작, 끝]`도 읽는다(화자 null).
