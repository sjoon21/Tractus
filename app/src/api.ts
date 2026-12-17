import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useCallback, useEffect, useRef, useState } from "react";
import type { AfterRecord } from "./afterRecord";
import type { Citation, ChatMessage, LlmConfig } from "./ask";
import type { DoctorReport } from "./caps";
import type { ModelsList } from "./models";
import { clockAt, resumedStartMs, type ClockAnchor } from "./pause";
import type { Folder, MetaPatch, NoteMeta, SortKey, SortOrder } from "./organize";
import { parseShown, type Minutes } from "./minutes";
import { markdownToHtml } from "./richCopy";
import type { PolishSuggestion } from "./polish";
import { parseSummaryDocs, type TemplateInfo } from "./summaries";
import type { TrayWire } from "./tray";
import { APP_ERROR, DetailedError, IDLE_JOB, splitMessage, IDLE_LIVE, IDLE_REC, jobReduce, liveReduce, parseToolResult, recFlags, recReduce, type RecCommand, type RecMode, type JobEvent, type JobState, type LiveEvent, type LiveState, type Memo, type NoteMemo, type RecEvent, type RecState, type Segment, type Speakers, type TextEdit } from "./lib";

export type { JobState, LiveState, RecState } from "./lib";

export interface MeetingInfo {
  id: string;
  dir: string;
  title: string;
  created_at: string;
  duration_sec: number;
  segments: number;
  has_summary: boolean;
  kind?: "recording" | "memo";
  favorite?: boolean;
  tags?: string[];
  folder?: string | null;
  updated_at?: string;
  state?: "recorded" | null;
  tracks_bytes?: number;
  sample?: boolean;
  event?: { id?: string; title: string; start: string };
}

export interface Summary {
  summary: string;
  topics: { title: string; segment_ids: string[] }[];
  decisions: { text: string; segment_ids: string[] }[];
  action_items: { task: string; owner: string | null; due: string | null; segment_ids: string[] }[];
  provider: string | null;
  model: string | null;
}

export interface MeetingDetail {
  info: MeetingInfo;
  segments: Segment[];
  speakers: Speakers;
  summary: Summary | null;
  memos: Memo[];
  body: string | null;
  note_memo: NoteMemo | null;
  audio_path: string | null;
  attendees?: string[];
  polish?: PolishSuggestion[];
}

export interface CalendarEvent {
  id: string;
  title: string;
  start: string;
  end: string;
  calendar: string;
  attendees: string[];
}

export type CalendarAccess = "granted" | "denied" | "undetermined" | "restricted" | "write_only";

export interface CalendarStatus {
  enabled: boolean;
  access: CalendarAccess;
  calendars: { id: string; title: string; source: string }[];
  hidden: string[];
}

export type SpeakerEdit =
  | { op: "rename"; label: string; name: string }
  | { op: "set"; segment: string; label: string }
  | { op: "merge"; from: string; into: string }
  | { op: "dismiss"; label: string };

export interface VoicePerson {
  id: string;
  name: string;
  samples: number;
  created_at: string;
}

export interface VoiceList {
  people: VoicePerson[];
  needs_reenroll: boolean;
  model_present: boolean;
}

export interface PendingRecording {
  dir: string;
  started_at: string;
  duration: number | null;
  attach_to?: string | null;
}

export interface Settings {
  tractus_bin: string;
  rec_bin: string;
  home: string;
  models_dir: string;
  fake_recorder: boolean;
  rec_mode: string;
  live_captions: boolean;
  list_sort?: string;
  list_order?: string;
  checkup_done?: boolean;
  tray_enabled?: boolean;
  keep_in_tray?: boolean;
  mini_recorder?: boolean;
  mcp_live?: boolean;
  call_detect?: boolean;
  call_autostop?: boolean;
  after_record?: string;
  llm_default?: string;
  llm_profiles?: Record<string, LlmProfile>;
  embedding_model?: string;
  obsidian_vault?: string;
  obsidian_audio?: boolean;
  obsidian_auto?: boolean;
  asr_engine?: string;
}

export interface ObsidianSent {
  status: "created" | "updated" | "unchanged" | "edited";
  path: string;
  audio: string | null;
}

export interface LlmProfile {
  base_url: string;
  model: string;
  name?: string;
}

export interface AiAppLink {
  id: "claude-code" | "codex" | "claude-desktop";
  state: "missing" | "off" | "on" | "other" | "plugin";
  file: string;
  current: string | null;
}

