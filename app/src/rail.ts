import { t } from "./i18n";

export type RailTab = "summary" | "minutes" | "ask" | "memo";

export const RAIL_LABEL: Record<RailTab, string> = { summary: t("요약"), minutes: t("회의록"), ask: t("택트"), memo: t("메모") }; // words-ok: 회의록은 문서 이름

export const railTabs = (memoNote: boolean): RailTab[] => (memoNote ? ["summary", "ask"] : ["summary", "minutes", "ask", "memo"]);

export const validTab = (tabs: RailTab[], tab: RailTab): RailTab => (tabs.includes(tab) ? tab : tabs[0]);

export function railKey(tabs: RailTab[], current: RailTab, code: string): RailTab | null {
  const at = Math.max(0, tabs.indexOf(current));
  switch (code) {
    case "ArrowRight":
    case "ArrowDown":
      return tabs[(at + 1) % tabs.length];
    case "ArrowLeft":
    case "ArrowUp":
      return tabs[(at - 1 + tabs.length) % tabs.length];
    case "Home":
      return tabs[0];
    case "End":
      return tabs[tabs.length - 1];
    default:
      return null;
  }
}

export const railLabel = (memoNote: boolean): string => (memoNote ? t("요약과 택트") : t("요약, 회의록, 택트, 메모")); // words-ok: 회의록은 문서 이름

export type TabClickPlan = { kind: "fold" } | { kind: "open"; expand: boolean; scroll: boolean };
export function tabClickPlan({ narrow, collapsed, current, clicked }: { narrow: boolean; collapsed: boolean; current: RailTab; clicked: RailTab }): TabClickPlan {
  if (!narrow && !collapsed && clicked === current) return { kind: "fold" };
  return { kind: "open", expand: collapsed, scroll: narrow };
}
