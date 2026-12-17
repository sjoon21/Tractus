import { t } from "./i18n";
import { summaryMarkdown, type SummaryLike } from "./lib";

export const DEFAULT_KEY = "meeting";
export const DEFAULT_NAME = t("회의록"); // words-ok: 회의록은 요약 유형(문서)의 이름이다
export const CUSTOM_NAME = t("직접 요약");
export const MAX_PROMPT = 4000;
export const MAX_NAME = 40;
export const MAX_DESC = 100;

export interface TemplateInfo {
  id: string;
  name: string;
  description: string;
  prompt: string;
  builtin: boolean;
}

export type SectionStyle = "bullets" | "checklist" | "numbered";

export interface SummaryItem {
  text: string;
  segment_ids: string[];
  owner: string | null;
  due: string | null;
}

export type SectionPart = "memo" | "extra" | "todos";

export interface SummarySection {
  heading: string;
  style: SectionStyle;
  items: SummaryItem[];
  part?: SectionPart;
  source?: string;
  at?: number;
}

export type LegacySummary = SummaryLike & { provider: string | null; model: string | null };

export interface SummaryDoc {
  key: string;
  name: string;
  title: string;
  overview: string;
  sections: SummarySection[];
  legacy: LegacySummary | null;
  provider: string | null;
  model: string | null;
  prompt: string | null;
  template: string;
  kind: "enhanced" | null;
}

const isObj = (v: unknown): v is Record<string, unknown> => typeof v === "object" && v !== null && !Array.isArray(v);
const str = (v: unknown): string => (typeof v === "string" ? v : "");
const strOrNull = (v: unknown): string | null => (typeof v === "string" && v ? v : null);
const ids = (v: unknown): string[] => (Array.isArray(v) ? v.filter((x): x is string => typeof x === "string") : []);
const list = (v: unknown): Record<string, unknown>[] => (Array.isArray(v) ? v.filter(isObj) : []);
const STYLES: readonly string[] = ["bullets", "checklist", "numbered"];
const PARTS: readonly string[] = ["memo", "extra", "todos"];

export function parseSummaryDoc(raw: unknown): SummaryDoc | null {
  if (!isObj(raw) || typeof raw.key !== "string" || !raw.key) return null;
  const base = {
    key: raw.key,
    title: str(raw.title),
    provider: strOrNull(raw.provider),
    model: strOrNull(raw.model),
    prompt: strOrNull(raw.prompt),
    template: str(raw.template) || raw.key,
    kind: raw.kind === "enhanced" ? ("enhanced" as const) : null,
  };
  if (Array.isArray(raw.sections)) {
    const sections = list(raw.sections).map((s) => ({
      heading: str(s.heading),
      style: (STYLES.includes(str(s.style)) ? s.style : "bullets") as SectionStyle,
      items: list(s.items).map((i) => ({ text: str(i.text), segment_ids: ids(i.segment_ids), owner: strOrNull(i.owner), due: strOrNull(i.due) })),
      ...(PARTS.includes(str(s.part)) ? { part: s.part as SectionPart } : {}),
      ...(typeof s.source === "string" && s.source ? { source: s.source } : {}),
      ...(typeof s.at === "number" && Number.isFinite(s.at) && s.at >= 0 ? { at: s.at } : {}),
    }));
    const custom = base.template === "custom" || base.key.startsWith("c-");
    return { ...base, name: str(raw.template_name) || (custom ? CUSTOM_NAME : base.key), overview: str(raw.overview), sections, legacy: null };
  }
  const legacy: LegacySummary = {
    summary: str(raw.summary),
    topics: list(raw.topics).map((t) => ({ title: str(t.title), segment_ids: ids(t.segment_ids) })),
    decisions: list(raw.decisions).map((d) => ({ text: str(d.text), segment_ids: ids(d.segment_ids) })),
    action_items: list(raw.action_items).map((a) => ({ task: str(a.task), owner: strOrNull(a.owner), due: strOrNull(a.due), segment_ids: ids(a.segment_ids) })),
    provider: base.provider,
    model: base.model,
  };
  return { ...base, name: str(raw.template_name) || DEFAULT_NAME, overview: legacy.summary, sections: [], legacy };
}

