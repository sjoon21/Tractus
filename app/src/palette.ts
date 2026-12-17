import type { ReactNode } from "react";
import type { MeetingInfo } from "./api";
import { t } from "./i18n";
import { quickMatches } from "./quickMatch";

export const RECENT_NOTES = 5;

export type PaletteAction = {
  id: string;
  label: string;
  keywords?: string;
  icon?: ReactNode;
  kbd?: string;
  typed?: boolean;
  blocked?: string;
  run: () => void;
};

export type PaletteItem = { kind: "note"; note: MeetingInfo } | { kind: "action"; action: PaletteAction } | { kind: "search"; q: string };
export type PaletteSection = { title: string; items: PaletteItem[] };

const byUpdated = (a: MeetingInfo, b: MeetingInfo) => (b.updated_at ?? b.created_at).localeCompare(a.updated_at ?? a.created_at);

export function actionMatches(a: Pick<PaletteAction, "label" | "keywords">, query: string): boolean {
  const hay = `${a.label} ${a.keywords ?? ""}`.toLowerCase();
  return query.toLowerCase().split(/\s+/).filter(Boolean).every((w) => hay.includes(w));
}

export function paletteSections(notes: readonly MeetingInfo[], actions: readonly PaletteAction[], query: string, noteActions: readonly PaletteAction[] = [], jumps: readonly PaletteAction[] = []): PaletteSection[] {
  const q = query.trim();
  const found = q ? quickMatches(notes, q) : [...notes].sort(byUpdated).slice(0, RECENT_NOTES);
  const match = (list: readonly PaletteAction[]): PaletteItem[] => list.filter((a) => (q ? actionMatches(a, q) : !a.typed)).map((action) => ({ kind: "action", action }));
  const sections: PaletteSection[] = [
    { title: t("이 노트"), items: match(noteActions) },
    { title: q ? t("노트") : t("최근 노트"), items: found.map((note) => ({ kind: "note", note })) },
    { title: t("동작"), items: match(actions) },
    { title: t("폴더·태그"), items: q ? match(jumps) : [] },
    { title: t("찾기"), items: q ? [{ kind: "search", q }] : [] },
  ];
  return sections.filter((s) => s.items.length);
}

export const pickable = (i: PaletteItem) => !(i.kind === "action" && i.action.blocked);

export function step(items: readonly PaletteItem[], from: number, dir: 1 | -1): number {
  for (let k = 1; k <= items.length; k++) {
    const i = (((from + dir * k) % items.length) + items.length) % items.length;
    if (pickable(items[i])) return i;
  }
  return -1;
}
