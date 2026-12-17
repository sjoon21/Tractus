import { useCallback, useEffect, useState } from "react";
import { Check, ChevronDown } from "lucide-react";
import { MENU, MENU_ITEM } from "@/components/menu";
import { cn } from "@/components/ui/utils";
import { Popover } from "./Popover";
import { ProviderLogo } from "@/components/ui/provider-logo";
import { api } from "./api";
import { t } from "./i18n";
import { providerInfo } from "./ask";
import { KEY_CHANGED, pickService, providerDisplayName, readChoice, showServicePicker, writeChoice, type LlmFeature } from "./llmKey";

export interface LlmServices {
  provider: string | null;
  registered: string[];
  fixed: boolean;
  models: Record<string, string>;
  baseUrls: Record<string, string>;
  names: Record<string, string>;
  providerLabel: string | null;
  show: boolean;
  loaded: boolean;
  choose: (provider: string) => void;
}

const CHOICE_CHANGED = "tractus:llm-choice-changed";

export function useLlmServices(feature: LlmFeature): LlmServices {
  const [info, setInfo] = useState<{
    registered: string[];
    def: string;
    fixed: boolean;
    models: Record<string, string>;
    baseUrls: Record<string, string>;
    names: Record<string, string>;
  } | null>(null);
  const [remembered, setRemembered] = useState<string | null>(() => readChoice(feature));
  const [loaded, setLoaded] = useState(false);
  useEffect(() => {
    const load = () =>
      void api.llmSettings().then(
        (s) =>
          setInfo({
            registered: s.registered,
            def: s.default,
            fixed: s.provider_fixed,
            models: Object.fromEntries(Object.entries(s.profiles ?? {}).map(([k, v]) => [k, v.model])),
            baseUrls: Object.fromEntries(Object.entries(s.profiles ?? {}).map(([k, v]) => [k, v.base_url ?? ""])),
            names: Object.fromEntries(Object.entries(s.profiles ?? {}).map(([k, v]) => [k, v.name ?? ""])),
          }),
        () => setInfo(null),
      ).finally(() => setLoaded(true));
    load();
    window.addEventListener(KEY_CHANGED, load);
    return () => window.removeEventListener(KEY_CHANGED, load);
  }, []);
  useEffect(() => {
    const follow = () => setRemembered(readChoice(feature));
    window.addEventListener(CHOICE_CHANGED, follow);
    return () => window.removeEventListener(CHOICE_CHANGED, follow);
  }, [feature]);
  const choose = useCallback(
    (provider: string) => {
      writeChoice(feature, provider);
      setRemembered(provider);
      window.dispatchEvent(new Event(CHOICE_CHANGED));
    },
    [feature],
  );
  if (!info || info.fixed) {
    return {
      provider: null,
      registered: [],
      fixed: !!info?.fixed,
      models: {},
      baseUrls: {},
      names: {},
      providerLabel: null,
      show: false,
      loaded,
      choose,
    };
  }
  const provider = pickService(info.registered, info.def, remembered);
  const providerLabel = info.registered.includes(provider)
    ? providerDisplayName(provider, info.baseUrls[provider], null, info.names[provider])
    : null;
  return {
    provider,
    registered: info.registered,
    fixed: false,
    models: info.models,
    baseUrls: info.baseUrls,
    names: info.names,
    providerLabel,
    show: showServicePicker(info.registered, info.fixed),
    loaded,
    choose,
  };
}

const label = (services: LlmServices, p: string) => providerDisplayName(p, services.baseUrls[p], null, services.names[p]) ?? "";
const modelOf = (services: LlmServices, p: string) => services.models[p] || providerInfo(p)?.model || "";

const Mark = ({ p }: { p: string }) => <ProviderLogo provider={p} />;

export function LlmServicePicker({ services, disabled, className }: { services: LlmServices; disabled?: boolean; className?: string }) {
  const [anchor, setAnchor] = useState<HTMLElement | null>(null);
  if (!services.show) return null;
  const now = services.provider ?? "";
  return (
    <>
      <button
        type="button"
        className={cn(
          "inline-flex h-7 min-w-0 items-center gap-1.5 rounded-md px-1.5 text-xs font-medium text-muted-foreground outline-none transition-colors hover:bg-accent hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring disabled:opacity-45 aria-expanded:bg-accent aria-expanded:text-foreground",
          className,
        )}
        aria-label={t("AI 공급자: {name}", { name: label(services, now) })}
        aria-haspopup="menu"
        aria-expanded={!!anchor}
        disabled={disabled}
        onClick={(e) => setAnchor((a) => (a ? null : e.currentTarget))}
      >
        <Mark p={now} />
        <span className="truncate">{label(services, now)}</span>
        <ChevronDown className="size-3.5 shrink-0 opacity-60" aria-hidden />
      </button>
      {anchor && (
        <Popover anchor={anchor} label={t("AI 공급자")} align="start" onClose={() => setAnchor(null)}>
          {(close) => (
            <div className={cn(MENU, "border-0 p-0 shadow-none")} role="none">
              {services.registered.map((p, i) => (
                <button
                  key={p}
                  type="button"
                  role="menuitemradio"
                  aria-checked={p === now}
                  autoFocus={p === now || (!now && i === 0)}
                  className={cn(MENU_ITEM, "h-auto py-1.5")}
                  onKeyDown={(e) => {
                    const items = [...(e.currentTarget.parentElement?.querySelectorAll<HTMLElement>("[role=menuitemradio]") ?? [])];
                    const at = items.indexOf(e.currentTarget);
                    const to = e.key === "ArrowDown" ? (at + 1) % items.length : e.key === "ArrowUp" ? (at - 1 + items.length) % items.length : -1;
                    if (to < 0) return;
                    e.preventDefault();
                    items[to]?.focus();
                  }}
                  onClick={() => {
                    services.choose(p);
                    close(true);
                  }}
                >
                  <Mark p={p} />
                  <span className="flex min-w-0 flex-1 flex-col">
                    <span className="truncate">{label(services, p)}</span>
                    {modelOf(services, p) && <span className="truncate text-[11px] text-subtle-foreground">{modelOf(services, p)}</span>}
                  </span>
                  <Check className={cn("size-4 shrink-0", p === now ? "opacity-100" : "opacity-0")} aria-hidden />
                </button>
              ))}
            </div>
          )}
        </Popover>
      )}
    </>
  );
}