export interface LocalAi {
  provider: string;
  models: string[];
}

export interface LlmSettings {
  default: string;
  profiles: Record<string, LlmProfile>;
  saved: Record<string, boolean>;
  registered: string[];
  env_override: boolean;
  provider_fixed: boolean;
  embedding_model: "kure" | "qwen";
  embedding_active: "kure" | "qwen" | null;
  embedding_installed: ("kure" | "qwen")[];
  embedding_available: ("kure" | "qwen")[];
  chatgpt_email?: string;
  local_only: boolean;
}

export interface LlmModelList {
  models: string[];
  code: string | null;
  message: string | null;
}

export interface LlmTestResult {
  ok: boolean;
  provider: string | null;
  model: string | null;
  host: string | null;
  latency_ms: number | null;
  empty?: boolean;
  code: string | null;
  message: string | null;
}

export interface SearchHit {
  meeting_id: string;
  title: string;
  date: string;
  segments: { id: string; time: string; text: string; cite: string; source?: string; line?: number }[];
  matched: string[];
}

export interface SearchResponse {
  query: string;
  vector_used: boolean;
  hits: SearchHit[];
}

export interface ChatEntry {
  question: string;
  answer: string;
  citations: Citation[];
  provider: string | null;
  model: string | null;
  created_at: string;
}

export interface AskArgs {
  job: string;
  meeting: string | null;
  from: string | null;
  to: string | null;
  folder?: string | null;
  question: string;
  history: ChatMessage[];
  provider?: string | null;
}

export interface McpStatus {
  home: string;
  meetings: number;
  indexed_chunks: number;
  vectors: number;
  vector_search: boolean;
  hint: string | null;
}

