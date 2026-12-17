import { t } from "./i18n";
import type { Memo } from "./lib";

export const MEMO_TEXT_MAX = 500;

export const MARK_EDIT_HINT = t("두 번 눌러 고칩니다. 비우면 지웁니다");
export const MARK_EDIT_LABEL = t("메모 고치기");
export const markDeleteLabel = (m: Memo) => (m.kind === "bookmark" ? t("북마크 삭제") : t("메모 삭제"));

export const cleanMarkText = (text: string): string => text.split(/\s+/).filter(Boolean).join(" ").slice(0, MEMO_TEXT_MAX);

export function editMark(marks: Memo[], i: number, text: string): Memo[] {
  const m = marks[i];
  if (!m || m.kind !== "memo") return marks;
  const clean = cleanMarkText(text);
  return clean ? marks.map((x, n) => (n === i ? { ...x, text: clean } : x)) : deleteMark(marks, i);
}

export const deleteMark = (marks: Memo[], i: number): Memo[] => marks.filter((_, n) => n !== i);
