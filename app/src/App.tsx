import { ToastItem } from "@/components/Toast";
import { isTranscribing, type Activity } from "./jobSchedule";
import { useConvertQueue } from "./useConvertQueue";
import { useImportQueue } from "./useImportQueue";
import { useFileDrop } from "./useFileDrop";
import { useTranscribeQueue } from "./useTranscribeQueue";
import { useWorkScheduler } from "./useWorkScheduler";
import { eventAction } from "./week";
import { SidebarJobs } from "@/components/sidebar/SidebarJobs";
import { LeftoverRecordings } from "@/components/sidebar/LeftoverRecordings";
import { SidebarFooter } from "@/components/sidebar/SidebarFooter";
import { Welcome } from "@/components/home/Welcome";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { ask, open } from "@tauri-apps/plugin-dialog";
import { useCallback, useEffect, useMemo, useReducer, useRef, useState } from "react";
import { attachAlignJobs } from "./alignJobs";
import { api, errDetail, errFull, errText, useJob, useRecorder, type CalendarEvent, type MeetingInfo, type PendingRecording } from "./api";
import { AskPanel } from "./AskPanel";
import { DROP_UNAVAILABLE, MODELS_LABEL, OK, recordNotice, UNCONVERTED_SAVED } from "./caps";
import { Checkup } from "./Checkup";
import { GatedButton } from "./GatedButton";
import { DOWNLOAD_DONE, downloadErrorView } from "./models";
import { ModelsView } from "./ModelsSettings";
import { DictionaryView } from "./DictionaryView";
import { attachModelsJobs } from "./modelsJob";
import { CapsContext, useCapabilitiesState } from "./useCapabilities";
import { OPEN_SETTINGS } from "./llmKey";
import { addBlocked, attachReduce, DROP_CONFIRM, DROP_LABEL, IDLE_ATTACH, IMPORT_BUSY, lockOf, resolveTarget, type AttachControls, type AttachTarget } from "./attach";
import { ConfirmDialog } from "./ConfirmDialog";
import { editQueue } from "./editQueue";
import { ErrorDetail } from "./ErrorDetail";
import { t } from "./i18n";
import { bindIndexer, indexer } from "./indexer";
import { baseName, errorView, isImeKey, isRecLive, IDLE_JOB, JOB_ERROR, IMPORT_EXTS, isImportable, isTypingTarget, recMode, type RecMode } from "./lib";
import { MeetingView, type ExportReq } from "./MeetingView";
import type { NewNoteAction } from "./menu";
import { RecModeIcon, RecordModeMenu } from "./RecordModeMenu";
import { NewNoteMenu } from "./NewNoteMenu";
import { dropMemo, exportFormatsFor, flushMemos, isMemo, settleMemo } from "./memo";
import { isMod, isWindows } from "./platform";
import { RecordView } from "./RecordView";
import { deleteDialogText, deletedText, deleteFailure, deleteReduce, IDLE_DELETE, type DeleteTarget } from "./remove";
import { SearchView } from "./SearchView";
import { SettingsView } from "./SettingsView";
import { createTraySender, deriveTrayState, routeTrayAction } from "./tray";
import { AfterRecordDialog } from "./AfterRecordDialog";
import { afterRecord, ASK_BLOCKS_RECORD, effectiveChoice, rememberedChoice, stopAction, type AskChoice } from "./afterRecord";
import { convertsWhileRecording, LIVE_BLOCKS_RECORD, recordBlock } from "./recordBusy";
import { recButton } from "./pause";
import { BULK_MIN, CONVERT_ALL, CONVERT_ALL_TITLE, isRecorded, WAIT_OTHER, WAIT_RECORDING, type ConvertControls } from "./recorded";
import { NoteLibrary } from "./NoteLibrary";
import { QuickFind } from "./QuickFind";
import { CommandPalette } from "./CommandPalette";
import type { PaletteAction } from "./palette";
import { folderPath, touchNote as touchNoteIn, type Folder } from "./organize";
import { OrganizeContext, useOrganizeState } from "./useOrganize";
import { PanelResizer, PanelToggle, usePanels } from "./PanelToggle";
import { PANEL_TEXT, RAIL_REC_LABEL, railPendingLabel, railRecState, toggleLabel } from "./panels";
import { check } from "@tauri-apps/plugin-updater";
import { AudioLines, BookA, Box, Download, Folder as FolderIcon, House, Mic, PanelLeft, Settings, SquarePen, Star, Stethoscope, Tag, Upload, X } from "lucide-react";
import { Button, buttonVariants } from "@/components/ui/button";
import { cn } from "@/components/ui/utils";
import { SIDE_ITEM } from "@/components/sidebar";
import { Tact } from "@/components/ui/tact";
import { homeWork } from "./tact/home";
import logo from "./assets/logo.png";
import { markSeen, newVersionToast, noteExcerpt, OPEN_SETTINGS_LABEL, remembered, seenVersion, START_DELAY_MS, updateNotice, updateReduce } from "./update";
import { UpdateDialog } from "./UpdateDialog";

export type Seek = { segId?: string; t?: number; nonce: number };
export type View =
  | { kind: "home" }
  | { kind: "meeting"; id: string; seek?: Seek }
  | { kind: "search"; q: string }
  | { kind: "record" }
  | { kind: "settings"; toUpdate?: number; installUpdate?: number }
  | { kind: "models" }
  | { kind: "dictionary" };

const GLOBAL = { kind: "global" } as const;

export type Toast = { text: string; detail?: string | null; error?: boolean; action?: { label: string; run: () => void } };
export type Notify = (t: Toast) => void;
const TOAST_MAX = 4;