export const api = {
  listMeetings: () => invoke<MeetingInfo[]>("list_meetings"),
  listRecordings: () => invoke<PendingRecording[]>("list_recordings"),
  loadMeeting: (id: string) => invoke<MeetingDetail>("load_meeting", { id }),
  editSpeakers: (id: string, edit: SpeakerEdit) => invoke<MeetingDetail>("edit_speakers", { id, edit }),
  editSegments: (id: string, edits: TextEdit[]) => invoke<{ changed: number; meeting: MeetingDetail }>("edit_segments", { id, edits }),
  polishResolve: (id: string, ids: string[], accept: boolean) => invoke<{ changed: number; meeting: MeetingDetail }>("polish_resolve", { id, ids, accept }),
  voicesList: () => invoke<VoiceList>("voices_list"),
  voicesEnroll: (meeting: string, label: string, name: string) =>
    invoke<{ samples: number; meeting: MeetingDetail }>("voices_enroll", { meeting, label, name, consent: true }),
  voicesForget: (id: string) => invoke<number>("voices_forget", { id }),
  indexRefresh: () => invoke<boolean>("index_refresh"),
  setUiLang: (pref: "system" | "ko" | "en") => invoke<void>("set_ui_lang", { pref }),
  glossaryAdd: (terms: string[]) => invoke<{ added: number; skipped: number }>("glossary_add", { terms }),
  glossaryList: () => invoke<{ terms: string[]; max: number }>("glossary_list"),
  glossaryRemove: (terms: string[]) => invoke<{ removed: number }>("glossary_remove", { terms }),
  glossaryCorrections: () => invoke<[string, string][]>("glossary_corrections"),
  glossaryRename: (old: string, next: string) => invoke<{ changed: boolean }>("glossary_rename", { old, new: next }),
  templatesList: () => invoke<TemplateInfo[]>("templates_list"),
  templatesSave: (id: string | null, name: string, description: string, prompt: string) => invoke<TemplateInfo>("templates_save", { id, name, description, prompt }),
  templatesDelete: (id: string) => invoke<void>("templates_delete", { id }),
  summariesList: async (id: string) => parseSummaryDocs(await invoke<unknown[]>("summaries_list", { id })),
  summariesDelete: (id: string, key: string) => invoke<void>("summaries_delete", { id, key }),
  minutesShow: async (id: string) => parseShown(await invoke<unknown>("minutes_show", { id })),
  minutesSave: async (id: string, minutes: Minutes) => parseShown(await invoke<unknown>("minutes_save", { id, minutes })),
  marksSave: (id: string, marks: Memo[]) => invoke<{ marks: Memo[] }>("marks_save", { id, marks }),
  noteNew: (title?: string, event?: CalendarEvent) => invoke<{ meeting_id: string }>("note_new", { title: title ?? null, event: event ?? null }),
  noteSave: (id: string, body: string) => invoke<{ segments: number; meeting: MeetingDetail }>("note_save", { id, body }),
  noteTitle: (id: string, title: string) => invoke<string>("note_title", { id, title }),
  noteMeta: (id: string, patch: MetaPatch) => invoke<NoteMeta>("note_meta", { id, patch }),
  listFolders: () => invoke<Folder[]>("list_folders"),
  foldersCreate: (name: string, parent: string | null) => invoke<Folder[]>("folders_create", { name, parent }),
  foldersRename: (id: string, name: string) => invoke<Folder[]>("folders_rename", { id, name }),
  foldersMove: (id: string, parent: string | null) => invoke<Folder[]>("folders_move", { id, parent }),
  foldersDelete: (id: string) => invoke<Folder[]>("folders_delete", { id }),
  setListPrefs: (sort: SortKey, order: SortOrder) => invoke<void>("set_list_prefs", { sort, order }),
  exportMeeting: (id: string, format: string, out: string, pick: { summaries: string[]; parts: string[] } | null) =>
    invoke<string>("export_meeting", { id, format, out, summaries: pick?.summaries ?? [], parts: pick?.parts ?? null }),
  noteSample: () => invoke<string>("note_sample"),
  setObsidian: (vault: string, audio: boolean, auto: boolean) => invoke<void>("set_obsidian", { vault, audio, auto }),
  obsidianSend: (id: string, summary: string | undefined, force: boolean) => invoke<ObsidianSent>("obsidian_send", { id, summary: summary ?? null, force }),
  obsidianOpen: (path: string) => invoke<void>("obsidian_open", { path }),
  calendarStatus: () => invoke<CalendarStatus>("calendar_status"),
  calendarConnect: () => invoke<CalendarAccess>("calendar_connect"),
  calendarSet: (enabled: boolean, hidden: string[]) => invoke<void>("calendar_set", { enabled, hidden }),
  calendarNext: () => invoke<CalendarEvent[]>("calendar_next"),
  calendarWeek: (from: string) => invoke<(CalendarEvent & { all_day?: boolean })[]>("calendar_week", { from }),
  calendarPrivacy: () => invoke<void>("calendar_privacy"),
  deleteMeeting: (id: string) => invoke<void>("delete_meeting", { id }),
  deleteRecording: (dir: string) => invoke<void>("delete_recording", { dir }),
  quitReady: () => invoke<void>("quit_ready"),
  quitCancel: () => invoke<void>("quit_cancel"),
  quitAsking: () => invoke<void>("quit_asking"),
  askStart: (args: AskArgs) => invoke<void>("ask_start", { ...args }),
  askCancel: (job: string) => invoke<void>("ask_cancel", { job }),
  loadChat: (id: string) => invoke<ChatEntry[]>("load_chat", { id }),
  llmConfig: (provider?: string | null) => invoke<LlmConfig>("llm_config", { provider: provider ?? null }),
  llmKeyStatus: (provider: string) => invoke<{ saved: boolean }>("llm_key_status", { provider }),
  llmKeySave: (provider: string, key: string) => invoke<void>("llm_key_save", { provider, key }),
  llmKeyDelete: (provider: string) => invoke<void>("llm_key_delete", { provider }),
  llmSettings: () => invoke<LlmSettings>("llm_settings"),
  llmSettingsSave: (provider: string, baseUrl: string, model: string, name?: string) => invoke<void>("llm_settings_save", { provider, baseUrl, model, name }),
  llmServerRemove: (provider: string) => invoke<void>("llm_server_remove", { provider }),
  llmLocalFind: () => invoke<LocalAi[]>("llm_local_find"),
  aiApps: () => invoke<AiAppLink[]>("ai_apps"),
  aiAppSet: (id: string, connect: boolean) => invoke<AiAppLink>("ai_app_set", { id, connect }),
  setMcpLive: (enabled: boolean) => invoke<void>("set_mcp_live", { enabled }),
  noteLinkTake: () => invoke<{ id: string; segId: string | null } | null>("note_link_take"),
  openrouterLogin: () => invoke<boolean>("openrouter_login"),
  signinCancel: () => invoke<void>("signin_cancel"),
  chatgptLogin: () => invoke<boolean | null>("chatgpt_login"),
  chatgptLogout: () => invoke<boolean>("chatgpt_logout"),
  chatgptUsageOpen: () => invoke<void>("chatgpt_usage_open"),
  llmDefaultSave: (provider: string) => invoke<void>("llm_default_save", { provider }),
  embeddingModelSave: (model: "kure" | "qwen") => invoke<void>("embedding_model_save", { model }),
  llmTest: (provider?: string | null) => invoke<LlmTestResult>("llm_test", { provider: provider ?? null }),
  llmModels: (provider?: string | null) => invoke<LlmModelList>("llm_models", { provider: provider ?? null }),
  modelsList: () => invoke<ModelsList>("models_list"),
  doctor: () => invoke<DoctorReport>("doctor"),
  modelsRemove: (id: string) => invoke<void>("models_remove", { id }),
  modelsAdd: (repo: string) => invoke<{ id: string; repo: string; engine: string; size_bytes: number }>("models_add", { repo }),
  setAsrEngine: (id: string | null) => invoke<void>("set_asr_engine", { id }),
  modelsMove: (dest: string) => invoke<{ moved: string[]; freed_bytes: number }>("models_move", { dest }),
  modelsPrune: () => invoke<{ removed: { name: string; bytes: number }[]; freed_bytes: number }>("models_prune"),
  setCheckupDone: (done: boolean) => invoke<void>("set_checkup_done", { done }),
  setTrayPrefs: (trayEnabled: boolean, keepInTray: boolean) => invoke<void>("set_tray_prefs", { trayEnabled, keepInTray }),
  micPermission: (request = false) => invoke<"granted" | "denied" | "undetermined">("mic_permission", { request }),
  openPrivacy: (pane: "mic" | "audio") => invoke<void>("open_privacy", { pane }),
  setMiniRecorder: (enabled: boolean) => invoke<void>("set_mini_recorder", { enabled }),
  setCallPrefs: (detect: boolean, autostop: boolean) => invoke<void>("set_call_prefs", { detect, autostop }),
  trayUpdate: (payload: TrayWire) => invoke<void>("tray_update", { payload }),
  trayHidesOnClose: () => invoke<boolean>("tray_hides_on_close"),
  trayShowIfHidden: () => invoke<void>("tray_show_if_hidden"),
  updateAvailable: () => invoke<boolean>("update_available"),
  openReleaseNotes: (version: string) => invoke<void>("open_release_notes", { version }),
  copyText: (text: string): Promise<void> => navigator.clipboard.writeText(text).catch((e) => invoke<void>("copy_text", { text }).catch(() => Promise.reject(e))),
  copyRich: async (markdown: string): Promise<void> => {
    const html = markdownToHtml(markdown);
    try {
      await navigator.clipboard.write([new ClipboardItem({ "text/plain": new Blob([markdown], { type: "text/plain" }), "text/html": new Blob([html], { type: "text/html" }) })]);
    } catch (e) {
      await invoke<void>("copy_rich", { text: markdown, html })
        .catch(() => invoke<void>("copy_text", { text: markdown }))
        .catch(() => Promise.reject(e));
    }
  },
  getSettings: () => invoke<Settings>("get_settings"),
  saveSettings: (settings: Settings) => invoke<void>("save_settings", { settings }),
  setRecMode: (mode: string) => invoke<void>("set_rec_mode", { mode }),
  setAfterRecord: (value: AfterRecord) => invoke<void>("set_after_record", { value }),
  search: async (query: string) =>
    parseToolResult<SearchResponse>(await invoke("mcp_call", { name: "search_meetings", arguments: { query, limit: 20 } })),
  status: async () => parseToolResult<McpStatus>(await invoke("mcp_call", { name: "status", arguments: {} })),
};

