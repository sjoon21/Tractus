import type { Decision } from "./caps";
import { locale, t } from "./i18n";
import { errorView, fmtTime, JOB_ERROR, STAGE_LABEL, type JobState } from "./lib";
import type { RailTab } from "./rail";

export const isRecorded = (m: { kind?: string | null; state?: string | null }): boolean => m.kind !== "memo" && m.state === "recorded";

export function recordedIds(notes: readonly { id: string; kind?: string | null; state?: string | null; created_at: string }[]): string[] {
  return notes
    .filter(isRecorded)
    .map((n, i) => ({ n, i }))
    .sort((a, b) => a.n.created_at.localeCompare(b.n.created_at) || a.i - b.i)
    .map(({ n }) => n.id);
}

export const BULK_MIN = 2;

export interface ConvertControls {
  slot: "running" | "queued" | null;
  waitReason: string;
  gate: Decision;
  onConvert: (id: string) => void;
}

export type ConvertPanelView =
  | { phase: "idle" }
  | { phase: "queued"; text: string }
  | { phase: "running"; text: string; pct: number | null }
  | { phase: "error"; text: string; detail: string | null };

export function convertPanelView(job: JobState, slot: ConvertControls["slot"], waitReason: string): ConvertPanelView {
  if (slot === "running" || job.running) {
    return { phase: "running", text: STAGE_LABEL[job.stage ?? ""] ?? STAGE_FALLBACK_TEXT, pct: job.total ? Math.round((job.done / job.total) * 100) : null };
  }
  if (slot === "queued") return { phase: "queued", text: waitReason };
  if (job.error) return { phase: "error", ...errorView(job.error, job.errorCode, JOB_ERROR.convert) };
  return { phase: "idle" };
}

const STAGE_FALLBACK_TEXT = t("변환 준비 중…");

export const canQueueConvert = (slot: ConvertControls["slot"], job: JobState): boolean => slot === null && !job.running;

export function recordedStats(durationSec: number, memos: number): string {
  return fmtTime(durationSec) + (memos > 0 ? " · " + t("녹음 중 메모 {n}개", { n: memos }) : "");
}

export const railNotice = (tab: RailTab, recorded: boolean): string | null => (recorded && tab !== "memo" ? CONVERT_FIRST : null);

export const deleteBlockedWhileConverting = (slot: ConvertControls["slot"]): string | null => (slot ? DELETE_BLOCKED : null);

const MB = 1024 ** 2;
const KEPT_BIG = 1024 ** 3;
const KEPT_STALE_MS = 7 * 24 * 3600 * 1000;
const mbText = (bytes: number) => `${Math.max(1, Math.round(bytes / MB)).toLocaleString(locale())} MB`;

export const keptTitle = (bytes?: number): string | undefined => (bytes ? KEPT_TITLE(mbText(bytes)) : undefined);

export function keptNotice(bytes: number | undefined, createdAt: string, now: number): { line: string; warn: string | null } | null {
  if (!bytes) return null;
  const age = now - Date.parse(createdAt);
  return { line: KEPT_LINE(mbText(bytes)), warn: bytes >= KEPT_BIG || age > KEPT_STALE_MS ? KEPT_WARN : null };
}

export const RECORDED_BADGE = t("변환 전");
export const ROW_RUNNING = t("변환 중…");
export const ROW_QUEUED = t("변환 대기");
export const CONVERT_LABEL = t("텍스트로 변환");
export const CONVERT_RETRY = t("다시 변환");
export const CONVERT_EMPTY_TITLE = t("아직 텍스트로 변환하지 않았습니다");
export const CONVERT_EMPTY_BODY = t("아래 플레이어로 들어 볼 수 있고, 변환하기 전에도 메모를 쓸 수 있습니다.");
export const KEPT_LINE = (size: string) => t("원본 녹음 {size}를 보관 중입니다. 텍스트로 변환하면 지워집니다.", { size });
export const KEPT_WARN = t("변환하지 않으면 용량을 계속 차지합니다.");
export const KEPT_TITLE = (size: string) => t("원본 녹음 {size} 보관 중", { size });
export const CONVERT_FIRST = t("먼저 텍스트로 변환하세요");
export const CONVERT_FAILED_TITLE = t("텍스트 변환 실패");
export const CONVERT_PAUSED = t("녹음하는 동안 변환을 멈춥니다. 녹음이 끝나면 이어서 변환합니다.");
export const WAIT_RECORDING = t("녹음이 끝나면 변환을 시작합니다");
export const WAIT_OTHER = t("앞선 변환이 끝나면 시작합니다");
export const DELETE_BLOCKED = t("변환이 끝난 뒤에 삭제할 수 있습니다");
export const CONVERT_ALL = (n: number) => t("변환 전 노트 모두 변환 ({n})", { n });
export const CONVERT_ALL_TITLE = t("변환 전 노트를 차례로 텍스트로 변환합니다. 하나가 실패해도 나머지는 계속합니다");
export const CONVERT_ROW = t("텍스트로 변환");
export const SAVE_NOTE = t("노트로 저장");
export const SAVE_NOTE_TITLE = t("변환하지 않고 노트로 저장합니다. 나중에 노트에서 텍스트로 변환할 수 있습니다");
export const SAVING = t("저장 중…");
export const SAVE_FAILED_TITLE = t("녹음 저장 실패");
export const SAVE_DONE_TITLE = t("녹음 저장 완료");
export const SAVE_RETRY = t("다시 저장");
const titleOf = (title: string) => title.trim() || t("제목 없음");
export const noteLabel = (title: string) => t("‘{title}’", { title: titleOf(title) });
export const CONVERTED = (title: string) => t("‘{title}’ 노트를 텍스트로 변환했습니다", { title: titleOf(title) });
export const CONVERT_FAIL = (title: string, why: string) => t("‘{title}’ 노트를 텍스트로 변환하지 못했습니다{why}", { title: titleOf(title), why });
export const CONVERT_ALL_LINE = (n: number, total: number, title: string) => t("{n} / {total} · ‘{title}’", { n, total, title: titleOf(title) });

export function makeBlockedReason({ recorded, hasSegments, busy }: { recorded: boolean; hasSegments: boolean; busy: boolean }, busyText: string): string | null {
  return recorded ? CONVERT_FIRST : !hasSegments ? t("인식된 대화가 없습니다") : busy ? busyText : null;
}
