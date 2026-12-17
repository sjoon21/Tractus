import { t } from "./i18n";

export type NewNoteAction = "write" | "record" | "import";

export const NEW_NOTE_ITEMS: { action: NewNoteAction; label: string; hint?: string }[] = [
  { action: "write", label: t("글쓰기"), hint: "⌘N" },
  { action: "record", label: t("녹음 시작") },
  { action: "import", label: t("파일 가져오기") },
];

export type MenuMove = { type: "focus"; index: number } | { type: "close" } | null;

export function menuKey(code: string, count: number, current: number): MenuMove {
  if (count <= 0) return null;
  switch (code) {
    case "ArrowDown":
      return { type: "focus", index: (current + 1) % count };
    case "ArrowUp":
      return { type: "focus", index: current <= 0 ? count - 1 : current - 1 };
    case "Home":
      return { type: "focus", index: 0 };
    case "End":
      return { type: "focus", index: count - 1 };
    case "Escape":
    case "Tab":
      return { type: "close" };
    default:
      return null;
  }
}

export const openKey = (code: string, count: number): number | null => (code === "ArrowDown" ? 0 : code === "ArrowUp" ? count - 1 : null);