export const parseSummaryDocs = (raw: unknown): SummaryDoc[] => (Array.isArray(raw) ? raw.flatMap((r) => parseSummaryDoc(r) ?? []) : []);

export function orderDocs(docs: SummaryDoc[], templates: TemplateInfo[]): SummaryDoc[] {
  const slot = (d: SummaryDoc) => {
    const i = templates.findIndex((t) => t.builtin && t.id === d.key);
    return i < 0 ? Number.MAX_SAFE_INTEGER : i;
  };
  return docs.map((d, i) => ({ d, i })).sort((a, b) => slot(a.d) - slot(b.d) || a.i - b.i).map((x) => x.d);
}

export function tabLabels(docs: SummaryDoc[]): string[] {
  const seen = new Map<string, number>();
  return docs.map((d) => {
    const n = (seen.get(d.name) ?? 0) + 1;
    seen.set(d.name, n);
    return n === 1 ? d.name : `${d.name} ${n}`;
  });
}

export const pickSelected = (docs: SummaryDoc[], key: string | null): SummaryDoc | null => docs.find((d) => d.key === key) ?? docs[0] ?? null;

export function afterDelete(docs: SummaryDoc[], key: string): string | null {
  const i = docs.findIndex((d) => d.key === key);
  const rest = docs.filter((d) => d.key !== key);
  return (rest[Math.min(i, rest.length - 1)] ?? null)?.key ?? null;
}

export const sectionLines = (s: SummarySection): string[] =>
  s.items.map((it, i) => {
    const who = [it.owner, it.due].filter(Boolean).join(", ");
    const mark = s.style === "checklist" ? "- [ ] " : s.style === "numbered" ? `${i + 1}. ` : "- ";
    return `${mark}${it.text}${who ? ` — ${who}` : ""}`;
  });

export function docMarkdown(doc: SummaryDoc): string {
  if (doc.legacy) return summaryMarkdown(doc.legacy);
  const parts = doc.overview.trim() ? [["## " + t("요약"), "", doc.overview, ""]] : [];
  for (const s of doc.sections) if (s.items.length) parts.push([`## ${s.heading}`, "", ...sectionLines(s), ""]);
  return parts.flat().join("\n");
}

export interface PrintSummary {
  name: string;
  lead: string;
  sections: { title: string; style: SectionStyle; items: { text: string; meta: string; at: string | null }[] }[];
}

export function printSummary(doc: SummaryDoc, at: (ids: string[]) => string | null): PrintSummary {
  return {
    name: doc.name,
    lead: doc.overview,
    sections: doc.sections
      .filter((s) => s.items.length)
      .map((s) => ({ title: s.heading, style: s.style, items: s.items.map((i) => ({ text: i.text, meta: [i.owner, i.due].filter(Boolean).join(" · "), at: at(i.segment_ids) })) })),
  };
}

export interface SummarySpec {
  template?: string;
  custom?: { prompt: string; save_as?: string | null; key?: string | null };
  label: string;
  key: string | null;
}

export const templateSpec = (t: TemplateInfo): SummarySpec => ({ template: t.id, label: t.name, key: t.id });

export const specsFromPick = (picked: string[], templates: TemplateInfo[]): SummarySpec[] => templates.filter((t) => picked.includes(t.id)).map(templateSpec);

export const togglePick = (picked: string[], id: string): string[] => (picked.includes(id) ? picked.filter((p) => p !== id) : [...picked, id]);

export const summaryTabDocs = (docs: SummaryDoc[]): SummaryDoc[] => docs.filter((d) => d.key !== DEFAULT_KEY && d.key !== "minutes");

export const summaryTemplates = (templates: TemplateInfo[]): TemplateInfo[] => templates.filter((x) => x.id !== DEFAULT_KEY);

export const FALLBACK_SPEC: SummarySpec = { template: "brief", label: t("핵심 요약"), key: "brief" };

