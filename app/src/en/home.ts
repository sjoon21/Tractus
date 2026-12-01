// 홈 자리의 큰 택트 (WORDS.md §4.35, docs/design/tact.md "홈 자리")
import type { Dict } from "../i18n";

export default {
  "좋은 아침이에요": "Good morning",
  "좋은 오후예요": "Good afternoon",
  "좋은 저녁이에요": "Good evening",
  안녕하세요: "Hello",
  "이번 주 노트 {n}개": ["{n} note this week", "{n} notes this week"],
  "오늘 일정 {n}개": ["{n} event today", "{n} events today"],
  "녹음 {n}개를 텍스트로 변환하는 중": ["Transcribing {n} recording", "Transcribing {n} recordings"],
  "변환 끝났어요. 열어 볼까요?": "Transcription’s done. Open it?",
  "노트 전체에 물어보세요": "Ask across all notes",
} satisfies Dict;
