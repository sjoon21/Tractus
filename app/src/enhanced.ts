import { t } from "./i18n";
import { sectionLines, type SummaryDoc, type SummarySection } from "./summaries";

export const ENHANCED_KEY = "enhanced";
export const ENHANCE_LABEL = t("노트 완성");
export const REDO_LABEL = t("다시 완성");
export const VIEW_MINE = t("내 메모");
export const VIEW_DONE = t("완성된 노트");
export const EXTRA_TITLE = t("메모에 없던 내용");
export const NO_MEMO_NOTICE = t("적은 메모가 없어 AI가 구성했습니다.");
export const RUNNING_TEXT = t("노트를 완성하는 중…");
export const ENHANCE_HINT = t("내가 적은 메모를 뼈대로, 대화 내용에서 찾은 세부를 붙여 노트를 완성합니다.");
export const staleNotice = (sentence: string): string => t("{sentence}. 다시 완성하면 반영됩니다.", { sentence });

export function memoTabShowing(hasDoc: boolean, view: "mine" | "done", viewAt: number, pick: { segId: string | null; nonce: number } | null): "mine" | "done" {
  const lineRequested = !!pick?.segId && pick.nonce > viewAt;
  return hasDoc && view === "done" && !lineRequested ? "done" : "mine";
}

export const findEnhanced = (docs: readonly SummaryDoc[]): SummaryDoc | null => docs.find((d) => d.kind === "enhanced") ?? null;

export function enhancedView(doc: SummaryDoc): { memo: SummarySection[]; extra: SummarySection[]; todos: SummarySection[]; noMemo: boolean } {
  const memo = doc.sections.filter((s) => s.part === "memo");
  return {
    memo,
    extra: doc.sections.filter((s) => s.part === "extra"),
    todos: doc.sections.filter((s) => s.part === "todos" && s.items.length > 0),
    noMemo: memo.length === 0,
  };
}

export function enhancedMarkdown(doc: SummaryDoc): string {
  const v = enhancedView(doc);
  const block = (h: string, s: SummarySection) => [h, ...(s.items.length ? ["", ...sectionLines(s)] : []), ""];
  return [
    ...v.memo.flatMap((s) => block(`## ${s.heading}`, s)),
    ...(v.extra.length ? [`## ${EXTRA_TITLE}`, "", ...v.extra.flatMap((s) => block(`### ${s.heading}`, s))] : []),
    ...v.todos.flatMap((s) => block(`## ${s.heading}`, s)),
  ].join("\n");
}
