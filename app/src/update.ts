import type { Update } from "@tauri-apps/plugin-updater";
import { t } from "./i18n";
import { isWindows } from "./platform";

export const START_DELAY_MS = 10_000;

export const CHECK_LABEL = t("업데이트 확인");
export const INSTALL_LABEL = t("업데이트 설치");
export const RELAUNCH_LABEL = t("다시 열기");
export const OPEN_SETTINGS_LABEL = t("설정 열기");
export const RELAUNCH_WAIT = t("녹음·변환이 끝난 뒤 누르세요.");
export const REPO_NOTE = t("저장소에서 만든 앱은 scripts/update.sh로 업데이트합니다.");
export const WINDOWS_NOTE = t("Windows 판은 아직 앱 안에서 업데이트하지 않습니다. 새 버전은 소개 사이트에서 받으세요.");
export const noUpdateNote = (windows = isWindows()): string => (windows ? WINDOWS_NOTE : REPO_NOTE);

export const NOTES_LABEL = t("릴리스 노트 보기");

export function notesVersion(s: UpdateState, current: string | null): string | null {
  return s.phase === "found" || s.phase === "downloading" || s.phase === "installed" ? s.version : current;
}

export const versionLine = (v: string | null): string => (v ? t("지금 버전 {version}", { version: v }) : t("지금 버전을 읽는 중…"));
export const newVersionToast = (version: string): string => t("새 버전이 있습니다: {version}", { version });

export const NEW_VERSION_DIALOG = {
  title: (version: string) => t("새 버전이 나왔습니다: {version}", { version }),
  open: INSTALL_LABEL,
  later: t("나중에"),
};

export const UPDATE_SECTION_ID = "settings-update";

export const SEEN_KEY = "tractus.update.seen";

export function updateNotice(version: string | null, seen: string | null, busy: boolean): "dialog" | "toast" | null {
  if (!version) return null;
  return busy || seen === version ? "toast" : "dialog";
}

type Store = Pick<Storage, "getItem" | "setItem">;
const localStore = (): Store | null => {
  try {
    return window.localStorage;
  } catch {
    return null;
  }
};

export function seenVersion(store: Store | null = localStore()): string | null {
  try {
    return store?.getItem(SEEN_KEY) ?? null;
  } catch {
    return null;
  }
}

export function markSeen(version: string, store: Store | null = localStore()): void {
  try {
    store?.setItem(SEEN_KEY, version);
  } catch {
  }
}

export type UpdateState =
  | { phase: "idle" }
  | { phase: "checking" }
  | { phase: "latest" }
  | { phase: "found"; version: string; notes: string | null }
  | { phase: "downloading"; version: string; done: number; total: number | null }
  | { phase: "installed"; version: string }
  | { phase: "error"; text: string; detail: string | null };

export const IDLE_UPDATE: UpdateState = { phase: "idle" };

export type DownloadEvent = { event: "Started"; data: { contentLength?: number } } | { event: "Progress"; data: { chunkLength: number } } | { event: "Finished" };

export type UpdateEvent =
  | { type: "check" }
  | { type: "latest" }
  | { type: "found"; version: string; body?: string | null }
  | { type: "install" }
  | { type: "download"; event: DownloadEvent }
  | { type: "installed" }
  | { type: "fail"; error: unknown };

export function updateReduce(s: UpdateState, ev: UpdateEvent): UpdateState {
  switch (ev.type) {
    case "check":
      return { phase: "checking" };
    case "latest":
      return { phase: "latest" };
    case "found":
      return { phase: "found", version: ev.version, notes: noteExcerpt(ev.body) };
    case "install":
      return s.phase === "found" ? { phase: "downloading", version: s.version, done: 0, total: null } : s;
    case "download": {
      if (s.phase !== "downloading") return s;
      const e = ev.event;
      if (e.event === "Started") return { ...s, total: e.data.contentLength ?? null };
      if (e.event === "Progress") return { ...s, done: s.done + e.data.chunkLength };
      return s.total === null ? s : { ...s, done: s.total };
    }
    case "installed":
      return s.phase === "downloading" || s.phase === "found" ? { phase: "installed", version: s.version } : s;
    case "fail":
      return { phase: "error", ...updateErrorView(ev.error, s.phase) };
  }
}

const NOTE_LINES = 3;
const NOTE_CHARS = 200;

export function noteExcerpt(body: string | null | undefined): string | null {
  const lines = (body ?? "")
    .split("\n")
    .map((l) => l.trim())
    .filter(Boolean);
  if (lines.length === 0) return null;
  const text = lines.slice(0, NOTE_LINES).join("\n");
  const cut = lines.length > NOTE_LINES || text.length > NOTE_CHARS;
  return cut ? `${text.slice(0, NOTE_CHARS).trimEnd()}…` : text;
}

export function progressPct(done: number, total: number | null): number | null {
  if (total === null || total <= 0) return null;
  return Math.min(100, Math.floor((done / total) * 100));
}

export function updateText(s: UpdateState): string | null {
  switch (s.phase) {
    case "idle":
      return null;
    case "checking":
      return t("확인 중…");
    case "latest":
      return t("최신입니다.");
    case "found":
      return t("새 버전 {version}", { version: s.version });
    case "downloading": {
      const pct = progressPct(s.done, s.total);
      return pct === null ? t("받는 중…") : t("받는 중 {pct}%", { pct });
    }
    case "installed":
      return t("설치가 끝났습니다. 다시 열면 새 버전으로 시작합니다.");
    case "error":
      return s.text;
  }
}

const CONNECTION_TEXT = t("업데이트 서버에 연결하지 못했습니다. 인터넷 연결을 확인하세요.");
const SIGNATURE_TEXT = t("받은 파일의 서명이 맞지 않아 설치하지 않았습니다. 다시 받아 보세요.");
const CHECK_FAILED = t("업데이트를 확인하지 못했습니다.");
const INSTALL_FAILED = t("업데이트를 설치하지 못했습니다.");

export function updateErrorView(error: unknown, phase: UpdateState["phase"]): { text: string; detail: string | null } {
  const raw = error instanceof Error ? error.message : String(error ?? "");
  const lower = raw.toLowerCase();
  const detail = raw.trim() || null;
  if (/signature|minisign|pubkey|public key/.test(lower)) return { text: SIGNATURE_TEXT, detail };
  if (/request|network|connect|timed? ?out|dns|fetch|resolve/.test(lower)) return { text: CONNECTION_TEXT, detail };
  return { text: phase === "downloading" || phase === "installed" ? INSTALL_FAILED : CHECK_FAILED, detail };
}

export const remembered: { state: UpdateState; update: Update | null } = { state: IDLE_UPDATE, update: null };
