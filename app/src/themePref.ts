import { getCurrentWindow } from "@tauri-apps/api/window";
import { t } from "./i18n";

export type ThemePref = "system" | "light" | "dark";
export const THEME_OPTIONS: { value: ThemePref; label: string }[] = [
  { value: "system", label: t("시스템 설정") },
  { value: "light", label: t("라이트") },
  { value: "dark", label: t("다크") },
];

const KEY = "tractus.theme";
const media = () => window.matchMedia("(prefers-color-scheme: dark)");

export function readTheme(): ThemePref {
  try {
    const v = localStorage.getItem(KEY);
    return v === "light" || v === "dark" ? v : "system";
  } catch {
    return "system";
  }
}

export const resolveTheme = (p: ThemePref, systemDark: boolean): "light" | "dark" => (p === "system" ? (systemDark ? "dark" : "light") : p);

let current: ThemePref = "system";

function paint() {
  document.documentElement.dataset.theme = resolveTheme(current, media().matches);
}

export function applyTheme(p: ThemePref) {
  current = p;
  paint();
  getCurrentWindow()
    .setTheme(p === "system" ? null : p)
    .catch(() => {});
}

export function saveTheme(p: ThemePref) {
  try {
    localStorage.setItem(KEY, p);
  } catch {
  }
  applyTheme(p);
}

export function initTheme() {
  applyTheme(readTheme());
  media().addEventListener("change", paint);
}
