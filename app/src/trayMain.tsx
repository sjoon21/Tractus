import "pretendard/dist/web/variable/pretendardvariable-dynamic-subset.css";
import "./theme.css";
import { invoke } from "@tauri-apps/api/core";
import { setLang, type Lang } from "./i18n";

async function start() {
  const { lang } = await invoke<{ lang: Lang }>("ui_lang").catch(() => ({ lang: "ko" as Lang }));
  setLang(lang, lang === "en" ? (await import("./en")).EN : {});
  const [{ createRoot }, { initTheme }, { TrayPopover }] = await Promise.all([import("react-dom/client"), import("./themePref"), import("./TrayPopover")]);
  initTheme();
  createRoot(document.getElementById("root")!).render(<TrayPopover />);
}

void start();
