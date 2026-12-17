import { forOs } from "./platform";

export type Lang = "ko" | "en";
export type LangPref = "system" | Lang;
export type Entry = string | readonly [string, string];
export type Dict = Readonly<Record<string, Entry>>;

let lang: Lang = "ko";
let dict: Dict = {};

export const getLang = (): Lang => lang;
export const locale = (): string => (lang === "en" ? "en-US" : "ko-KR");

export function setLang(l: Lang, d: Dict = {}): void {
  lang = l;
  dict = l === "en" ? d : {};
  if (typeof document !== "undefined") document.documentElement.lang = l;
}

export function clock(h: number, m: number): string {
  const mm = String(m).padStart(2, "0");
  return lang === "en" ? `${h % 12 || 12}:${mm} ${h < 12 ? "AM" : "PM"}` : `${String(h).padStart(2, "0")}:${mm}`;
}

export function t(ko: string, vars?: Readonly<Record<string, string | number>>): string {
  const e = lang === "en" ? dict[ko] : undefined;
  const s = forOs(e === undefined ? ko : typeof e === "string" ? e : vars?.n === 1 ? e[0] : e[1]);
  return vars ? s.replace(/\{(\w+)\}/g, (m, k: string) => (k in vars ? String(vars[k]) : m)) : s;
}

let pref: LangPref = "system";
export const readLangPref = (): LangPref => pref;
export const setLangPref = (p: LangPref) => void (pref = p);

export const LANG_OPTIONS: readonly { value: LangPref; label: () => string }[] = [
  { value: "system", label: () => t("시스템 설정") },
  { value: "ko", label: () => "한국어" }, // i18n-ok: 언어 이름은 그 언어로 쓴다
  { value: "en", label: () => "English" },
];
