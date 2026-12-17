import { isLoopbackHost, PROVIDERS } from "./ask";
import { errorView, JOB_ERROR } from "./lib";
import { t } from "./i18n";

export const LLM_CHOICES = ["upstage", "openai", "claude", "gemini", "custom"] as const;
export type LlmChoice = (typeof LLM_CHOICES)[number];
export const isLlmChoice = (id: string): id is LlmChoice => (LLM_CHOICES as readonly string[]).includes(id);

export const KEY_MIN = 5;
export const KEY_MAX = 200;

export function keyProblem(raw: string): string | null {
  const key = raw.trim();
  if (!key) return t("API 키를 입력하세요.");
  const len = [...key].length;
  if (len < KEY_MIN || len > KEY_MAX) return t("API 키는 {min}자에서 {max}자 사이여야 합니다.", { min: KEY_MIN, max: KEY_MAX });
  if (/[\s\p{Cc}]/u.test(key)) return t("API 키 중간에 공백이나 줄바꿈이 있습니다. 키만 그대로 붙여 넣으세요.");
  if (!/^[\x21-\x7e]+$/.test(key)) return t("API 키에 영문·숫자·기호가 아닌 글자가 있습니다. 키만 그대로 붙여 넣으세요.");
  return null;
}

export const KEY_ERROR_CODE = "llm_config";

export const SETTINGS_FIX_CODES: readonly string[] = [KEY_ERROR_CODE, "llm_auth", "llm_model"];

export const PROVIDER_ERROR_CODES: readonly string[] = ["llm_auth", "llm_model", "llm_rate", "llm_busy", "llm_conn", "llm_api"];

const KEY_MISSING = {
  summarize: t("AI 키가 없어 요약할 수 없습니다. 설정에서 API 키를 등록하세요."),
  ask: t("AI 키가 없어 답변할 수 없습니다. 설정에서 API 키를 등록하세요."),
  polish: t("AI 키가 없어 교정할 수 없습니다. 설정에서 API 키를 등록하세요."),
} as const;

export function hostOfUrl(url: string | null | undefined): string | null {
  if (!url) return null;
  try {
    return new URL(url).host || null;
  } catch {
    return null;
  }
}

export function providerDisplayName(provider: string | null | undefined, baseUrl?: string | null, host?: string | null): string | null {
  if (!provider) return null;
  const label = PROVIDERS[provider]?.label ?? provider;
  if (provider === "custom") {
    const h = host || hostOfUrl(baseUrl);
    if (h) return `${label} · ${h}`;
  }
  return label;
}

export function llmErrorView(
  kind: keyof typeof KEY_MISSING,
  message: string | null,
  code: string | null | undefined,
  providerName?: string | null,
): { text: string; detail: string | null; settings: boolean } {
  const v = errorView(message, code, JOB_ERROR[kind]);
  const settings = !!code && SETTINGS_FIX_CODES.includes(code);
  const baseText = code === KEY_ERROR_CODE ? KEY_MISSING[kind] : v.text;
  const text =
    providerName && code && PROVIDER_ERROR_CODES.includes(code)
      ? baseText + " (" + t("AI 공급자: {name}", { name: providerName }) + ")"
      : baseText;
  return { ...v, text, settings };
}

export const KEY_CHANGED = "tractus:llm-key-changed";

export const OPEN_SETTINGS = "tractus:open-settings";
export const requestSettings = () => window.dispatchEvent(new Event(OPEN_SETTINGS));


export const defaultBaseUrl = (provider: string): string => PROVIDERS[provider]?.url ?? "";

export const defaultModel = (provider: string): string => PROVIDERS[provider]?.model ?? "";

export const URL_BAD = t("공급자 주소는 http:// 또는 https://로 시작하는 올바른 주소여야 합니다.");
export const URL_CREDENTIALS = t("공급자 주소에 사용자 이름이나 비밀번호를 넣을 수 없습니다. API 키는 따로 입력하세요.");

