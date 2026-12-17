import { ProviderLogo } from "@/components/ui/provider-logo";
import { useEffect, useId, useRef, useState, type ReactNode } from "react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Row, Section } from "@/components/ui/section";
import { cn } from "@/components/ui/utils";
import { OK_TEXT } from "@/components/settings/tone";
import { api, errDetail, errText, type LlmSettings } from "./api";
import { PROVIDERS } from "./ask";
import { ConfirmDialog } from "./ConfirmDialog";
import { EmbeddingSection } from "./EmbeddingSettings";
import { ErrorDetail } from "./ErrorDetail";
import { t } from "./i18n";
import { errorView, isImeKey } from "./lib";
import { useCapabilities } from "./useCapabilities";
import {
  baseUrlWarning,
  chatModels,
  defaultBaseUrl,
  defaultModel,
  ENV_OVERRIDE_NOTE,
  formProblem,
  isLlmChoice,
  keyProblem,
  keyReady,
  KEY_CHANGED,
  LLM_CHOICES,
  normalizeBaseUrl,
  PRIVACY_NOTE,
  PROVIDER_NOTE,
  TEST_HINT,
  testOkText,
  toForm,
  toStored,
  type LlmForm,
} from "./llmKey";

type Msg = { text: string; detail: string | null; ok?: boolean };

const formOf = (s: LlmSettings, provider: string): LlmForm => toForm(provider, s.profiles[provider]?.base_url ?? "", s.profiles[provider]?.model ?? "");

const SERVICE =
  "inline-flex h-8 items-center gap-1.5 rounded-md border border-border bg-background px-2.5 text-[13px] font-medium outline-none transition-colors hover:bg-accent focus-visible:ring-2 focus-visible:ring-ring disabled:opacity-50 aria-pressed:border-ring aria-pressed:bg-ring/8 aria-pressed:ring-1 aria-pressed:ring-ring/40";
const FIELD = "w-72";

