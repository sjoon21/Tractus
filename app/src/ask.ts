import table from "../../crates/tractus-llm/assets/providers.json";
import { t } from "./i18n";
import { exitMessage, exitSentence, fmtTime, isMemoLineId, JOB_ERROR, warningText } from "./lib";

export interface AskSource {
  meeting_id: string;
  title: string;
  date: string;
  segment_id: string;
  speaker: string | null;
  start: number;
  text: string;
  line?: number;
  source?: string;
}

export interface Citation {
  meeting_id: string;
  segment_id: string;
  start: number;
  line?: number;
  source?: string;
}

export type AskEvent =
  | { job: string; event: "stage"; stage: string }
  | { job: string; event: "sources"; sources: AskSource[] }
  | { job: string; event: "delta"; text: string }
  | { job: string; event: "done"; answer: string; citations: Citation[]; provider: string; model: string; scope?: AskScopeUsed }
  | { job: string; event: "error"; message: string; code?: string }
  | { job: string; event: "warning"; code: string; message: string }
  | { job: string; event: "exit"; code: number | null; stderr: string };

export interface AskScopeUsed {
  from?: string;
  to?: string;
  folder?: string;
  folder_name?: string;
  tag?: string[];
}

export type AskPhase = "starting" | "retrieve" | "answer" | "done" | "error" | "cancelled";

export interface AskState {
  phase: AskPhase;
  sources: AskSource[];
  answer: string;
  citations: Citation[];
  provider: string | null;
  model: string | null;
  error: string | null;
  errorCode: string | null;
  warning: string | null;
  scope?: AskScopeUsed;
}

export const START_ASK: AskState = { phase: "starting", sources: [], answer: "", citations: [], provider: null, model: null, error: null, errorCode: null, warning: null };

export const isAsking = (s: AskState): boolean => s.phase === "starting" || s.phase === "retrieve" || s.phase === "answer";

export function askReduce(s: AskState, ev: AskEvent): AskState {
  if (ev.event === "warning") return { ...s, warning: warningText(ev) };
  if (s.phase === "cancelled" && ev.event === "done") return askReduce({ ...s, phase: "answer" }, ev);
  if (!isAsking(s)) return s;
  switch (ev.event) {
    case "stage":
      return ev.stage === "retrieve" || ev.stage === "answer" ? { ...s, phase: ev.stage } : s;
    case "sources":
      return { ...s, sources: ev.sources };
    case "delta":
      return { ...s, phase: "answer", answer: s.answer + ev.text };
    case "done":
      return { ...s, phase: "done", answer: ev.answer, citations: ev.citations, provider: ev.provider, model: ev.model, scope: ev.scope };
    case "error":
      return { ...s, phase: "error", error: ev.message, errorCode: ev.code ?? null };
    case "exit":
      return { ...s, phase: "error", error: exitMessage(exitSentence(JOB_ERROR.ask, ev.code), ev.stderr) };
    default:
      return s;
  }
}

export type AnswerPart = { kind: "text"; text: string } | { kind: "cite"; meetingId: string | null; segId: string };

const ONE = String.raw`(?:[0-9A-Za-z]{26}#)?[sm]\d{4,}`;
const GROUP = new RegExp(String.raw`\[(${ONE}(?:\s*,\s*${ONE})*)\]`, "g");

