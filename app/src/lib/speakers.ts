import { t } from "../i18n";
import type { Segment } from "./transcript";

export interface Suggestion {
  person_id: string;
  name: string;
  score: number;
}

export type Speakers = Record<string, { name: string | null; suggested?: Suggestion | null }>;

export function speakerName(label: string | null | undefined, speakers: Speakers): string | null {
  if (!label) return null;
  return speakers[label]?.name?.trim() || unnamedSpeaker(label);
}

export const unnamedSpeaker = (label: string): string => (/^S\d+$/.test(label) ? t("참석자 {n}", { n: Number(label.slice(1)) }) : label);

export const SPEAKER_INKS = 8;
export const SPEAKER_SLOTS = SPEAKER_INKS * 2;
const labelNum = (label: string) => Number(/^S(\d+)$/.exec(label)?.[1] ?? NaN);

export function speakerSlot(label: string | null | undefined): number {
  const n = labelNum(label ?? "");
  return Number.isNaN(n) ? -1 : (((n - 1) % SPEAKER_INKS) + SPEAKER_INKS) % SPEAKER_INKS;
}

export interface SpeakerStat {
  label: string;
  display: string;
  named: boolean;
  segments: number;
  talkSec: number;
  share: number;
  slot: number;
  suggested: Suggestion | null;
}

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

export function suggestionOf(label: string, speakers: Speakers): Suggestion | null {
  const sp = speakers[label];
  const s = sp?.suggested;
  return !sp?.name?.trim() && s && s.name?.trim() && Number.isFinite(s.score) ? s : null;
}

export const suggestionText = (s: Suggestion) => t("{name} 님인가요? (일치율 {pct}%)", { name: s.name.trim(), pct: Math.round(Math.min(1, Math.max(0, s.score)) * 100) });

export type RenameRequest = { name: string; remember: boolean } | { error: string };

export function renameRequest(raw: string, remember: boolean, consent: boolean): RenameRequest {
  const name = raw.trim();
  if (!remember) return { name, remember: false };
  if (!name) return { error: t("목소리를 등록하려면 이름을 입력하세요") };
  if (!consent) return { error: t("본인이거나 동의를 받은 사람인지 확인해 주세요") };
  return { name, remember: true };
}

export const voiceModelReady = (list: { model_present?: boolean } | null | undefined): boolean => list?.model_present !== false;

export const VOICE_MODEL_MISSING = t("목소리 인식에 필요한 파일이 없어 목소리를 등록할 수 없습니다. 이름만 바꿀 수 있습니다.");

export type RememberResult<M> =
  | { meeting: M; samples: number }
  | { meeting: M; voiceError: unknown }
  | { voiceError: unknown; renameError: unknown };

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

