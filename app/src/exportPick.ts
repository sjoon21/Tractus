import { VIEW_DONE } from "./enhanced";
import { t } from "./i18n";
import { MINUTES_KEY } from "./minutes";
import { DEFAULT_KEY, DEFAULT_NAME, orderDocs, summaryTabDocs, tabLabels, type SummaryDoc, type TemplateInfo } from "./summaries";

export const PICK_FORMATS: readonly string[] = ["md", "docx"];
const ENHANCED_KEY = "enhanced";
const LEGACY_MINUTES = t("이전 형식의 회의록"); // words-ok: 회의록은 문서 이름 (회의록 탭의 옛 summary.json)

export interface ExportItem {
  id: string;
  label: string;
  summary: boolean;
  kind: string;
}

export interface ExportHas {
  memoNote: boolean;
  transcript: boolean;
  memo: boolean;
  marks: boolean;
}

export function exportItems(docs: SummaryDoc[], templates: TemplateInfo[], has: ExportHas): ExportItem[] {
  const item = (id: string, label: string, summary: boolean): ExportItem => ({ id, label, summary, kind: summary && id.startsWith("c-") ? "custom" : id });
  const fixed: [string, string][] = [
    [MINUTES_KEY, DEFAULT_NAME],
    [ENHANCED_KEY, VIEW_DONE],
    [DEFAULT_KEY, LEGACY_MINUTES],
  ];
  const rest = summaryTabDocs(orderDocs(docs, templates)).filter((d) => d.key !== ENHANCED_KEY);
  return [
    ...fixed.filter(([key]) => docs.some((d) => d.key === key)).map(([key, label]) => item(key, label, true)),
    ...tabLabels(rest).map((label, i) => item(rest[i].key, label, true)),
    ...(has.transcript ? [item("transcript", has.memoNote ? t("메모 내용") : t("대화 내용"), false)] : []),
    ...(has.memo ? [item("memo", t("메모"), false)] : []),
    ...(has.marks ? [item("marks", t("녹음 중 메모"), false)] : []),
  ];
}

export type Picks = Record<string, boolean>;

export const initialPick = (items: ExportItem[], picks: Picks): Set<string> => new Set(items.filter((i) => picks[i.kind] ?? true).map((i) => i.id));

export function exportSelection(items: ExportItem[], checked: Set<string>): { summaries: string[]; parts: string[] } {
  const on = items.filter((i) => checked.has(i.id));
  return { summaries: on.filter((i) => i.summary).map((i) => i.id), parts: on.filter((i) => !i.summary).map((i) => i.id) };
}

export const mergePicks = (prev: Picks, items: ExportItem[], checked: Set<string>): Picks => ({ ...prev, ...Object.fromEntries(items.map((i) => [i.kind, checked.has(i.id)])) });

export function parsePicks(raw: string | null): Picks {
  try {
    const v: unknown = JSON.parse(raw ?? "{}");
    if (typeof v !== "object" || v === null || Array.isArray(v)) return {};
    return Object.fromEntries(Object.entries(v).filter(([, x]) => typeof x === "boolean"));
  } catch {
    return {};
  }
}

const PICKS_KEY = "tractus.export";
type Store = Pick<Storage, "getItem" | "setItem">;

const defaultStore = (): Store | null => {
  try {
    return window.localStorage;
  } catch {
    return null;
  }
};

export function loadPicks(store: Store | null = defaultStore()): Picks {
  try {
    return parsePicks(store?.getItem(PICKS_KEY) ?? null);
  } catch {
    return {};
  }
}

export function savePicks(items: ExportItem[], checked: Set<string>, store: Store | null = defaultStore()): void {
  try {
    store?.setItem(PICKS_KEY, JSON.stringify(mergePicks(loadPicks(store), items, checked)));
  } catch {
  }
}