const errRaw = (e: unknown) => (e instanceof Error ? e.message : String(e));
export const errText = (e: unknown) => splitMessage(errRaw(e)).text;
export const errDetail = (e: unknown): string | null => (e instanceof DetailedError ? e.detail : splitMessage(errRaw(e)).detail);
export const errFull = errRaw;

type Warning = JobState["warnings"][number];

export function useJob(onDone: (meetingId: string, warnings: Warning[], summaryKey: string | null) => void, onFail?: () => void, onEvent?: (ev: JobEvent) => void) {
  const [state, setState] = useState<JobState>(IDLE_JOB);
  const jobId = useRef<string | null>(null);
  const doneId = useRef<string | null>(null);
  const doneKey = useRef<string | null>(null);
  const warnings = useRef<Warning[]>([]);
  const onDoneRef = useRef(onDone);
  onDoneRef.current = onDone;
  const onFailRef = useRef(onFail);
  onFailRef.current = onFail;
  const onEventRef = useRef(onEvent);
  onEventRef.current = onEvent;

  useEffect(() => {
    const un = listen<JobEvent>("job", ({ payload: ev }) => {
      if (ev.job !== jobId.current) return;
      onEventRef.current?.(ev);
      if (ev.event === "done") {
        doneId.current = ev.meeting_id;
        doneKey.current = ev.summary_key ?? null;
      }
      if (ev.event === "warning") warnings.current = [...warnings.current, { code: ev.code, message: ev.message }];
      if (ev.event === "exit") {
        if (ev.code === 0 && doneId.current) onDoneRef.current(doneId.current, warnings.current, doneKey.current);
        else onFailRef.current?.();
      }
      setState((s) => jobReduce(s, ev));
    });
    return () => void un.then((f) => f());
  }, []);

  const run = useCallback(async (command: string, args: Record<string, unknown>) => {
    setState({ ...IDLE_JOB, running: true });
    doneId.current = null;
    doneKey.current = null;
    warnings.current = [];
    const job = crypto.randomUUID();
    jobId.current = job;
    try {
      await invoke(command, { ...args, job });
    } catch (e) {
      setState({ ...IDLE_JOB, error: errFull(e), errorCode: APP_ERROR });
      onFailRef.current?.();
    }
  }, []);

  const start = useCallback(
    (kind: "transcribe" | "summarize" | "import" | "align", target: string, appendTo?: string | null) => run("job_start", { kind, target, appendTo: appendTo ?? null }),
    [run],
  );

  return { job: state, startJob: start, runJob: run };
}

