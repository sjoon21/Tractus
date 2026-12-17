import "pretendard/dist/web/variable/pretendardvariable-dynamic-subset.css";
import "./theme.css";
import { invoke } from "@tauri-apps/api/core";
import { setLang, setLangPref, type Lang, type LangPref } from "./i18n";

async function start() {
  const { pref, lang } = await invoke<{ pref: LangPref; lang: Lang }>("ui_lang").catch(() => ({ pref: "system" as LangPref, lang: "ko" as Lang }));
  setLangPref(pref);
  setLang(lang, lang === "en" ? (await import("./en")).EN : {});
  const [{ createRoot }, { initTheme }, { App }, { PanelsProvider }, { ErrorBoundary }] = await Promise.all([import("react-dom/client"), import("./themePref"), import("./App"), import("./PanelToggle"), import("./ErrorBoundary")]);
  initTheme();
  createRoot(document.getElementById("root")!).render(
    <ErrorBoundary>
      <PanelsProvider>
        <App />
      </PanelsProvider>
    </ErrorBoundary>,
  );
}

void start();