export function App() {
  const [meetings, setMeetings] = useState<MeetingInfo[]>([]);
  const [folders, setFolders] = useState<Folder[]>([]);
  const [pending, setPending] = useState<PendingRecording[]>([]);
  const [listError, setListError] = useState<{ text: string; detail: string | null } | null>(null);
  const [listLoaded, setListLoaded] = useState(false);
  const [view, setView] = useState<View>({ kind: "home" });
  const panels = usePanels();
  const searchRef = useRef<HTMLInputElement>(null);
  const [askOpen, setAskOpen] = useState(false);
  const [paletteOpen, setPaletteOpen] = useState(false);
  const [exportReq, setExportReq] = useState<ExportReq | null>(null);
  const askInput = useRef<HTMLTextAreaElement>(null);
  const askReturn = useRef<HTMLElement | null>(null);
  const closeAsk = useCallback(() => {
    setAskOpen(false);
    askReturn.current?.focus();
  }, []);
  useEffect(() => {
    if (!askOpen) return;
    askReturn.current = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    askInput.current?.focus();
  }, [askOpen]);
  const [toasts, setToasts] = useState<(Toast & { id: number })[]>([]);
  const toastId = useRef(0);
  const notify = useCallback<Notify>((t) => {
    const id = ++toastId.current;
    setToasts((ts) => [...ts, { ...t, id }].slice(-TOAST_MAX));
  }, []);
  const dismiss = useCallback((id: number) => setToasts((ts) => ts.filter((x) => x.id !== id)), []);

  const refresh = useCallback(async () => {
    try {
      const [m, p, f] = await Promise.all([api.listMeetings(), api.listRecordings(), api.listFolders()]);
      setMeetings(m);
      setFolders(f);
      setPending(p);
      setListError(null);
      setListLoaded(true);
      return m;
    } catch (e) {
      setListError({ text: errText(e), detail: errDetail(e) });
    }
  }, []);
  const touchNote = useCallback((id: string, updatedAt: string) => setMeetings((ms) => touchNoteIn(ms, id, updatedAt) as typeof ms), []);
  const refreshVoid = useCallback(() => refresh().then(() => {}), [refresh]);
  const org = useOrganizeState({ meetings, setMeetings, folders, setFolders, refresh: refreshVoid, notify });
  const [del, dispatchDel] = useReducer(deleteReduce, IDLE_DELETE);
  const [attach, dispatchAttach] = useReducer(attachReduce, IDLE_ATTACH);
  const attachRef = useRef(attach);
  attachRef.current = attach;
  const [noteEpoch, setNoteEpoch] = useState({ id: "", n: 0, stale: false });
  const go = useCallback(async (next: View) => {
    if (await flushMemos()) setView(next);
  }, []);
  const lastContent = useRef<View>({ kind: "home" });
  if (view.kind !== "settings" && view.kind !== "models" && view.kind !== "dictionary") lastContent.current = view;
  const goBack = useCallback(() => void go(lastContent.current), [go]);
  useEffect(() => {
    const open = () => {
      setAskOpen(false);
      void go({ kind: "settings" });
    };
    window.addEventListener(OPEN_SETTINGS, open);
    return () => window.removeEventListener(OPEN_SETTINGS, open);
  }, [go]);
  const openMeeting = useCallback(
    (id: string, seek?: Omit<Seek, "nonce">) => void go({ kind: "meeting", id, seek: seek && { ...seek, nonce: Date.now() } }),
    [go],
  );
  const [checkupOpen, setCheckupOpen] = useState(false);
  const [unconverted, setUnconverted] = useState(false);
  const checkupOpenRef = useRef(false);
  checkupOpenRef.current = checkupOpen;
  const viewRef = useRef<View>({ kind: "home" });
  viewRef.current = view;
  const openSettings = useCallback(() => {
    setAskOpen(false);
    setCheckupOpen(false);
    void go({ kind: "settings" });
  }, [go]);
  const caps = useCapabilitiesState({
    openModels: useCallback(() => {
      setCheckupOpen(false);
      void go({ kind: "models" });
    }, [go]),
    openCheckup: useCallback(() => setCheckupOpen(true), []),
    openSettings,
  });
  const capsRef = useRef(caps);
  capsRef.current = caps;
  const convertGate = caps.can("convert");
  const recordGate = caps.can("record");
  const notifyBlocked = useCallback(
    (d: ReturnType<typeof caps.can>) => {
      if (!d.ok) notify({ text: d.reason, error: true, action: d.fix ? { label: d.fix.label, run: () => d.fix && capsRef.current.fixAction(d.fix) } : undefined });
    },
    [notify],
  );
  const closeCheckup = useCallback(() => {
    setCheckupOpen(false);
    void api.setCheckupDone(true).catch(() => {});
  }, []);
  useEffect(
    () =>
      attachModelsJobs((dl) => {
        void capsRef.current.refresh();
        if (viewRef.current.kind === "models" || checkupOpenRef.current) return;
        if (dl.error) {
          const e = downloadErrorView(dl.error);
          notify({ text: e.text, detail: e.detail, error: true });
        } else if (dl.completed) notify({ text: DOWNLOAD_DONE });
      }),
    [notify],
  );
  const [creating, setCreating] = useState(false);
  const newMemo = useCallback(async (event?: CalendarEvent) => {
    if (creating) return;
    setCreating(true);
    try {
      const { meeting_id } = await api.noteNew(undefined, event);
      openMeeting(meeting_id);
      void refresh();
    } catch (e) {
      notify({ text: errText(e), detail: errDetail(e), error: true });
    } finally {
      setCreating(false);
    }
  }, [creating, refresh, openMeeting, notify]);

  const recordingRef = useRef(false);
  const converted = useRef(new Set<string>());
  const [convertedRev, setConvertedRev] = useState(0);
  const [lastConverted, setLastConverted] = useState<string | null>(null);
  const markConverted = useCallback((id: string) => {
    converted.current.add(id);
    setLastConverted(id);
    setConvertedRev((n) => n + 1);
  }, []);
  const transcribe = useTranscribeQueue({
    notify,
    refresh,
    openMeeting,
    markNoteStale: (id) => setNoteEpoch((e) => ({ id, n: e.n + 1, stale: true })),
    isRecording: () => recordingRef.current,
    failureHidden: () => recordingRef.current || viewRef.current.kind !== "record",
    onConverted: markConverted,
  });
  const waitDir = transcribe.waitDir;
  const finish = useJob((meetingId) => void refresh().then(() => openMeeting(meetingId)));
  const finishDir = useRef<string | null>(null);
  const [progressKind, setProgressKind] = useState<"convert" | "save">("convert");
  const finishRecording = useCallback(
    (dir: string) => {
      finishDir.current = dir;
      setProgressKind("save");
      setUnconverted(false);
      void finish.runJob("recording_finish", { dir, title: null });
    },
    [finish.runJob],
  );
  const convert = useConvertQueue({
    meetings,
    convertGate: () => capsRef.current.can("convert"),
    notify,
    notifyBlocked,
    refresh,
    openMeeting,
    isViewing: (noteId) => viewRef.current.kind === "meeting" && viewRef.current.id === noteId,
    onConverted: markConverted,
  });
  const { converting, running: convertRunning, job: convJob, bulkIds, convertNote, convertAll, slots: convertSlots, title: convTitle, pct: convPct, progress: convProgress } = convert;
  const enqueueTranscribe = transcribe.enqueue;
  const startTranscribe = useCallback(
    (dir: string, target?: AttachTarget | null) => {
      setProgressKind("convert");
      setUnconverted(false);
      if (target) dispatchAttach({ type: "convert", target });
      enqueueTranscribe(dir, target ?? null);
    },
    [enqueueTranscribe],
  );
  const confirmDelete = async () => {
    const t = del.target;
    if (!t || del.busy) return;
    dispatchDel({ type: "start" });
    try {
      if (t.kind === "note") {
        await settleMemo(t.id);
        await editQueue.exclusive(t.id, () => api.deleteMeeting(t.id));
        dropMemo(t.id);
        setView((v) => (v.kind === "meeting" && v.id === t.id ? { kind: "home" } : v));
      } else {
        await api.deleteRecording(t.dir);
        transcribe.forget(t.dir);
      }
      notify({ text: deletedText(t) });
    } catch (e) {
      const f = deleteFailure(t, errFull(e));
      notify({ text: f.text, detail: f.detail, error: true });
    } finally {
      dispatchDel({ type: "finish" });
      void refresh();
    }
  };
  const askDelete = useCallback((target: DeleteTarget) => dispatchDel({ type: "ask", target }), []);
  const [afterAsk, setAfterAsk] = useState<{ dir: string; seconds: number } | null>(null);
  const asking = afterAsk !== null;
  const { rec, live, startRec, sendRec, resetRec, startedAtMs } = useRecorder((dir, seconds) => {
    void (async () => {
      const target = attachRef.current.phase === "recording" ? attachRef.current.target : null;
      const settings = await api.getSettings().catch(() => null);
      const action = stopAction({ setting: afterRecord(settings?.after_record), convertOk: capsRef.current.can("convert").ok, attach: target !== null });
      if (action.kind === "convert") startTranscribe(dir, target);
      else if (action.kind === "later") finishRecording(dir);
      else if (action.kind === "ask") {
        setAfterAsk({ dir, seconds });
        void api.trayShowIfHidden().catch(() => {});
      } else {
        setUnconverted(true);
        dispatchAttach({ type: "abort" });
        void refresh();
      }
    })();
  });
  const recording = rec.phase === "recording" || rec.phase === "paused" || rec.phase === "starting" || rec.phase === "stopping";
  recordingRef.current = recording;
  const [liveOn, setLiveOn] = useState(false);
  const [liveRec, setLiveRec] = useState(false);
  const liveOnRef = useRef(false);
  liveOnRef.current = liveOn;
  const readLive = useCallback(() => void api.getSettings().then((s) => setLiveOn(!!s.live_captions), () => {}), []);
  useEffect(() => {
    if (view.kind !== "settings") readLive();
  }, [view.kind, readLive]);

  const [mode, setMode] = useState<RecMode>("in_person");
  useEffect(() => {
    api.getSettings().then(
      (s) => {
        setMode(recMode(s.rec_mode));
        if (!s.checkup_done) setCheckupOpen(true);
      },
      () => setMode("in_person"),
    );
  }, []);
  const chooseMode = (m: RecMode) => {
    setMode(m);
    api.setRecMode(m).catch((e) => setListError({ text: t("녹음 방식을 저장하지 못했습니다: {error}", { error: errText(e) }), detail: errDetail(e) }));
  };

  const importQ = useImportQueue({
    convertGate: () => capsRef.current.can("convert"),
    notify,
    notifyBlocked,
    refresh,
    openMeeting,
    markNoteStale: (id) => setNoteEpoch((e) => ({ id, n: e.n + 1, stale: true })),
    onConverted: markConverted,
  });
  const { imp, queue, importing, importPct, enqueue, startAttach } = importQ;
  const activity: Activity = {
    recording,
    liveRec,
    asking,
    transcribeRunning: transcribe.job.running,
    transcribeWaiting: waitDir !== null,
    finishRunning: finish.job.running,
    converting,
    convertRunning,
    importRunning: imp.job.running,
    importWaiting: queue.length > 0,
  };
  useWorkScheduler({
    activity,
    listLoaded,
    startNextTranscribe: transcribe.startNext,
    tryStartConvert: convert.tryStart,
    convertWatch: meetings,
    startNextImport: importQ.startNext,
    waitKey: transcribe.waitList,
    importKey: queue,
  });
  const transcribing = isTranscribing(activity);
  const recordBlockKind = recordBlock({ converting: transcribe.job.running || waitDir !== null, saving: finish.job.running, asking, liveOn });
  const recordBlocked = recordBlockKind !== null;
  const pickFiles = async () => {
    if (!convertGate.ok) return notifyBlocked(convertGate);
    try {
      const picked = await open({ multiple: true, directory: false, filters: [{ name: t("오디오·동영상"), extensions: IMPORT_EXTS }] });
      if (picked) enqueue(picked);
    } catch (e) {
      notify({ text: t("파일을 고르지 못했습니다: {error}", { error: errText(e) }), error: true });
    }
  };
  const { dropping, dropCount, dropNote, dropAsk, setDropAsk } = useFileDrop(enqueue);
  const attachFileRef = useRef<(t: AttachTarget, path?: string) => Promise<void>>(async () => {});

  const [quitAsk, setQuitAsk] = useState<"open" | "closing" | null>(null);
  const busyRef = useRef("");
  busyRef.current = !(transcribing || imp.job.running || queue.length) ? "" : queue.length ? t("진행 중인 변환과 대기 중인 파일 {n}개가 취소됩니다.", { n: queue.length }) : t("진행 중인 변환이 취소됩니다.");
  const confirmClose = async (): Promise<boolean> =>
    ((await flushMemos()) || (await ask(t("저장하지 못한 메모가 있습니다. 그래도 닫을까요?"), { title: t("Tractus 닫기"), kind: "warning", okLabel: t("저장하지 않고 닫기"), cancelLabel: t("계속 쓰기") }))) &&
    (!busyRef.current || (await ask(t("{reason} 그래도 닫을까요?", { reason: busyRef.current }), { title: t("Tractus 닫기"), kind: "warning", okLabel: t("닫기"), cancelLabel: t("계속 변환") })));
  const confirmCloseRef = useRef(confirmClose);
  confirmCloseRef.current = confirmClose;
  const quitFromClose = useRef(false);
  useEffect(() => {
    const un = getCurrentWindow().onCloseRequested(async (e) => {
      if (await api.trayHidesOnClose().catch(() => false)) {
        await flushMemos();
        return e.preventDefault();
      }
      if (recordingRef.current) {
        e.preventDefault();
        quitFromClose.current = true;
        return setQuitAsk("open");
      }
      if (!(await confirmCloseRef.current())) e.preventDefault();
    });
    return () => void un.then((f) => f());
  }, []);

  useEffect(() => {
    const un = listen<{ recording?: boolean } | null>("quit-requested", (e) => {
      if (e.payload?.recording) {
        quitFromClose.current = false;
        setQuitAsk("open");
        void api.quitAsking();
      } else void flushMemos().finally(() => void api.quitReady());
    });
    return () => void un.then((f) => f());
  }, []);
  const quitAfterRecording = async () => {
    setQuitAsk("closing");
    if (quitFromClose.current) {
      if (!(await confirmClose())) return keepRecording();
    } else await flushMemos().catch(() => false);
    void api.quitReady();
  };
  function keepRecording() {
    setQuitAsk(null);
    void api.quitCancel();
  }

  useEffect(
    () =>
      attachAlignJobs(({ ok, state }) => {
        if (ok) notify({ text: t("단어 싱크를 맞췄습니다") });
        else if (state.error) notify({ ...errorView(state.error, state.errorCode, JOB_ERROR.align), error: true });
      }),
    [notify],
  );
  const idleBlockers = useRef(false);
  idleBlockers.current = recording || transcribing || imp.job.running || queue.length > 0;
  useEffect(
    () =>
      bindIndexer({
        isBusy: () => idleBlockers.current,
        onError: (e) => notify({ text: t("스마트 검색 정보를 갱신하지 못했습니다"), detail: errDetail(e) ?? errFull(e), error: true }),
      }),
    [notify],
  );
  useEffect(() => indexer.touch(), []);

  const [updateAsk, setUpdateAsk] = useState<{ version: string; notes: string | null } | null>(null);
  const openUpdate = useCallback((install = false) => {
    const now = Date.now();
    void go({ kind: "settings", toUpdate: now, installUpdate: install ? now : undefined });
  }, [go]);
  const closeUpdate = (install: boolean) => {
    if (updateAsk) markSeen(updateAsk.version);
    setUpdateAsk(null);
    if (install) openUpdate(true);
  };
  useEffect(() => {
    const id = setTimeout(async () => {
      try {
        if (!(await api.updateAvailable())) return;
        const u = await check();
        if (!u) return;
        const busy = recordingRef.current || viewRef.current.kind === "record" || (!checkupOpenRef.current && !!document.querySelector("dialog[open]"));
        if (updateNotice(u.version, seenVersion(), busy) === "dialog") setUpdateAsk({ version: u.version, notes: noteExcerpt(u.body) });
        else notify({ text: newVersionToast(u.version), action: { label: OPEN_SETTINGS_LABEL, run: () => openUpdate(false) } });
        if (remembered.state.phase !== "idle") return void u.close().catch(() => {});
        remembered.update = u;
        remembered.state = updateReduce(remembered.state, { type: "found", version: u.version, body: u.body });
      } catch {
      }
    }, START_DELAY_MS);
    return () => clearTimeout(id);
  }, [notify, openUpdate]);

  useEffect(() => {
    const onFocus = () => void refresh();
    window.addEventListener("focus", onFocus);
    return () => window.removeEventListener("focus", onFocus);
  }, [refresh]);
  useEffect(() => {
    if (askOpen) void refresh();
  }, [askOpen, refresh]);

  useEffect(() => {
    if (!transcribe.job.running) void refresh();
  }, [transcribe.job.running, refresh]);
  const leftover = pending.filter((p) => !(recording && p.dir === rec.dir));

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (isMod(e) && e.code === "KeyJ") {
        e.preventDefault();
        setAskOpen((o) => !o);
      } else if (isMod(e) && !e.shiftKey && !e.altKey && e.code === "KeyN" && !isImeKey(e)) {
        e.preventDefault();
        void newMemo();
      } else if (isMod(e) && e.code === "KeyK") {
        e.preventDefault();
        setPaletteOpen((o) => !o);
      } else if (e.code === "KeyB" && !e.metaKey && !e.ctrlKey && isRecLive(rec.phase) && !isTypingTarget(e.target)) {
        e.preventDefault();
        void sendRec("bookmark");
      }
    };
    // Quirk: 한글 입력 상태에서는 e.key가 "ㅠ"·"ㅏ"라 e.code로 본다.
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [rec.phase, sendRec, newMemo]);

  const pauseConvert = () => {
    setLiveRec(liveOn);
    if (liveOn || isWindows()) convert.preempt();
  };
  const onRecordButton = (event?: CalendarEvent, recMode: RecMode = mode) => {
    if (!recording && !recordBlocked && !recordGate.ok) return notifyBlocked(recordGate);
    const act = event ? eventAction(event, meetings) : null;
    if (act?.kind === "record-into" && !recording && !recordBlocked && !transcribing && attachRef.current.phase === "idle") return void startAttachRecord({ id: act.note.id, title: act.note.title }, recMode, event);
    if (!recording && !recordBlocked) {
      pauseConvert();
      resetRec();
      setUnconverted(false);
      void startRec(recMode, null, event);
    }
    void go({ kind: "record" });
  };

  const traySend = useRef(createTraySender((p) => api.trayUpdate(p)));
  const trayJob = finish.job.running ? finish.job : transcribe.job;
  const bgJob = convertRunning ? convJob : imp.job;
  const pausedSec = rec.phase === "paused" ? rec.t : 0;
  const trayState = useMemo(
    () => deriveTrayState({ rec: { phase: rec.phase, muted: rec.muted }, startedAtMs, elapsedSec: pausedSec, job: { running: trayJob.running, done: trayJob.done, total: trayJob.total }, waiting: waitDir !== null || asking, importing: { active: imp.job.running || queue.length > 0 || attach.phase === "converting" || converting, done: bgJob.done, total: bgJob.total }, recordOk: recordGate.ok, recordBlocked, notes: meetings }),
    [rec.phase, rec.muted, startedAtMs, pausedSec, trayJob.running, trayJob.done, trayJob.total, waitDir, asking, converting, bgJob.done, bgJob.total, imp.job.running, queue.length, attach.phase, recordGate.ok, recordBlocked, meetings],
  );
  const trayRef = useRef(trayState);
  trayRef.current = trayState;
  const trayKey = JSON.stringify(trayState);
  useEffect(() => void traySend.current(trayRef.current), [trayKey]);
  const recWarns = rec.warnings.length;
  useEffect(() => {
    if (rec.phase === "error" || recWarns > 0) void api.trayShowIfHidden().catch(() => {});
  }, [rec.phase, recWarns]);
  const recPhaseRef = useRef(rec.phase);
  recPhaseRef.current = rec.phase;
  const trayAct = useRef<(raw: unknown) => void>(() => {});
  trayAct.current = (raw) => {
    const route = routeTrayAction(raw, { recPhase: recPhaseRef.current, transcribing: recordBlocked });
    if (!route) return;
    if (route.kind === "start" || route.kind === "call") {
      if (recordGate.ok) recPhaseRef.current = "starting";
      if (route.kind === "call") onRecordButton(route.event ?? undefined, "hybrid");
      else onRecordButton();
    } else if (route.kind === "stop") {
      recPhaseRef.current = "stopping";
      void sendRec("stop");
    } else if (route.kind === "pause") {
      void sendRec("pause");
    } else if (route.kind === "resume") {
      void sendRec("resume");
    } else if (route.kind === "mute" || route.kind === "unmute") {
      void sendRec(route.kind);
    } else if (route.kind === "bookmark") void sendRec("bookmark");
    else openMeeting(route.id, route.segId ? { segId: route.segId } : undefined);
  };
  useEffect(() => {
    const un = listen("tray-action", (e) => trayAct.current(e.payload));
    void un.then(() => api.noteLinkTake()).then((link) => link && trayAct.current({ action: "open_note", ...link }), () => {});
    return () => void un.then((f) => f());
  }, []);

  const startAttachRecord = useCallback(
    async (t: AttachTarget, recMode: RecMode = mode, event?: CalendarEvent) => {
      if (recording || transcribing || attachRef.current.phase !== "idle") return;
      if (!recordGate.ok) return notifyBlocked(recordGate);
      if (!(await flushMemos())) return;
      setLiveRec(liveOnRef.current);
      dispatchAttach({ type: "record", target: t });
      resetRec();
      setUnconverted(false);
      void go({ kind: "record" });
      if (!(await startRec(recMode, t.id, event)) && event) {
        dispatchAttach({ type: "abort" });
        resetRec();
        void startRec(recMode, null, event);
      }
    },
    [recording, transcribing, recordGate, notifyBlocked, mode, resetRec, startRec, go],
  );
  const attachFile = async (target: AttachTarget, path?: string) => {
    if (!convertGate.ok) return notifyBlocked(convertGate);
    if (recording || transcribing || imp.job.running || queue.length > 0 || attachRef.current.phase !== "idle") return notify({ text: IMPORT_BUSY, error: true });
    let file = path;
    if (!file) {
      try {
        const picked = await open({ multiple: false, directory: false, filters: [{ name: t("오디오·동영상"), extensions: IMPORT_EXTS }] });
        file = picked ?? undefined;
      } catch (e) {
        return notify({ text: t("파일을 고르지 못했습니다: {error}", { error: errText(e) }), error: true });
      }
    }
    if (!file) return;
    if (!isImportable(file)) return notify({ text: t("가져올 수 없는 형식입니다: {files}", { files: baseName(file) }), error: true });
    if (!(await flushMemos())) return;
    dispatchAttach({ type: "convert", target });
    startAttach(file, target);
  };
  attachFileRef.current = attachFile;
  useEffect(() => {
    if (noteEpoch.stale && view.kind === "meeting" && view.id === noteEpoch.id) setNoteEpoch((e) => ({ ...e, stale: false }));
  }, [noteEpoch, view]);
  useEffect(() => {
    if (view.kind === "meeting") converted.current.delete(view.id);
  }, [view, convertedRev]);
  useEffect(() => {
    if (attach.phase === "converting" && !transcribing && !imp.job.running) dispatchAttach({ type: "finish" });
    else if (attach.phase === "recording" && rec.phase === "error") dispatchAttach({ type: "abort" });
  }, [attach.phase, transcribing, imp.job.running, rec.phase]);

  const sampleBusy = useRef(false);
  const openSample = async () => {
    if (sampleBusy.current) return;
    sampleBusy.current = true;
    try {
      const id = await api.noteSample();
      openMeeting(id);
      void refresh();
    } catch (e) {
      notify({ text: t("예시 노트를 열지 못했습니다: {error}", { error: errText(e) }), error: true });
    } finally {
      sampleBusy.current = false;
    }
  };

  const onNewNote = (a: NewNoteAction) => {
    if (a === "write") void newMemo();
    else if (a === "record") onRecordButton();
    else void pickFiles();
  };

  const newNoteBlocked = { write: creating ? t("만드는 중…") : undefined, record: recording ? t("이미 녹음 중입니다") : asking ? ASK_BLOCKS_RECORD : recordBlockKind === "live" ? LIVE_BLOCKS_RECORD : recordBlocked ? t("변환이 끝난 뒤에 녹음할 수 있습니다") : undefined };
  const leftToggle = toggleLabel("left", panels.state.left);
  const paletteActions: PaletteAction[] = [
    { id: "record", label: t("녹음 시작"), icon: <Mic />, blocked: newNoteBlocked.record, run: () => onNewNote("record") },
    { id: "write", label: t("글쓰기"), keywords: t("새 메모"), icon: <SquarePen />, kbd: "⌘N", blocked: newNoteBlocked.write, run: () => onNewNote("write") },
    { id: "import", label: t("파일 가져오기"), icon: <Upload />, run: () => onNewNote("import") },
    { id: "ask", label: t("택트"), icon: <Tact state="idle" size={16} />, kbd: "⌘J", run: () => setAskOpen(true) },
    { id: "home", label: t("홈"), icon: <House />, run: () => void go({ kind: "home" }) },
    { id: "dictionary", label: t("사전"), icon: <BookA />, run: () => void go({ kind: "dictionary" }) },
    { id: "settings", label: t("설정"), icon: <Settings />, run: openSettings },
    { id: "models", label: MODELS_LABEL, icon: <Box />, run: caps.openModels },
    { id: "checkup", label: t("시작 점검"), icon: <Stethoscope />, run: caps.openCheckup },
    { id: "left", label: leftToggle.label, icon: <PanelLeft />, kbd: PANEL_TEXT.left.key, run: () => void panels.toggle("left") },
  ];
  const COMMON_EXPORTS = ["md", "docx"];
  const openNote = view.kind === "meeting" ? meetings.find((m) => m.id === view.id) : undefined;
  const noteActions: PaletteAction[] = openNote
    ? [
        { id: "favorite", label: openNote.favorite ? t("즐겨찾기에서 빼기") : t("즐겨찾기에 추가"), icon: <Star />, run: () => void org.setFavorite(openNote.id, !openNote.favorite) },
        { id: "tags", label: t("태그 편집…"), icon: <Tag />, run: () => org.requestTagFocus(openNote.id) },
        ...exportFormatsFor(isMemo(openNote), isRecorded(openNote)).map((f) => ({ id: `export-${f.format}`, label: t("내보내기: {format}", { format: f.label }), keywords: f.ext, icon: <Download />, typed: !COMMON_EXPORTS.includes(f.format), run: () => setExportReq({ id: openNote.id, format: f.format, nonce: Date.now() }) })),
        { id: "print", label: t("내보내기: {format}", { format: "PDF" }), keywords: t("인쇄"), icon: <Download />, typed: true, run: () => setExportReq({ id: openNote.id, format: "print", nonce: Date.now() }) },
        ...folders.filter((f) => f.id !== openNote.folder).map((f) => ({ id: `move-${f.id}`, label: t("폴더로 이동: {folder}", { folder: folderPath(folders, f.id) }), icon: <FolderIcon />, typed: true, run: () => void org.moveNote(openNote.id, f.id) })),
        ...(openNote.folder ? [{ id: "move-out", label: t("폴더에서 빼기"), keywords: t("폴더"), icon: <FolderIcon />, typed: true, run: () => void org.moveNote(openNote.id, null) }] : []),
        { id: "obsidian", label: t("Obsidian으로 보내기"), keywords: t("내보내기"), icon: <Download />, run: () => setExportReq({ id: openNote.id, format: "obsidian", nonce: Date.now() }) },
      ]
    : [];
  const showFiltered = (apply: () => void) => {
    org.clearFilters();
    apply();
    if (panels.state.left) void panels.toggle("left");
  };
  const jumps: PaletteAction[] = [
    ...folders.map((f) => ({ id: `folder-${f.id}`, label: folderPath(folders, f.id), keywords: t("폴더"), icon: <FolderIcon />, run: () => showFiltered(() => org.selectFolder(f.id)) })),
    ...org.tags.map(({ tag }) => ({ id: `tag-${tag}`, label: `#${tag}`, keywords: t("태그"), icon: <Tag />, run: () => showFiltered(() => org.toggleTag(tag)) })),
  ];

  const waitReason = convertsWhileRecording(recording, liveRec) ? WAIT_OTHER : WAIT_RECORDING;
  const convertControls: ConvertControls | undefined = view.kind === "meeting" ? { slot: convert.slotOf(view.id), waitReason, gate: convertGate, onConvert: convertNote } : undefined;
  const liveBlock = recordBlockKind === "live";
  const railRec = railRecState({ recording, asking, busy: finish.job.running || liveBlock });
  const recButtonView = recButton({ phase: rec.phase, t: rec.t, saving: finish.job.running, converting: liveBlock && transcribe.job.running, waiting: liveBlock && waitDir !== null, asking });
  const txPct = transcribe.job.running && transcribe.job.total ? transcribe.job.done / transcribe.job.total : null;
  const chooseAfter = (choice: AskChoice, remember: boolean) => {
    const a = afterAsk;
    if (!a) return;
    setAfterAsk(null);
    const run = effectiveChoice(choice, capsRef.current.can("convert").ok);
    const keep = rememberedChoice(run, remember);
    if (keep) void api.setAfterRecord(keep).catch((e) => notify({ text: t("설정을 저장하지 못했습니다: {error}", { error: errText(e) }), detail: errDetail(e), error: true }));
    if (run === "convert") startTranscribe(a.dir, null);
    else finishRecording(a.dir);
  };
  const saveLeftover = (dir: string) => {
    finishRecording(dir);
    void go({ kind: "record" });
  };
  const dialogText = del.target && deleteDialogText(del.target);
  const viewNote = view.kind === "meeting" ? resolveTarget(view.id, meetings) : null;
  const viewLock = view.kind === "meeting" ? lockOf(attach, view.id) : null;
  const addBlock = addBlocked({ recording, transcribing, lock: viewLock, busy: imp.job.running || queue.length > 0 });
  const attachControls: AttachControls = { lock: viewLock, blocked: addBlock, convert: convertGate, onRecord: (t) => void startAttachRecord(t), onFile: (t) => void attachFile(t) };
  dropNote.current = viewNote && !addBlock && convertGate.ok ? viewNote : null;
  const activeId = view.kind === "meeting" ? view.id : null;
  const memoIds = useMemo(() => new Set(meetings.filter(isMemo).map((m) => m.id)), [meetings]);
  const knownNotes = useMemo(() => (listLoaded ? new Set(meetings.map((m) => m.id)) : null), [listLoaded, meetings]);

  return (
    <CapsContext.Provider value={caps}>
    <OrganizeContext.Provider value={org}>
    <div className={cn("shell grid h-screen", panels.state.left ? "is-left-collapsed grid-cols-[80px_minmax(0,1fr)]" : "grid-cols-[var(--sidebar-w)_minmax(0,1fr)]")}>
      <aside className="relative flex min-h-0 flex-col border-r border-sidebar-border bg-sidebar text-sidebar-foreground">
        <div data-tauri-drag-region className="h-[52px] shrink-0" />
        <PanelToggle side="left" />
        {!panels.state.left && <PanelResizer side="left" />}
        {panels.state.left && (
          <GatedButton
            gate={recording || recordBlocked ? OK : recordGate}
            className={cn("mt-10 grid size-9 place-items-center self-center rounded-full shadow-xs transition-colors", recording ? "bg-rec-strong" : "bg-primary hover:bg-primary/85")}
            onClick={() => onRecordButton()}
            aria-current={view.kind === "record"}
            aria-label={RAIL_REC_LABEL[railRec]}
            title={RAIL_REC_LABEL[railRec]}
          >
            <span className={cn("size-2.5 rounded-full", recording ? "animate-rec-pulse bg-white" : "bg-rec")} aria-hidden />
          </GatedButton>
        )}
        {panels.state.left && (
          <nav className="mt-3 flex flex-col items-center gap-1" aria-label={t("이동")}>
            <Button variant="sidebar" size="icon" className="justify-center" aria-label={t("홈")} title={t("홈")} aria-current={view.kind === "home"} onClick={() => void go({ kind: "home" })}>
              <House aria-hidden />
            </Button>
            <Button variant="sidebar" size="icon" className="justify-center" aria-label={t("설정")} title={t("설정")} aria-current={view.kind === "settings"} onClick={() => void go({ kind: "settings" })}>
              <Settings aria-hidden />
            </Button>
          </nav>
        )}
        {panels.state.left && leftover.length > 0 && (
          <span className="mt-2 min-w-5 self-center rounded-full bg-rec-strong px-1.5 text-center text-[11px] font-semibold leading-[18px] text-white" role="img" aria-label={railPendingLabel(leftover.length)} title={railPendingLabel(leftover.length)}>
            {leftover.length}
          </span>
        )}
        <div id="sidebar-body" className="flex min-h-0 flex-1 flex-col" hidden={panels.state.left}>
        <header data-tauri-drag-region className="-mt-1 flex items-center gap-2 px-4 pb-3">
          <img src={logo} alt="" width={20} height={20} className="pointer-events-none size-5 select-none" draggable={false} />
          <span className="pointer-events-none select-none text-[15px] font-semibold tracking-tight">Tractus</span>
          <span className="sr-only">{t("노트와 녹음")}</span>
        </header>

        <div className="flex flex-col gap-1.5 px-3">
          <div className="flex gap-1.5">
            <div className="flex min-w-0 flex-1">
              <GatedButton
                gate={recording || recordBlocked ? OK : recordGate}
                className={cn(buttonVariants({ variant: recButtonView.live ? "rec" : "outline" }), "min-w-0 flex-1 justify-start gap-2 bg-background", !recording && "rounded-r-none", recButtonView.live && "bg-rec-strong", rec.phase === "paused" && "opacity-80")}
                onClick={() => onRecordButton()}
                aria-current={view.kind === "record"}
              >
                <span className={cn("size-2 shrink-0 rounded-full", recButtonView.live ? "bg-white" : "bg-rec", rec.phase === "recording" && "animate-rec-pulse")} aria-hidden />
                <span>{recButtonView.text}</span>
                {recButtonView.time ? <time className="ml-auto tabular-nums opacity-90">{recButtonView.time}</time> : !recording && <RecModeIcon mode={mode} className="ml-auto text-muted-foreground" />}
              </GatedButton>
              {!recording && <RecordModeMenu mode={mode} onPick={chooseMode} className="-ml-px rounded-l-none" />}
            </div>
            <NewNoteMenu
              onPick={onNewNote}
              tips={{ import: t("{exts} — 창에 끌어 놓아도 됩니다", { exts: IMPORT_EXTS.join(" ") }) }}
              disabled={newNoteBlocked}
            />
          </div>

          {!recording && !convertGate.ok && (
            <button
              type="button"
              className="self-start px-1 text-left text-xs text-muted-foreground underline-offset-2 hover:text-foreground hover:underline"
              title={convertGate.fix ? `${convertGate.reason} (${convertGate.fix.label})` : convertGate.reason}
              onClick={() => convertGate.fix && caps.fixAction(convertGate.fix)}
            >
              {recordNotice(convertGate)}
            </button>
          )}
        </div>

        <div className="mt-3 flex flex-col gap-px px-2">
          <QuickFind notes={meetings} inputRef={searchRef} onOpen={openMeeting} onSearch={(q) => void go({ kind: "search", q })} />
          <button className={SIDE_ITEM} aria-current={view.kind === "home"} onClick={() => void go({ kind: "home" })}>
            <House aria-hidden />
            {t("홈")}
          </button>
          <button className={SIDE_ITEM} aria-current={view.kind === "dictionary"} title={t("사전: 텍스트로 변환할 때 더 정확하게 알아들을 단어")} onClick={() => void go({ kind: "dictionary" })}>
            <BookA aria-hidden />
            {t("사전")}
          </button>
          {bulkIds.length >= BULK_MIN && !converting && (
            <GatedButton gate={convertGate} className={SIDE_ITEM} disabled={transcribing || recording} onClick={convertAll} title={CONVERT_ALL_TITLE}>
              <AudioLines aria-hidden />
              {CONVERT_ALL(bulkIds.length)}
            </GatedButton>
          )}
        </div>

        <SidebarJobs
          importJob={imp.job}
          importing={importing}
          importPct={importPct}
          queue={queue}
          transcribeJob={transcribe.job}
          waitList={transcribe.waitList}
          waitReason={waitReason}
          txPct={txPct}
          converting={converting}
          convertRunning={convertRunning}
          convStage={convJob.stage}
          convPct={convPct}
          convProgress={convProgress}
          convTitle={convTitle}
        />

        <nav className="meeting-nav mt-2 min-h-0 flex-1 overflow-y-auto border-t border-sidebar-border px-2 pt-2 pb-6" aria-label={t("노트 목록")}>
          {listError && (
            <div className="m-2 text-xs text-destructive">
              <p>{listError.text}</p>
              <ErrorDetail detail={listError.detail} />
            </div>
          )}
          {leftover.length > 0 && <LeftoverRecordings leftover={leftover} meetings={meetings} convertGate={convertGate} transcribing={transcribing} recording={recording} startTranscribe={startTranscribe} saveLeftover={saveLeftover} askDelete={askDelete} go={go} />}
          {!listError && meetings.length === 0 && leftover.length === 0 && <p className="m-2 text-xs text-muted-foreground">{t("아직 노트가 없습니다. 새 노트로 녹음을 시작하거나 글을 쓰거나, 설정에서 데이터 위치를 확인하세요.")}</p>}
          <NoteLibrary notes={meetings} activeId={activeId} onOpen={openMeeting} convertSlots={convertSlots} onConvert={convertNote} onDelete={askDelete} />
        </nav>

        <SidebarFooter viewKind={view.kind} go={go} />
        </div>
      </aside>

      <main className={cn("main relative h-screen overflow-hidden bg-background transition-[padding] duration-200", askOpen && view.kind === "record" && "min-[1180px]:pr-[440px]")}>
        {view.kind === "home" && <Welcome notes={meetings} onOpen={openMeeting} onAction={onNewNote} onRecordEvent={onRecordButton} onPrepareEvent={(ev) => void newMemo(ev)} onSample={() => void openSample()} recordGate={recording || recordBlocked ? OK : recordGate} recording={recording} work={homeWork({ transcribing: transcribe.job.running, waiting: transcribe.waitList.length, converting, convProgress })} doneId={lastConverted && converted.current.has(lastConverted) ? lastConverted : null} onAsk={() => setAskOpen(true)} askOpen={askOpen} />}
        {view.kind === "meeting" && (
          <MeetingView
            key={noteEpoch.id === view.id ? `${view.id}.${noteEpoch.n}` : view.id}
            id={view.id}
            seek={view.seek}
            onChanged={refresh}
            onEdited={touchNote}
            notify={notify}
            onDelete={askDelete}
            attach={attachControls}
            convert={convertControls}
            summaryStale={noteEpoch.stale && noteEpoch.id === view.id}
            exportReq={exportReq?.id === view.id ? exportReq : undefined}
            justConverted={converted.current.has(view.id)}
            recording={recording}
          />
        )}
        {view.kind === "search" && <SearchView key={view.q} query={view.q} onOpen={openMeeting} memoIds={memoIds} />}
        {view.kind === "record" && <RecordView rec={rec} captions={live} job={progressKind === "save" ? finish.job : waitDir ? { ...IDLE_JOB, running: true, stage: "wait_convert" } : transcribe.job} progressKind={progressKind} choosing={afterAsk !== null} send={sendRec} retry={() => (progressKind === "save" ? finishDir.current && finishRecording(finishDir.current) : transcribe.current.current && startTranscribe(transcribe.current.current.dir, transcribe.current.current.target))} unconverted={unconverted ? UNCONVERTED_SAVED : null} attachTitle={attach.phase !== "idle" ? (attach.target?.title ?? null) : null} />}
        {view.kind === "settings" && <SettingsView toUpdate={view.toUpdate} installUpdate={view.installUpdate} onBack={goBack} onSaved={() => void Promise.all([refresh(), caps.refresh(), readLive()])} relaunchBlocked={recording || transcribing || imp.job.running || queue.length > 0} />}
        {view.kind === "models" && <ModelsView onBack={goBack} />}
        {view.kind === "dictionary" && <DictionaryView onBack={goBack} notify={notify} />}
      </main>

      <aside
        id="ask-drawer"
        className="fixed inset-y-0 right-0 z-30 flex w-[min(440px,calc(100vw-var(--sidebar-w)))] flex-col overflow-y-auto border-l border-border bg-background px-5 shadow-pop animate-in slide-in-from-right-4 fade-in-0 duration-200"
        role="dialog"
        aria-labelledby="ask-drawer-title"
        hidden={!askOpen}
        onKeyDown={(e) => {
          if (e.key === "Escape" && !e.nativeEvent.isComposing) {
            e.preventDefault();
            closeAsk();
          }
        }}
      >
        <header data-tauri-drag-region className="sticky top-0 z-10 -mx-5 flex h-[52px] shrink-0 items-center justify-between gap-2 bg-background/90 px-5 backdrop-blur-md">
          <h2 id="ask-drawer-title" className="m-0 flex items-center gap-2 text-[13px] font-semibold">
            <Tact state="idle" size={20} />
            {t("택트")}
          </h2>
          <Button variant="ghost" size="icon-sm" aria-label={t("닫기 (Esc)")} onClick={closeAsk}>
            <X aria-hidden />
          </Button>
        </header>
        <AskPanel scope={GLOBAL} inputRef={askInput} notes={knownNotes} memoIds={memoIds} folders={folders} onCite={(meetingId, segId, t) => openMeeting(meetingId, { segId, t })} />
      </aside>

      {del.target && dialogText && (
        <ConfirmDialog
          title={dialogText.title}
          body={dialogText.body}
          warning={dialogText.warning}
          cancelLabel={dialogText.cancel}
          confirmLabel={del.busy ? dialogText.busy : dialogText.confirm}
          busy={del.busy}
          onCancel={() => dispatchDel({ type: "cancel" })}
          onConfirm={() => void confirmDelete()}
        />
      )}
      {quitAsk && (
        <ConfirmDialog
          title={t("녹음을 끝내고 종료할까요?")}
          body={t("지금까지 녹음한 내용은 저장됩니다. 다음에 Tractus를 열면 ‘변환 대기 중인 녹음’에서 텍스트로 변환할 수 있습니다.")}
          cancelLabel={t("계속 녹음")}
          confirmLabel={t("녹음 끝내고 종료")}
          busy={quitAsk === "closing"}
          onCancel={keepRecording}
          onConfirm={() => void quitAfterRecording()}
        />
      )}
      {afterAsk && <AfterRecordDialog seconds={afterAsk.seconds} convert={convertGate} onChoose={chooseAfter} />}
      {paletteOpen && <CommandPalette notes={meetings} actions={paletteActions} noteActions={noteActions} jumps={jumps} onOpenNote={openMeeting} onSearch={(q) => void go({ kind: "search", q })} onClose={() => setPaletteOpen(false)} />}
      {dropAsk && (
        <ConfirmDialog
          title={DROP_CONFIRM.title(dropAsk.target.title)}
          body={DROP_CONFIRM.body}
          cancelLabel={DROP_CONFIRM.cancel}
          confirmLabel={DROP_CONFIRM.confirm}
          busy={false}
          onCancel={() => setDropAsk(null)}
          onConfirm={() => {
            const { target, path } = dropAsk;
            setDropAsk(null);
            void attachFileRef.current(target, path);
          }}
        />
      )}
      {checkupOpen && <Checkup onClose={closeCheckup} />}
      {updateAsk && !checkupOpen && !asking && <UpdateDialog version={updateAsk.version} notes={updateAsk.notes} onOpen={() => closeUpdate(true)} onLater={() => closeUpdate(false)} />}
      {dropping && (
        <div className="pointer-events-none fixed inset-3 z-50 grid place-content-center gap-2 rounded-2xl border-2 border-dashed border-ring bg-background/85 text-center backdrop-blur-sm animate-in fade-in-0 zoom-in-[0.98]" aria-hidden>
          <Upload className="mx-auto size-8 text-ring" />
          <p className="m-0 text-xl font-semibold">{!convertGate.ok ? DROP_UNAVAILABLE : dropNote.current && dropCount === 1 ? DROP_LABEL(dropNote.current.title) : t("파일을 놓으면 텍스트로 변환합니다")}</p>
          <small className="text-xs text-muted-foreground">{IMPORT_EXTS.join(" · ")}</small>
        </div>
      )}
      <div className="fixed bottom-6 left-1/2 z-40 grid max-w-[min(560px,calc(100vw-32px))] -translate-x-1/2 justify-items-center gap-2" aria-live="polite">
        {toasts.map((t) => (
          <ToastItem key={t.id} toast={t} onClose={() => dismiss(t.id)} />
        ))}
      </div>
    </div>
    </OrganizeContext.Provider>
    </CapsContext.Provider>
  );
}