export function useRecorder(onStopped: (dir: string, seconds: number) => void) {
  const [rec, setRec] = useState<RecState>(IDLE_REC);
  const [live, setLive] = useState<LiveState>(IDLE_LIVE);
  const onStoppedRef = useRef(onStopped);
  onStoppedRef.current = onStopped;
  const anchor = useRef<ClockAnchor>({ t: 0, at: 0 });
  const startedAtMs = useRef<number | null>(null);

  useEffect(() => {
    const un = listen<RecEvent>("rec", ({ payload: ev }) => {
      if (ev.event === "started") {
        anchor.current = { t: 0, at: performance.now() };
        startedAtMs.current = Date.now();
      } else if (ev.event === "level") anchor.current = { t: ev.t, at: performance.now() };
      else if (ev.event === "paused") anchor.current = { t: ev.elapsed, at: performance.now() };
      else if (ev.event === "resumed") {
        anchor.current = { t: ev.elapsed, at: performance.now() };
        startedAtMs.current = resumedStartMs(Date.now(), ev.elapsed);
      }
      if (ev.event === "stopped") onStoppedRef.current(ev.dir, ev.duration);
      setRec((s) => recReduce(s, ev));
    });
    const unLive = listen<LiveEvent>("live", ({ payload: ev }) => setLive((s) => liveReduce(s, ev)));
    return () => {
      void un.then((f) => f());
      void unLive.then((f) => f());
    };
  }, []);

  useEffect(() => {
    if (rec.phase !== "recording") return;
    const id = setInterval(() => setRec((s) => ({ ...s, t: Math.max(s.t, clockAt(anchor.current, performance.now())) })), 500);
    return () => clearInterval(id);
  }, [rec.phase]);

  const start = useCallback(async (mode: RecMode, target?: string | null, event?: CalendarEvent | null) => {
    setRec({ ...IDLE_REC, phase: "starting", mode });
    setLive(IDLE_LIVE);
    try {
      await invoke<string>("rec_start", { flags: recFlags(mode), target: target ?? null, event: event ?? null });
      return true;
    } catch (e) {
      setRec({ ...IDLE_REC, mode, phase: "error", error: errText(e) });
      return false;
    }
  }, []);

  const send = useCallback(async (cmd: RecCommand, text?: string, index?: number) => {
    if (cmd === "stop") setRec((s) => ({ ...s, phase: "stopping" }));
    try {
      await invoke("rec_send", { cmd, text: text ?? null, index: index ?? null });
    } catch (e) {
      setRec((s) => ({ ...s, error: errText(e) }));
    }
  }, []);

  const reset = useCallback(() => {
    setRec(IDLE_REC);
    setLive(IDLE_LIVE);
  }, []);

  return { rec, live, startRec: start, sendRec: send, resetRec: reset, startedAtMs: startedAtMs.current };
}
