// 참석자(화자) 이름·색 슬롯·통계·목소리 제안·이름 변경 요청.
import { t } from "../i18n";
import type { Segment } from "./transcript";

// ── 화자 (transcript.json schema_version 2, docs/desktop.md §2.1). 라벨은 자동 추정이고 이름은 사용자가 붙인다 ──

/** 등록된 목소리와 맞춘 제안 (Phase 7.1). 확정 전이라 표시 이름으로 쓰지 않는다. score는 코사인 유사도 0..1 */
export interface Suggestion {
  person_id: string;
  name: string;
  score: number;
}

export type Speakers = Record<string, { name: string | null; suggested?: Suggestion | null }>;

/** 표시 이름: 이름, 없으면 "참석자 N"(라벨 S3 → 참석자 3, WORDS.md §2). 라벨 꼴이 아니면 라벨 그대로. 화자가 없는 세그먼트는 null. */
export function speakerName(label: string | null | undefined, speakers: Speakers): string | null {
  if (!label) return null;
  return speakers[label]?.name?.trim() || unnamedSpeaker(label);
}

/** 이름 없는 화자 표시. 합치기로 번호가 비어도 다시 매기지 않는다 (내보낸 파일과 같은 이름) */
export const unnamedSpeaker = (label: string): string => (/^S\d+$/.test(label) ? t("참석자 {n}", { n: Number(label.slice(1)) }) : label);

/** 화자 잉크(--spk-0…7) 수. 슬롯 8..15는 같은 잉크에 두 번째 표시(속 빈 점·빗금 막대)를 쓴다 (fluid 화자 분리는 9명 이상) */
export const SPEAKER_INKS = 8;
export const SPEAKER_SLOTS = SPEAKER_INKS * 2;
const labelNum = (label: string) => Number(/^S(\d+)$/.exec(label)?.[1] ?? NaN);

/** 색 슬롯 0..7. 라벨 번호로 정하므로 이름을 바꾸거나 다른 화자를 합쳐도 남은 화자의 색은 그대로다. 라벨이 아니면 -1(무채색). */
export function speakerSlot(label: string | null | undefined): number {
  const n = labelNum(label ?? "");
  return Number.isNaN(n) ? -1 : (((n - 1) % SPEAKER_INKS) + SPEAKER_INKS) % SPEAKER_INKS;
}

export interface SpeakerStat {
  label: string;
  display: string;
  /** 사용자가 이름을 붙였는지. 아니면 display는 "참석자 N" */
  named: boolean;
  segments: number;
  talkSec: number;
  /** 화자가 붙은 발화 시간 전체에 대한 비율 0..1 */
  share: number;
  /** 색 슬롯 0..15. 라벨 번호대로(speakerSlot) 두되, 이미 쓰인 슬롯이면 빈 슬롯(잉크 0..7 먼저, 다음 8..15)을 쓴다 (16명이 넘으면 겹친다) */
  slot: number;
  /** 목소리 제안. 이름을 붙인 화자는 null */
  suggested: Suggestion | null;
}

/** 화자 막대용 목록. 편집해도 순서가 흔들리지 않게 라벨 번호 순이다. */
export function speakerStats(segments: Segment[], speakers: Speakers): SpeakerStat[] {
  const talk = new Map<string, { segments: number; talkSec: number }>(Object.keys(speakers).map((l) => [l, { segments: 0, talkSec: 0 }]));
  for (const s of segments) {
    if (!s.speaker) continue;
    const t = talk.get(s.speaker) ?? { segments: 0, talkSec: 0 };
    talk.set(s.speaker, { segments: t.segments + 1, talkSec: t.talkSec + Math.max(0, s.end - s.start) });
  }
  const total = [...talk.values()].reduce((a, t) => a + t.talkSec, 0);
  const sorted = [...talk.entries()].sort(([a], [b]) => (labelNum(a) || Infinity) - (labelNum(b) || Infinity) || a.localeCompare(b));
  const used = new Set<number>();
  const own = sorted.map(([label]) => {
    const n = speakerSlot(label);
    if (n < 0 || used.has(n)) return null;
    used.add(n);
    return n;
  });
  const free = [...Array(SPEAKER_SLOTS).keys()].filter((n) => !used.has(n));
  return sorted.map(([label, t], i) => ({
    label,
    display: speakerName(label, speakers)!,
    named: !!speakers[label]?.name?.trim(),
    ...t,
    share: total ? t.talkSec / total : 0,
    slot: own[i] ?? (speakerSlot(label) < 0 ? -1 : (free.shift() ?? speakerSlot(label))),
    suggested: suggestionOf(label, speakers),
  }));
}

/** 확정 전 제안만. 사용자가 이름을 붙였으면 제안은 없는 것으로 본다(코어도 rename 때 지운다) */
export function suggestionOf(label: string, speakers: Speakers): Suggestion | null {
  const sp = speakers[label];
  const s = sp?.suggested;
  return !sp?.name?.trim() && s && s.name?.trim() && Number.isFinite(s.score) ? s : null;
}

/** 배지 글: "홍길동 님인가요? (일치율 82%)" */
export const suggestionText = (s: Suggestion) => t("{name} 님인가요? (일치율 {pct}%)", { name: s.name.trim(), pct: Math.round(Math.min(1, Math.max(0, s.score)) * 100) });

export type RenameRequest = { name: string; remember: boolean } | { error: string };

/** 이름 바꾸기 폼 제출. '기억하기'는 이름과 동의 확인이 모두 있어야 한다 (생체정보, 개인정보보호법 제23조) */
export function renameRequest(raw: string, remember: boolean, consent: boolean): RenameRequest {
  const name = raw.trim();
  if (!remember) return { name, remember: false };
  if (!name) return { error: t("목소리를 등록하려면 이름을 입력하세요") };
  if (!consent) return { error: t("본인이거나 동의를 받은 사람인지 확인해 주세요") };
  return { name, remember: true };
}

/** 목소리 인식 파일을 쓸 수 있는가. `tractus voices list --json`의 model_present. 코어가 알리지 않으면(키 없음) 쓸 수 있다고 본다 */
export const voiceModelReady = (list: { model_present?: boolean } | null | undefined): boolean => list?.model_present !== false;

/** 목소리 인식 파일이 없을 때 이름 바꾸기의 '목소리 등록' 체크 아래 문장 (옛 코어에서 점검을 못 읽을 때만. 보통은 caps.ts의 문장, WORDS.md §4.4) */
export const VOICE_MODEL_MISSING = t("목소리 인식에 필요한 파일이 없어 목소리를 등록할 수 없습니다. 이름만 바꿀 수 있습니다.");

export type RememberResult<M> =
  | { meeting: M; samples: number }
  | { meeting: M; voiceError: unknown } // 이름만 바꿨다
  | { voiceError: unknown; renameError: unknown };

/**
 * 이름 바꾸기 + 목소리 기억하기. 코어 `voices enroll`은 목소리를 못 구하면(모델 없음, 1.5초 이상 이어 말한 구간 없음,
 * voices.json 손상) 이름도 바꾸지 않고 멈춘다. 사용자가 입력한 이름은 잃지 않도록 이름만이라도 바꾼다
 */
export async function renameRemembering<M>(enroll: () => Promise<{ samples: number; meeting: M }>, rename: () => Promise<M>): Promise<RememberResult<M>> {
  try {
    const r = await enroll();
    return { meeting: r.meeting, samples: r.samples };
  } catch (voiceError) {
    try {
      return { meeting: await rename(), voiceError };
    } catch (renameError) {
      return { voiceError, renameError };
    }
  }
}