export function LlmKeySection({ searchActions, searchStatus }: { searchActions?: ReactNode; searchStatus?: ReactNode } = {}) {
  const [cfg, setCfg] = useState<LlmSettings | null>(null);
  const [form, setForm] = useState<LlmForm | null>(null);
  const [key, setKey] = useState("");
  const [msg, setMsg] = useState<Msg | null>(null);
  const [asking, setAsking] = useState(false);
  const [busy, setBusy] = useState(false);
  const [models, setModels] = useState<string[]>([]);
  const composing = useRef(false);
  const ids = { url: useId(), key: useId(), model: useId() };
  const { refresh: refreshCaps } = useCapabilities();

  const fail = (e: unknown) => setMsg({ text: errText(e), detail: errDetail(e) });
  const load = () =>
    api.llmSettings().then((s) => {
      setCfg(s);
      setForm((f) => f ?? formOf(s, s.default));
    }, fail);
  const changed = () => {
    window.dispatchEvent(new Event(KEY_CHANGED));
    void refreshCaps();
  };
  useEffect(() => void load(), []);

  if (!form || !cfg) {
    return (
      <Section title={t("AI 요약·질문")}>
        <div className="px-4 py-3 text-[13px] text-muted-foreground" role="status">
          {msg ? (
            <>
              {msg.text}
              <ErrorDetail detail={msg.detail} />
            </>
          ) : (
            t("불러오는 중…")
          )}
        </div>
      </Section>
    );
  }

  const info = PROVIDERS[form.provider];
  const choice = isLlmChoice(form.provider) ? form.provider : null;
  const saved = !!cfg.saved[form.provider];
  const isDefault = cfg.default === form.provider;
  const url = normalizeBaseUrl(form.baseUrl);
  const warning = "url" in url ? baseUrlWarning(url.url) : null;
  const urlText = "url" in url ? url.url : "";
  const ready = keyReady(form.provider, urlText || defaultBaseUrl(form.provider), saved);
  const change = (patch: Partial<LlmForm>) => setForm({ ...form, ...patch });

  const save = async (needModel = true): Promise<boolean> => {
    const problem = formProblem(form, needModel) ?? (key.trim() || !ready ? keyProblem(key) : null);
    if (problem) {
      setMsg({ text: problem, detail: null });
      return false;
    }
    const stored = toStored(form);
    try {
      await api.llmSettingsSave(form.provider, stored.baseUrl, stored.model);
      if (key.trim()) await api.llmKeySave(form.provider, key);
      if (key.trim() && cfg.registered.length === 0) await api.llmDefaultSave(form.provider);
      setKey("");
      changed();
      await load();
      return true;
    } catch (e) {
      fail(e);
      return false;
    }
  };

  const onSave = async () => {
    setBusy(true);
    setMsg(null);
    if (await save()) setMsg({ text: t("AI 공급자 설정을 저장했습니다."), detail: null, ok: true });
    setBusy(false);
  };

  const onTest = async () => {
    setBusy(true);
    setMsg({ text: t("연결을 확인하는 중…"), detail: null });
    try {
      if (!(await save())) return;
      const r = await api.llmTest(form.provider);
      if (r.ok) return setMsg({ text: testOkText(r), detail: null, ok: true });
      const v = errorView(r.message, r.code, t("연결하지 못했습니다"));
      setMsg({ text: v.text, detail: v.detail });
    } catch (e) {
      fail(e);
    } finally {
      setBusy(false);
    }
  };

  const remove = async () => {
    setBusy(true);
    try {
      await api.llmKeyDelete(form.provider);
      setAsking(false);
      setMsg({ text: t("API 키를 삭제했습니다."), detail: null });
      changed();
      await load();
    } catch (e) {
      setAsking(false);
      fail(e);
    } finally {
      setBusy(false);
    }
  };

  const select = (provider: string) => {
    setForm(formOf(cfg, provider));
    setKey("");
    setMsg(null);
    setModels([]);
  };

  const makeDefault = async () => {
    setBusy(true);
    try {
      await api.llmDefaultSave(form.provider);
      setMsg({ text: t("기본 AI 공급자를 {name}(으)로 바꿨습니다.", { name: info?.label ?? form.provider }), detail: null, ok: true });
      changed();
      await load();
    } catch (e) {
      fail(e);
    } finally {
      setBusy(false);
    }
  };

  const loadModels = async () => {
    setBusy(true);
    setMsg({ text: t("AI 모델 목록을 불러오는 중…"), detail: null });
    try {
      if (!(await save(false))) return;
      const r = await api.llmModels(form.provider);
      if (r.models.length > 0) {
        const list = chatModels(r.models);
        setModels(list);
        return setMsg({ text: t("AI 모델 {n}개를 불러왔습니다.", { n: list.length }), detail: null, ok: true });
      }
      const v = errorView(r.message, r.code, t("불러온 AI 모델이 없습니다"));
      setMsg({ text: v.text, detail: v.detail });
    } catch (e) {
      fail(e);
    } finally {
      setBusy(false);
    }
  };

  const model = defaultModel(form.provider);
  const label = info?.label ?? form.provider;
  return (
    <>
      <Section
        title={t("AI 요약·질문")}
        description={
          <>
            {PRIVACY_NOTE}
            {cfg.env_override && <span className="mt-1 block text-memo">{ENV_OVERRIDE_NOTE}</span>}
          </>
        }
      >
        <form
          className="divide-y divide-border"
          onSubmit={(e) => {
            e.preventDefault();
            void onSave();
          }}
        >
          <div className="px-4 py-3">
            <ul className="m-0 flex list-none flex-wrap gap-1.5 p-0" aria-label={t("AI 공급자")}>
              {LLM_CHOICES.map((p) => {
                const on = cfg.registered.includes(p);
                return (
                  <li key={p}>
                    <button type="button" className={SERVICE} aria-pressed={form.provider === p} disabled={busy} onClick={() => select(p)}>
                      <ProviderLogo provider={p} />
                      <span>
                        {PROVIDERS[p].label}
                        {p === "custom" ? " " + t("(OpenAI 호환)") : ""}
                      </span>
                      {on && (
                        <>
                          <span className={cn("size-1.5 rounded-full bg-current", OK_TEXT)} aria-hidden />
                          <span className="sr-only">{t("등록됨")}</span>
                        </>
                      )}
                      {on && cfg.default === p && <Badge>{t("기본")}</Badge>}
                    </button>
                  </li>
                );
              })}
            </ul>
            {choice && <p className="m-0 mt-2 text-xs leading-relaxed text-muted-foreground">{PROVIDER_NOTE[choice]}</p>}
          </div>
          <Row
            label={t("공급자 주소")}
            htmlFor={ids.url}
            hint={warning && <span className="text-memo">{warning}</span>}
            control={
              <Input
                id={ids.url}
                className={FIELD}
                type="text"
                name="llm-base-url"
                value={form.baseUrl}
                placeholder={defaultBaseUrl(form.provider) || "https://…/v1"}
                onChange={(e) => change({ baseUrl: e.target.value })}
                autoCapitalize="off"
                autoCorrect="off"
                spellCheck={false}
              />
            }
          />
          <Row
            label={t("{name} API 키", { name: label })}
            htmlFor={ids.key}
            control={
              <Input
                id={ids.key}
                className={FIELD}
                type="password"
                name="llm-api-key"
                value={key}
                placeholder={saved ? "••••••••" : "sk-…"}
                onChange={(e) => setKey(e.target.value)}
                onCompositionStart={() => (composing.current = true)}
                onCompositionEnd={() => (composing.current = false)}
                onKeyDown={(e) => {
                  if (e.key === "Enter" && isImeKey(e.nativeEvent, composing.current)) e.preventDefault();
                }}
                autoComplete="new-password"
                autoCapitalize="off"
                autoCorrect="off"
                spellCheck={false}
              />
            }
          />
          <Row
            label={t("AI 모델")}
            htmlFor={ids.model}
            control={
              <>
                <Input
                  id={ids.model}
                  className={FIELD}
                  type="text"
                  name="llm-model"
                  list="llm-model-list"
                  value={form.model}
                  placeholder={model || t("AI 모델 이름을 입력하세요")}
                  onChange={(e) => change({ model: e.target.value })}
                  autoCapitalize="off"
                  autoCorrect="off"
                  spellCheck={false}
                />
                <datalist id="llm-model-list">
                  {models.map((m) => (
                    <option key={m} value={m} />
                  ))}
                </datalist>
              </>
            }
          />
          <div className="flex flex-wrap items-center gap-1.5 bg-muted/50 px-3 py-2.5">
            <Button variant="ghost" size="sm" disabled={busy || !ready || isDefault} onClick={() => void makeDefault()}>
              {t("기본으로 사용")}
            </Button>
            <Button variant="ghost" size="sm" disabled={busy} onClick={() => void loadModels()}>
              {t("AI 모델 목록 불러오기")}
            </Button>
            <Button variant="ghost" size="sm" className="text-muted-foreground hover:text-destructive" disabled={busy || !saved} onClick={() => setAsking(true)}>
              {t("삭제")}
            </Button>
            <div className="ml-auto flex items-center gap-1.5">
              <Button variant="outline" size="sm" disabled={busy} title={TEST_HINT} onClick={() => void onTest()}>
                {t("연결 테스트")}
              </Button>
              <Button type="submit" size="sm" disabled={busy}>
                {t("저장")}
              </Button>
            </div>
          </div>
          {msg && (
            <div className={cn("px-4 py-2.5 text-xs leading-relaxed", msg.ok ? "text-foreground" : "text-muted-foreground")} role="status">
              {msg.text}
              <ErrorDetail detail={msg.detail} />
            </div>
          )}
        </form>
      </Section>
      <EmbeddingSection
        cfg={cfg}
        actions={searchActions}
        status={searchStatus}
        onChanged={async () => {
          changed();
          await load();
        }}
      />
      {asking && (
        <ConfirmDialog
          title={t("API 키를 삭제할까요?")}
          body={t("이 Mac에 저장된 {name} 키를 지웁니다. 키를 다시 등록하기 전에는 이 공급자로 요약과 질문을 쓸 수 없습니다.", { name: info?.label ?? "" })}
          cancelLabel={t("취소")}
          confirmLabel={t("삭제")}
          busy={busy}
          onCancel={() => setAsking(false)}
          onConfirm={() => void remove()}
        />
      )}
    </>
  );
}