const PARTIAL = /\[(?:[0-9A-Za-z]{0,26}#?[sm]?\d*\s*,\s*)*[0-9A-Za-z]{0,26}#?[sm]?\d*$/;

export function answerParts(raw: string): AnswerPart[] {
  const text = raw.replace(PARTIAL, "");
  const parts: AnswerPart[] = [];
  let last = 0;
  for (const m of text.matchAll(GROUP)) {
    if (m.index > last) parts.push({ kind: "text", text: text.slice(last, m.index) });
    for (const one of m[1].split(",")) {
      const [a, b] = one.trim().split("#");
      parts.push(b === undefined ? { kind: "cite", meetingId: null, segId: a } : { kind: "cite", meetingId: a, segId: b });
    }
    last = m.index + m[0].length;
  }
  if (last < text.length) parts.push({ kind: "text", text: text.slice(last) });
  return parts;
}

export function citeTarget(
  cite: { meetingId: string | null; segId: string },
  ctx: { meetingId?: string; citations: Citation[]; sources: AskSource[]; starts?: Map<string, number> },
): { meetingId: string; segId: string; t: number; line?: number } | null {
  const meetingId = cite.meetingId ?? ctx.meetingId;
  if (!meetingId) return null;
  const hit = [...ctx.citations, ...ctx.sources].find((c) => c.meeting_id === meetingId && c.segment_id === cite.segId);
  const t = hit?.start ?? (meetingId === ctx.meetingId ? ctx.starts?.get(cite.segId) : undefined) ?? (isMemoLineId(cite.segId) && hit ? 0 : undefined);
  return t === undefined ? null : { meetingId, segId: cite.segId, t, line: hit?.line };
}

export function citeLabel(sec: number, o: { date?: string; memo?: boolean; line?: number; tagged?: boolean } = {}): string {
  const m = /^\d{4}-(\d{2})-(\d{2})/.exec(o.date ?? "");
  const day = m ? `${Number(m[1])}/${Number(m[2])} ` : "";
  if (!o.memo) return `${day}${fmtTime(sec)}`;
  const where = !o.line ? t("메모") : o.tagged ? t("메모 {n}번째 줄", { n: o.line }) : t("{n}번째 줄", { n: o.line });
  return `${day}${where}`;
}

export function scopeLabel(s: AskScopeUsed | undefined): string | null {
  const md = (d?: string) => (d && /^\d{4}-\d{2}-\d{2}$/.test(d) ? `${Number(d.slice(5, 7))}/${Number(d.slice(8, 10))}` : "");
  const parts = [
    s?.folder === "none" ? t("폴더 없음") : s?.folder ? t("‘{name}’ 폴더", { name: s.folder_name ?? "" }) : "",
    (s?.tag ?? []).map((x) => `#${x}`).join(" "),
    s?.from || s?.to ? `${md(s.from)}–${md(s.to)}` : "",
  ].filter(Boolean);
  return parts.length ? t("검색 범위: {scope}", { scope: parts.join(" · ") }) : null;
}

export const askFolder = (picked: string, folderIds: readonly string[]): string =>
  (picked === "none" && folderIds.length > 0) || folderIds.includes(picked) ? picked : "";

export const isTaggedMemo = (c: { segment_id: string; source?: string }): boolean => c.source === "memo" || isMemoLineId(c.segment_id);

export const isMemoCite = (c: { segment_id: string; source?: string }, memoNote: boolean): boolean => memoNote || isTaggedMemo(c);

export const isNoteGone = (known: ReadonlySet<string> | null | undefined, meetingId: string): boolean => !!known && !known.has(meetingId);

export type ChatMessage = { role: "user" | "assistant"; content: string };
export const HISTORY_TURNS = 6;
export const HISTORY_CHARS = 12_000;

export function trimHistory(msgs: ChatMessage[]): ChatMessage[] {
  let out = msgs.slice(-HISTORY_TURNS);
  const size = (m: ChatMessage[]) => m.reduce((n, x) => n + x.content.length, 0);
  while (out.length && (size(out) > HISTORY_CHARS || out[0].role !== "user")) out = out.slice(1);
  return out;
}

export const historyFromEntries = (entries: { question: string; answer: string }[]): ChatMessage[] =>
  entries.flatMap((e) => [
    { role: "user" as const, content: e.question },
    { role: "assistant" as const, content: e.answer },
  ]);

export const turnsHistory = (turns: { question: string; state: AskState }[]): ChatMessage[] =>
  historyFromEntries(turns.filter((x) => x.state.phase === "done").map((x) => ({ question: x.question, answer: x.state.answer })));

export interface LlmConfig {
  provider: string | null;
  model: string | null;
  local_only: boolean;
  host?: string | null;
  name?: string | null;
}

export type ProviderGroup = "key" | "account" | "local" | "server" | "cli";

export interface ProviderInfo {
  label: string;
  group: ProviderGroup;
  key: "required" | "optional" | "unless_local";
  model: string | null;
  url: string | null;
}

const LABEL: Record<string, string> = { custom: t("직접 입력"), "gemma-local": t("이 Mac의 AI") };

export const CHATGPT = "chatgpt";

export const PROVIDERS: Record<string, ProviderInfo> = Object.fromEntries(
  table.map((p) => [p.id, { label: LABEL[p.id] ?? p.label, group: p.group as ProviderGroup, key: p.key as ProviderInfo["key"], model: p.model, url: p.base_url || null }]),
);

export const isAddedServer = (id: string): boolean => /^custom-[a-z0-9]{1,26}$/.test(id);

export const providerInfo = (id: string): ProviderInfo | undefined => (Object.hasOwn(PROVIDERS, id) ? PROVIDERS[id] : isAddedServer(id) ? PROVIDERS.custom : undefined);

export function isLoopbackHost(host: string): boolean {
  const h = host.toLowerCase().replace(/^\[([^\]]*)\](:\d+)?$/, "$1").replace(/^([^:]*):\d+$/, "$1");
  return h === "localhost" || h === "127.0.0.1" || h === "::1";
}

export function sendNotice(c: LlmConfig): { text: string; warn: boolean } {
  if (!c.provider) return { text: t("AI 공급자가 설정되지 않았습니다. 설정에서 API 키를 등록하세요"), warn: true };
  const p = providerInfo(c.provider);
  if (!p) return { text: t("알 수 없는 AI 공급자입니다: {provider}", { provider: c.provider }), warn: true };
  const service = c.name || p.label;
  const host = c.host ?? (p.url ? new URL(p.url).host : null);
  const model = c.model || p.model;
  const cloud = c.provider === "ollama" && /[:-]cloud$/.test(model ?? "");
  const local = !cloud && host !== null && isLoopbackHost(host);
  if (c.local_only && !local) return { text: t("로컬 전용 모드라 외부 AI 공급자({service})로 보내지 않습니다", { service }), warn: true };
  if (!model) return { text: t("설정에서 {service}의 AI 모델을 지정하세요", { service }), warn: true };
  if (c.provider === CHATGPT) return { text: t("질문과 관련 대화 일부가 ChatGPT({model})로 전송됩니다. ChatGPT 요금제를 사용합니다", { model }), warn: false };
  return local
    ? { text: t("질문과 관련 대화 일부를 이 Mac의 AI({model})가 처리합니다", { model }), warn: false }
    : host && !cloud
      ? { text: t("질문과 관련 대화 일부가 {service}({model})로 전송됩니다. 보내는 곳: {host}", { service, model, host }), warn: false }
      : { text: t("질문과 관련 대화 일부가 {service}({model})로 전송됩니다", { service, model }), warn: false };
}