export function normalizeBaseUrl(raw: string): { url: string } | { problem: string } {
  const text = raw.trim();
  if (!text) return { url: "" };
  if (/[\s\\\p{Cc}]/u.test(text) || !/^https?:\/\//i.test(text)) return { problem: URL_BAD };
  let u: URL;
  try {
    u = new URL(text);
  } catch {
    return { problem: URL_BAD };
  }
  if (u.username || u.password || /^https?:\/\/[^/?#]*@/i.test(text)) return { problem: URL_CREDENTIALS };
  if (!u.hostname) return { problem: URL_BAD };
  return { url: text.replace(/\/+$/, "") };
}

export function isLoopbackUrl(url: string): boolean {
  try {
    return isLoopbackHost(new URL(url).host);
  } catch {
    return false;
  }
}

export const HTTP_WARNING = t("https가 아닌 주소입니다. 키와 대화 내용이 암호화되지 않은 채 전송됩니다.");

export function baseUrlWarning(url: string): string | null {
  return /^http:\/\//i.test(url) && !isLoopbackUrl(url) ? HTTP_WARNING : null;
}

export const URL_REQUIRED = t("공급자 주소를 입력하세요.");
export const MODEL_REQUIRED = t("AI 모델 이름을 입력하세요.");
export const MODEL_BAD = t("AI 모델 이름에는 공백이나 줄바꿈을 넣을 수 없고 200자까지 쓸 수 있습니다.");

export interface LlmForm {
  provider: string;
  baseUrl: string;
  model: string;
}

export function formProblem(f: LlmForm, needModel = true): string | null {
  if (!isLlmChoice(f.provider)) return t("알 수 없는 AI 공급자입니다: {name}", { name: f.provider });
  const url = normalizeBaseUrl(f.baseUrl);
  if ("problem" in url) return url.problem;
  if (f.provider === "custom" && !url.url) return URL_REQUIRED;
  const model = f.model.trim();
  if (needModel && !model && !defaultModel(f.provider)) return MODEL_REQUIRED;
  if ([...model].length > 200 || /[\s\p{Cc}]/u.test(model)) return MODEL_BAD;
  return null;
}

export function toStored(f: LlmForm): { baseUrl: string; model: string } {
  const url = normalizeBaseUrl(f.baseUrl);
  const base = "url" in url ? url.url : "";
  const model = f.model.trim();
  return { baseUrl: base === defaultBaseUrl(f.provider) ? "" : base, model: model === defaultModel(f.provider) ? "" : model };
}

export const toForm = (provider: string, storedBase: string, storedModel: string): LlmForm => ({ provider, baseUrl: storedBase || defaultBaseUrl(provider), model: storedModel });

export const keyReady = (provider: string, baseUrl: string, saved: boolean): boolean => saved || (provider === "custom" && isLoopbackUrl(baseUrl));

export const PROVIDER_NOTE: Record<LlmChoice, string> = {
  upstage: t("키는 console.upstage.ai에서 받을 수 있습니다."),
  openai: t("키는 platform.openai.com에서 받을 수 있습니다."),
  claude: t("키는 console.anthropic.com에서 받을 수 있습니다."),
  gemini: t("키는 aistudio.google.com에서 받을 수 있습니다."),
  custom: t("OpenAI 호환 공급자(OpenRouter, Ollama 등)의 주소와 키를 입력합니다."),
};

const NOT_CHAT = /embed|tts|image|imagen|veo|aqa|whisper|moderation|transcribe|dall-e|realtime|rerank|audio|speech/i;
export const chatModels = (ids: readonly string[]): string[] => {
  const chat = ids.filter((id) => !NOT_CHAT.test(id));
  return chat.length > 0 ? chat : [...ids];
};

export const PRIVACY_NOTE = t("요약·질문할 때 노트 내용이 선택한 AI 공급자로 전송됩니다. 키는 이 Mac에만 저장됩니다.");
export const ENV_OVERRIDE_NOTE = t("셸이나 .env의 설정이 이 화면보다 먼저 적용되고 있습니다.");
export const TEST_HINT = t("연결 테스트는 입력한 내용을 먼저 저장합니다.");

export const testOkText = (r: { host: string | null; latency_ms: number | null; empty?: boolean }): string => (r.empty ? t("응답을 받았습니다") : t("연결되었습니다")) + `${r.host ? ` (${r.host}${r.latency_ms !== null ? `, ${r.latency_ms}ms` : ""})` : ""}`;

export type LlmFeature = "summary" | "ask";
const choiceKey = (f: LlmFeature) => `tractus:llm-choice:${f}`;

export function readChoice(f: LlmFeature): string | null {
  try {
    return localStorage.getItem(choiceKey(f));
  } catch {
    return null;
  }
}

export function writeChoice(f: LlmFeature, provider: string): void {
  try {
    localStorage.setItem(choiceKey(f), provider);
  } catch {
  }
}

export const pickService = (registered: readonly string[], def: string, remembered: string | null): string => (remembered && registered.includes(remembered) ? remembered : def);

export const showServicePicker = (registered: readonly string[], fixed: boolean): boolean => !fixed && registered.length > 1;

export type EmbeddingChoice = "kure" | "qwen";
export const EMBED_LABEL = t("스마트 검색 엔진");
export const EMBED_OPTIONS: Record<EmbeddingChoice, string> = {
  kure: t("KURE-v3 (한국어 특화 · 추천)"),
  qwen: t("Qwen3-Embedding 0.6B (경량 · 다국어)"),
};
export const EMBED_NOT_INSTALLED = t("미설치");
export const EMBED_NOTE = t("이 Mac에서 처리합니다. 엔진을 바꾸면 기존 노트의 스마트 검색 정보를 새로 만듭니다.");
export const EMBED_SINGLE_NOTE = t("이 Mac에서 KURE-v3로 처리합니다.");
export const EMBED_NONE_INSTALLED = t("설치된 스마트 검색 엔진이 없어 단어 일치로만 찾습니다.");
export const EMBED_CONFIRM = {
  title: t("스마트 검색 엔진을 바꿀까요?"),
  body: t("엔진을 바꾸면 기존 노트의 스마트 검색 정보를 새 엔진으로 다시 만듭니다. 다시 만드는 동안에는 단어 일치로만 찾습니다."),
  cancel: t("취소"),
  confirm: t("엔진 바꾸기"),
} as const;
export const EMBED_SAVED: Record<EmbeddingChoice, string> = {
  kure: t("스마트 검색 엔진을 KURE-v3로 바꿨습니다. 검색 정보를 새로 만듭니다."),
  qwen: t("스마트 검색 엔진을 Qwen3-Embedding 0.6B로 바꿨습니다. 검색 정보를 새로 만듭니다."),
};