export function defaultPick(docs: SummaryDoc[], templates: TemplateInfo[]): string[] {
  const made = new Set(docs.map((d) => d.key));
  const next = templates.find((t) => t.builtin && !made.has(t.id));
  return [next?.id ?? DEFAULT_KEY];
}

export function pickLabel(picked: string[], templates: TemplateInfo[]): string {
  const known = templates.filter((x) => picked.includes(x.id));
  if (known.length === 0) return t("요약 유형 고르기");
  return known.length === 1 ? t("요약 유형: {name}", { name: known[0].name }) : t("요약 유형: {n}개 선택", { n: known.length });
}

export function rerunSpec(doc: SummaryDoc, templates: TemplateInfo[]): SummarySpec | null {
  if (doc.key === DEFAULT_KEY) return { label: doc.name, key: DEFAULT_KEY };
  if (doc.kind === "enhanced") return { template: doc.key, label: doc.name, key: doc.key };
  const t = templates.find((x) => x.id === doc.key);
  if (t) return templateSpec(t);
  if (!doc.prompt) return null;
  return { custom: { prompt: doc.prompt, key: doc.key.startsWith("c-") ? doc.key : null }, label: doc.name, key: doc.key.startsWith("c-") ? doc.key : null };
}

export interface CustomDraft {
  prompt: string;
  save: boolean;
  name: string;
}

export interface CustomCheck {
  ok: boolean;
  prompt: string | null;
  name: string | null;
}

export const PROMPT_EMPTY = t("요약 방법을 입력하세요.");
export const PROMPT_LONG = t("요약 방법은 {n}자까지 쓸 수 있습니다.", { n: MAX_PROMPT.toLocaleString("en-US") });
export const NAME_EMPTY = t("이름을 입력하세요.");
export const NAME_LONG = t("이름은 {n}자까지 쓸 수 있습니다.", { n: MAX_NAME });

const squash = (s: string) => s.split(/\s+/).filter(Boolean).join(" ");

export function checkCustom(d: CustomDraft): CustomCheck {
  const count = (s: string) => [...s].length;
  const prompt = d.prompt.trim();
  const name = squash(d.name);
  const promptErr = !prompt ? PROMPT_EMPTY : count(prompt) > MAX_PROMPT ? PROMPT_LONG : null;
  const nameErr = !d.save ? null : !name ? NAME_EMPTY : count(name) > MAX_NAME ? NAME_LONG : null;
  return { ok: !promptErr && !nameErr, prompt: promptErr, name: nameErr };
}

export function customSpec(d: CustomDraft): SummarySpec {
  const name = squash(d.name);
  const save = d.save && name ? name : null;
  return { custom: { prompt: d.prompt.trim(), save_as: save }, label: save ?? CUSTOM_NAME, key: null };
}

export const promptCounter = (prompt: string): string => `${[...prompt.trim()].length.toLocaleString("en-US")} / ${MAX_PROMPT.toLocaleString("en-US")}`;

export interface TemplateDraft {
  name: string;
  description: string;
  prompt: string;
}

export interface TemplateCheck {
  ok: boolean;
  name: string | null;
  description: string | null;
  prompt: string | null;
}

export function checkTemplate(d: TemplateDraft): TemplateCheck {
  const count = (s: string) => [...s].length;
  const name = squash(d.name);
  const nameErr = !name ? NAME_EMPTY : count(name) > MAX_NAME ? NAME_LONG : null;
  const descErr = count(squash(d.description)) > MAX_DESC ? t("설명은 {n}자까지 쓸 수 있습니다.", { n: MAX_DESC }) : null;
  const prompt = checkCustom({ prompt: d.prompt, save: false, name: "" }).prompt;
  return { ok: !nameErr && !descErr && !prompt, name: nameErr, description: descErr, prompt };
}

export const copyDraft = (tpl: TemplateInfo): TemplateDraft => ({ name: t("{name} (복사)", { name: [...tpl.name].slice(0, MAX_NAME - 5).join("") }), description: tpl.description, prompt: tpl.prompt });
