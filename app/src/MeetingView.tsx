import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useAlign } from "./alignJobs";
import { api, errDetail, errText } from "./api";
import type { Notify, Seek } from "./App";
import { SPEAKER_HINT, SPEAKER_HINT_DISMISS, speakerHintVisible } from "./caps";
import { dismiss, isDismissed, speakerHintKey } from "./hintDismiss";
import { useCapabilities } from "./useCapabilities";
import {
  fmtTime,
  isImeKey,
  isMemoLineId,
  isTypingTarget,
  oneLine,
  SEEK_STEP,
  SEEK_STEP_BIG,
  segmentIndexAt,
  segText,
  speakerName,
  speakerStats,
  stepRate,
  transcriptRows,
  replayStart,
  type Segment,
} from "./lib";
import { ErrorDetail } from "./ErrorDetail";
import { locale, t } from "./i18n";
import type { DeleteTarget } from "./remove";
import { deleteMark, editMark } from "./marks";
import { PrintSheet } from "./PrintSheet";
import type { SummaryDoc } from "./summaries";
import { SpeakerMenu, SpeakersBar, type MenuTarget, type MergeAsk } from "./Speakers";
import { CoachMark } from "./CoachMark";
import { markOnboard, readOnboard } from "./onboarding";
import { FindBar } from "./TranscriptTools";
import { MemoEditor, TitleEditor, type MemoTarget } from "./MemoView";
import { NoteOrganizer } from "./NoteOrganizer";
import { LOCK_NOTICE, type AttachControls } from "./attach";
import { ConvertPanel } from "./ConvertPanel";
import { useConvertJob } from "./convertJobs";
import { CONVERT_FIRST, deleteBlockedWhileConverting, isRecorded, keptNotice, makeBlockedReason, recordedStats, type ConvertControls } from "./recorded";
import { exportFormatsFor, flushMemos, isMemo, memoLineNumbers, memoLineSegments, SAVE_STATUS, segmentSpans, type SaveState } from "./memo";
import { Button } from "@/components/ui/button";
import { cn } from "@/components/ui/utils";
import { PolishBar } from "./PolishControls";
import { RecordPill } from "./RecordPill";
import { usePlayback } from "./note/usePlayback";
import { useNote } from "./note/useNote";
import { NoteViewProvider, type NoteView } from "./note/NoteViewContext";
import { useFind } from "./note/useFind";
import { useNoteExport } from "./note/useNoteExport";
import { usePolishReview } from "./note/usePolishReview";
import { useReadingHighlights } from "./note/useReadingHighlights";
import { useRail } from "./note/useRail";
import { useTactShortcuts } from "./tact/useTact";
import { pushRunning, tactActions, tactBusy, type TactJob } from "./tact/actions";
import { effectiveDockPos, readDockPos, readTalk, writeDockPos, type DockPos } from "./tact/prefs";
import { INTRO, offerKey, recordingMemos, tactOffer } from "./tact/offer";
import { useLlmServices } from "./LlmServicePicker";
import { NotePlayer } from "@/components/note/NotePlayer";
import { NoteDock } from "@/components/note/NoteDock";
import { NoteHeader } from "@/components/note/NoteHeader";
import { NoteRail } from "@/components/note/NoteRail";
import { SegmentRow } from "@/components/note/SegmentRow";
import { MemoRow } from "@/components/note/MemoRow";
import { livePolish, nextSuggestion, pendingIds, suggestionMarks } from "./polish";
import { Empty } from "@/components/ui/empty";
import { isMod } from "./platform";

export type ExportReq = { id: string; format: string; nonce: number };

export function MeetingView({
  id,
  seek,
  onChanged,
  onEdited,
  notify,
  onDelete,
  attach,
  convert,
  summaryStale = false,
  exportReq,
  justConverted = false,
  recording = false,
}: {
  id: string;
  seek?: Seek;
  onChanged: () => void;
  onEdited?: (id: string, updatedAt: string) => void;
  notify: Notify;
  onDelete: (t: DeleteTarget) => void;
  attach?: AttachControls;
  convert?: ConvertControls;
  summaryStale?: boolean;
  exportReq?: ExportReq;
  justConverted?: boolean;
  recording?: boolean;
}) {
  const note = useNote({ id, summaryStale, notify, onEdited, onChanged });
  const { detail, commit, summaryRev, refresh: refreshNote } = note.data;
  const { editSeq, editSeqRef, editKinds } = note.seq;
  const { memoRev, onMemoSaved, sendToMemo } = note.memo;
  const { editing, serial, editError, setEditError } = note.queue;
  const { editSpeakers, renameSpeaker } = note.speakers;
  const { saveText, undo } = note.text;
  const { saveMarks, renameNote } = note;
  const [error, setError] = useState<{ text: string; detail: string | null } | null>(null);
  const memoNote = !!detail && isMemo(detail.info);
  const memoRef = useRef(false);
  memoRef.current = memoNote;
  const recordedRef = useRef(false);
  recordedRef.current = !!detail && isRecorded(detail.info);
  const [memoSave, setMemoSave] = useState<SaveState>({ status: "saved" });
  const [memoPick, setMemoPick] = useState<MemoTarget | null>(null);
  const list = useRef<HTMLOListElement>(null);
  const pb = usePlayback(detail?.audio_path);
  const { audio, pos, setDuration, playing, follow, setFollow, seekTo, setRate } = pb;

  const load = useCallback(async () => {
    try {
      const d = await api.loadMeeting(id);
      commit(d);
      setDuration(d.info.duration_sec);
    } catch (e) {
      setError({ text: errText(e), detail: errDetail(e) });
    }
  }, [id, commit]);
  useEffect(() => void load(), [load]);

  const [summaryRunning, setSummaryRunning] = useState(false);
  const [enhanceRunning, setEnhanceRunning] = useState(false);
  const [minutesRunning, setMinutesRunning] = useState(false); // 회의록 탭이 회의록을 만드는 중 (삭제를 막는다)  // words-ok: 회의록은 문서 이름
  const [selectedSummary, setSelectedSummary] = useState<SummaryDoc | null>(null);
  const memoBusy = memoSave.status === "saving";

  const segments = detail?.segments ?? [];
  const hasWords = segments.some((s) => !!s.words?.length);
  const align = useAlign(id);
  const alignWasRunning = useRef(align.job.running);
  useEffect(() => {
    if (alignWasRunning.current && !align.job.running && !align.job.error) void load();
    alignWasRunning.current = align.job.running;
  }, [align.job.running, align.job.error, load]);
  const convertJob = useConvertJob(id);
  const [fresh, setFresh] = useState(justConverted);
  useEffect(() => {
    if (justConverted) setFresh(true);
  }, [justConverted]);
  const convertWasRunning = useRef(convertJob.running);
  useEffect(() => {
    if (convertWasRunning.current && !convertJob.running && !convertJob.error) {
      void load();
      setFresh(true);
    }
    convertWasRunning.current = convertJob.running;
  }, [convertJob.running, convertJob.error, load]);
  const speakers = detail?.speakers ?? {};
  const stats = useMemo(() => speakerStats(segments, speakers), [detail]);
  const diarized = stats.length > 0;
  const caps = useCapabilities();
  const alignGate = caps.can("align");
  const diarizeGate = caps.can("diarize");
  const [hintGone, setHintGone] = useState(() => isDismissed(speakerHintKey(id)));
  const slotOf = useMemo(() => new Map(stats.map((s) => [s.label, s.slot])), [stats]);
  const [only, setOnly] = useState<string | null>(null);
  const filter = only && stats.some((s) => s.label === only) ? only : null;
  useEffect(() => {
    if (only && !filter) setOnly(null);
  }, [only, filter]);
  const rows = useMemo(() => transcriptRows(segments, detail?.memos ?? [], filter), [detail, filter]);
  const visible = useMemo(() => (filter ? segments.filter((s) => s.speaker === filter) : segments), [detail, filter]);
  const visibleRef = useRef(visible);
  visibleRef.current = visible;

  const [menu, setMenu] = useState<MenuTarget | null>(null);
  const [renaming, setRenaming] = useState<string | null>(null);
  const [merge, setMerge] = useState<MergeAsk | null>(null);
  const { polish, deciding, polishLive, polishAt, jumpTo, decidePolish } = usePolishReview({
    id,
    notify,
    note,
    setFollow,
    list,
  });
  const [editingId, setEditingId] = useState<string | null>(null);
  const startEdit = useCallback((seg: Segment) => setEditingId(seg.id), []);
  const finishEdit = useCallback(
    (seg: Segment, raw: string | null) => {
      setEditingId(null);
      if (raw === null) return;
      const text = oneLine(raw);
      if (!text) return setEditError(t("빈 내용은 저장할 수 없습니다. 원래 내용을 그대로 둡니다"));
      if (text !== oneLine(segText(seg))) saveText([{ id: seg.id, text }], true);
    },
    [saveText],
  );

  const openChip = useCallback((seg: Segment, anchor: HTMLElement) => setMenu({ kind: "seg", seg, anchor }), []);
  const starts = useMemo(() => new Map(segments.map((s) => [s.id, s.start])), [detail]);
  const active = segmentIndexAt(segments, pos);

  const exp = useNoteExport({ id, detail, memoNote, selectedSummary, serial, notify });
  const doneReq = useRef(0);
  useEffect(() => {
    if (!exportReq || !detail || exportReq.nonce === doneReq.current) return;
    doneReq.current = exportReq.nonce;
    if (exportReq.format === "obsidian") return void exp.toObsidian();
    if (exportReq.format === "print") return void flushMemos().then((ok) => ok && exp.setPrintNonce((n) => n + 1));
    const f = exportFormatsFor(memoNote, isRecorded(detail.info)).find((x) => x.format === exportReq.format);
    if (f) void exp.exportAs(f);
  }, [exportReq, detail]);

  const railState = useRail(memoNote, memoRef, setMemoPick);
  const { railCollapsed, openMemoLine } = railState;
  const tact = useTactShortcuts(railState.openTab, () => void polish.start(flushMemos));
  const [jobs, setJobs] = useState<TactJob[]>([]);
  const askRunning = tact.askPhase !== null;
  useEffect(() => {
    const on: Record<TactJob, boolean> = { polish: polish.running, summary: summaryRunning, minutes: minutesRunning, enhance: enhanceRunning, ask: askRunning };
    setJobs((o) => (Object.keys(on) as TactJob[]).reduce((acc, j) => (acc.includes(j) === on[j] ? acc : pushRunning(acc, j, on[j])), o));
  }, [polish.running, summaryRunning, minutesRunning, enhanceRunning, askRunning]);
  const [dockPos, setDockPos] = useState<DockPos>(() => readDockPos());
  const [narrow, setNarrow] = useState(() => window.matchMedia("(max-width: 1180px)").matches);
  useEffect(() => {
    const mq = window.matchMedia("(max-width: 1180px)");
    const on = () => setNarrow(mq.matches);
    mq.addEventListener("change", on);
    return () => mq.removeEventListener("change", on);
  }, []);
  const dockShown = effectiveDockPos(dockPos, narrow);
  const llm = useLlmServices("summary");
  const [bubble, setBubble] = useState<{ kind: "intro" | "summary" | "enhance"; text: string; action?: string } | null>(null);
  const talked = useRef(false);
  useEffect(() => {
    if (talked.current || !detail || !llm.loaded || recording) return;
    if (!readOnboard().tactIntro) {
      talked.current = true;
      return setBubble({ kind: "intro", text: INTRO });
    }
    const o = tactOffer({
      justConverted: fresh,
      talk: readTalk(),
      recording,
      hasProvider: llm.registered.length > 0 || llm.fixed,
      segments: detail.segments.length,
      speakers: speakerStats(detail.segments, detail.speakers ?? {}).length,
      memos: recordingMemos(detail.memos),
      offered: (k) => isDismissed(offerKey(k, id)),
    });
    if (!o) return;
    talked.current = true;
    dismiss(offerKey(o.kind, id));
    setBubble(o);
  }, [detail, llm.loaded, llm.registered.length, llm.fixed, fresh, recording, id]);
  const closeBubble = () => {
    if (bubble?.kind === "intro") markOnboard("tactIntro");
    setBubble(null);
  };
  const memoSegs = useMemo(() => memoLineSegments(detail?.note_memo), [detail?.note_memo]);
  const onCite = useCallback(
    (_m: string, segId: string, sec: number) => (memoRef.current || isMemoLineId(segId) ? openMemoLine(segId) : seekTo(sec)),
    [seekTo, openMemoLine],
  );

  const appliedSeek = useRef<number | null>(null);
  useEffect(() => {
    if (!detail || !seek || appliedSeek.current === seek.nonce) return;
    appliedSeek.current = seek.nonce;
    if (memoRef.current) return;
    if (seek.segId && isMemoLineId(seek.segId)) return openMemoLine(seek.segId);
    const sec = seek.segId !== undefined ? (starts.get(seek.segId) ?? seek.t ?? 0) : (seek.t ?? 0);
    seekTo(sec, false);
  }, [detail, seek, starts, seekTo, openMemoLine]);

  const { find, setFind, setCur, findInput, matches, curMatch, curIndex, replace } = useFind({ visible, rows, editingId, list, saveText, setEditError, notify });
  const holding = !!(menu || renaming || merge || editingId);
  useReadingHighlights({ segments, rows, editingId, list, audio, playing, pos, active, follow, setFollow, holding, curMatch, detailKey: detail });

  // Quirk: 한글 입력 상태에서는 e.key가 "ㅠ"·"ㅏ"라 e.code로 본다.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (isImeKey(e) || memoRef.current) return;
      if (isMod(e) && e.code === "KeyF") {
        if (recordedRef.current) return;
        e.preventDefault();
        if (findInput.current) findInput.current.select();
        else setFind({ q: "", r: "", glossary: false });
        return;
      }
      if (e.defaultPrevented || isTypingTarget(e.target)) return;
      if (isMod(e) && !e.shiftKey && e.code === "KeyZ") {
        e.preventDefault();
        undo();
        return;
      }
      if (e.metaKey || e.ctrlKey || e.altKey) return;
      const a = audio.current;
      if (!a) return;
      if (e.code === "Space" && !(e.target instanceof HTMLButtonElement)) {
        e.preventDefault();
        if (a.paused) void a.play().catch(() => {});
        else a.pause();
      } else if (e.code === "ArrowLeft" || e.code === "ArrowRight") {
        e.preventDefault();
        const step = e.shiftKey ? SEEK_STEP_BIG : SEEK_STEP;
        seekTo(a.currentTime + (e.code === "ArrowLeft" ? -step : step), !a.paused);
      } else if (e.code === "KeyR" && !e.shiftKey) {
        const to = replayStart(visibleRef.current, a.currentTime);
        if (to !== null) {
          e.preventDefault();
          seekTo(to, true);
        }
      } else if (e.shiftKey && (e.code === "Comma" || e.code === "Period")) {
        e.preventDefault();
        setRate((r) => stepRate(r, e.code === "Period" ? 1 : -1));
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [seekTo, undo]);

  useEffect(() => {
    if (detail?.info.sample) markOnboard("sampleOpened");
  }, [detail?.info.sample]);

  if (error)
    return (
      <div className="page-error m-auto max-w-md p-8 text-center text-[13px] text-destructive">
        <p>{error.text}</p>
        <ErrorDetail detail={error.detail} />
      </div>
    );
  if (!detail) return <p className="page-loading m-0 grid h-full place-items-center text-[13px] text-muted-foreground">{t("불러오는 중…")}</p>;

  const { info } = detail;
  const recorded = isRecorded(info);
  const convertBlock = deleteBlockedWhileConverting(convert?.slot ?? (convertJob.running ? "running" : null));
  const created = info.created_at ? new Date(info.created_at) : null;
  const spans = memoNote ? segmentSpans(detail.body ?? "", segments) : null;
  const memoNoteLines =
    spans &&
    new Map(
      segments.flatMap((s) => {
        const n = s.line ?? spans.get(s.id)?.line;
        return n ? [[s.id, n] as [string, number]] : [];
      }),
    );
  const memoLines = memoNoteLines ?? memoLineNumbers(detail.note_memo);
  const rail = memoNote ? new Map<string, number>() : starts;
  const memoTarget: MemoTarget | null = memoNote
    ? [memoPick, seek?.segId ? { segId: seek.segId, nonce: seek.nonce } : null].reduce<MemoTarget | null>((a, b) => (!b || (a && a.nonce >= b.nonce) ? a : b), null)
    : memoPick;
  const noteBody = detail.note_memo?.body ?? "";
  const bodyChars = (detail.body ?? "").length;
  const polishMap = new Map([...livePolish(segments, polish.running ? polish.live : (detail.polish ?? []))].filter(([k]) => !deciding.has(k)));
  polishLive.current = polishMap;
  const glowing = polish.running ? pendingIds(segments, polish.ranges) : null;
  const deleteWhy = convertBlock ?? (align.job.running || summaryRunning || enhanceRunning || minutesRunning || polish.running || attach?.lock ? t("작업이 끝난 뒤에 삭제할 수 있습니다") : null);
  const polishOff = recorded ? CONVERT_FIRST : editing || memoBusy ? t("저장이 끝난 뒤에 교정할 수 있습니다") : null;
  const hasSegments = segments.length > 0;
  const saving = editing || memoBusy;
  const tactMenu = tactActions({
    memoNote,
    recorded,
    hasSegments,
    polishOff,
    polishAgain: (detail.polish?.length ?? 0) > 0,
    polishProvider: llm.providerLabel,
    summaryOff: saving || attach?.lock ? t("저장이 끝난 뒤에 요약할 수 있습니다") : null,
    minutesOff: makeBlockedReason({ recorded, hasSegments, busy: saving }, t("저장이 끝난 뒤에 만들 수 있습니다")),
    enhanceOff: makeBlockedReason({ recorded, hasSegments, busy: saving }, t("저장이 끝난 뒤에 완성할 수 있습니다")),
  });
  const busy = tactBusy(jobs, { polish, ask: tact.askPhase });

  const noteView: NoteView = {
    id,
    memoNote,
    recorded,
    hasSegments: segments.length > 0,
    notify,
    onChanged,
    summaryRev,
    refreshNote,
    edit: { editSeq, editSeqRef, editKinds },
    busy: editing || memoBusy,
    attach,
    seekTo,
    openMemoLine,
    starts,
    railStarts: rail,
    memoLines,
    setRunning: { summary: setSummaryRunning, minutes: setMinutesRunning, enhance: setEnhanceRunning },
    tactReq: tact.tactReq,
    doneTact: tact.doneTact,
    setAskPhase: tact.setAskPhase,
  };

  const dock = (
    <NoteDock
      rail={railState}
      memoNote={memoNote}
      recorded={recorded}
      busy={busy}
      progress={jobs.at(-1) === "polish" && polish.total ? polish.done / polish.total : null}
      actions={tactMenu}
      onAction={tact.runTact}
      onFind={() => (findInput.current ? findInput.current.select() : setFind({ q: "", r: "", glossary: false }))}
      pos={dockPos}
      shown={dockShown}
      onMove={(p) => {
        setDockPos(p);
        writeDockPos(p);
      }}
      bubble={
        bubble && {
          text: bubble.text,
          action: bubble.action,
          onAction: bubble.kind === "intro" ? undefined : () => {
            const kind = bubble.kind;
            closeBubble();
            if (kind !== "intro") tact.runTact(kind);
          },
          onClose: closeBubble,
        }
      }
    />
  );

  return (
    <div className={cn("meeting grid h-full max-[1180px]:block max-[1180px]:overflow-y-auto", railCollapsed ? "is-rail-collapsed grid-cols-[minmax(0,1fr)_52px]" : "grid-cols-[minmax(0,1fr)_var(--rail)]")}>
      <article className="transcript-col relative col-start-1 row-start-1 flex min-h-0 flex-col overflow-y-auto max-[1180px]:overflow-visible" onWheel={() => playing && setFollow(false)} onScroll={() => menu && setMenu(null)}>
        <NoteHeader
          id={id}
          created={created}
          title={info.title}
          memoNote={memoNote}
          recorded={recorded}
          hasSegments={segments.length > 0}
          hasWords={hasWords}
          hasAudio={!!detail.audio_path}
          align={align}
          alignGate={alignGate}
          attach={attach}
          exp={exp}
          deleteWhy={deleteWhy}
          onDelete={() => onDelete({ kind: "note", id, title: info.title, dir: info.dir, memo: memoNote, withMemo: !memoNote && memoLines.size > 0 })}
        />
        {find && (
          <FindBar
            state={find}
            onChange={setFind}
            count={matches.length}
            current={curIndex}
            onStep={(d) => setCur((curIndex + d + matches.length) % Math.max(1, matches.length))}
            onReplace={() => replace(false)}
            onReplaceAll={() => replace(true)}
            onClose={() => setFind(null)}
            inputRef={findInput}
          />
        )}
        <div className={cn("mx-auto flex w-full max-w-[860px] flex-1 flex-col px-6", memoNote ? "pb-10" : "")}>
        <header className={cn("meeting-head pt-4 pb-5", !memoNote && "mb-2 border-b border-border", !memoNote && "pl-[var(--time-col)]")}>
          <TitleEditor title={info.title} onSave={renameNote} onReject={(error) => notify({ text: error, error: true })} />
          <div className="mt-2.5 flex flex-wrap items-center gap-x-3 gap-y-2">
            {memoNote ? (
              <p className="meeting-stats m-0 text-xs text-muted-foreground tabular-nums">
                {t("메모")} · {t("줄 {n}개", { n: info.segments })} · {t("{n}자", { n: bodyChars === 1 ? 1 : bodyChars.toLocaleString(locale()) })}
                {memoSave.status !== "failed" && SAVE_STATUS[memoSave.status] && <span role="status"> · {SAVE_STATUS[memoSave.status]}</span>}
              </p>
            ) : recorded ? (
              <p className="meeting-stats m-0 text-xs text-muted-foreground tabular-nums">{recordedStats(info.duration_sec, detail.memos.length)}</p>
            ) : (
              <p className="meeting-stats m-0 text-xs text-muted-foreground tabular-nums" title={t("대화를 두 번 누르거나 Enter를 눌러 내용을 수정합니다")}>
                {fmtTime(info.duration_sec)} · {t("대화 {n}개", { n: info.segments })}
                {detail.memos.length > 0 && " · " + t("녹음 중 메모 {n}개", { n: detail.memos.length })}
              </p>
            )}
            <NoteOrganizer id={id} />
          </div>
          {!memoNote && !diarized && !diarizeGate.ok && speakerHintVisible({ diarize: diarizeGate, isRecording: true, segments: segments.length, speakers: stats.length, dismissed: hintGone }) && (
            <p className="speaker-hint mt-4 mb-0 flex flex-wrap items-center gap-x-2 gap-y-1 rounded-md border border-border bg-muted px-3 py-2 text-xs text-muted-foreground" role="status">
              <span className="mr-auto">{SPEAKER_HINT}</span>
              {diarizeGate.fix && (
                <Button variant="outline" size="sm" className="h-6" onClick={() => diarizeGate.fix && caps.fixAction(diarizeGate.fix)}>
                  {diarizeGate.fix.label}
                </Button>
              )}
              <Button
                variant="ghost"
                size="sm"
                className="h-6"
                onClick={() => {
                  dismiss(speakerHintKey(id));
                  setHintGone(true);
                }}
              >
                {SPEAKER_HINT_DISMISS}
              </Button>
            </p>
          )}
          <CoachMark id="transcript" side="top" align="start" anchor=".seg-time" ready={!memoNote && !recorded && segments.length > 0} />
          <CoachMark id="speakers" anchor="#speakers-title" ready={!memoNote && diarized} />
          <CoachMark id="export" />
          {!memoNote && diarized && (
            <SpeakersBar
              stats={stats}
              attendees={detail.attendees}
              only={filter}
              onFilter={setOnly}
              busy={editing}
              renaming={renaming}
              merge={merge}
              onRename={(label, name, remember) => {
                setRenaming(null);
                renameSpeaker(label, name, remember);
              }}
              onStartRename={setRenaming}
              onCancelRename={() => setRenaming(null)}
              onAskMerge={setMerge}
              onMerge={() => {
                if (merge) void editSpeakers({ op: "merge", ...merge });
                setMerge(null);
              }}
              onCancelMerge={() => setMerge(null)}
              onMenu={(label, anchor) => setMenu({ kind: "speaker", label, anchor })}
              onConfirm={(label, name) => void editSpeakers({ op: "rename", label, name })}
              onDismiss={(label) => void editSpeakers({ op: "dismiss", label })}
            />
          )}
        </header>

        {memoNote && (
          <MemoEditor id={id} initial={detail.body ?? ""} savedBody={detail.body ?? ""} segments={segments} target={memoTarget} notify={notify} onSaved={onMemoSaved} onState={setMemoSave} locked={attach?.lock ? LOCK_NOTICE[attach.lock] : null} />
        )}
        {!memoNote && recorded && convert && <ConvertPanel id={id} job={convertJob} controls={convert} kept={keptNotice(info.tracks_bytes, info.created_at, Date.now())} />}
        {!memoNote && !recorded && segments.length === 0 && (
          <Empty className="transcript-empty my-6" role="status" title={t("인식된 대화가 없습니다")}>
            {t("이 녹음에서 말소리를 찾지 못했습니다. 아래 플레이어로 녹음된 소리를 확인해 보세요. 마이크가 멀었거나 녹음이 너무 짧았을 수 있습니다.")}
          </Empty>
        )}
        {!memoNote && <PolishBar live={polishMap} marks={suggestionMarks(segments, polishMap)} running={polish.running} busy={deciding.size > 0} onDecide={decidePolish} onJump={(to) => { const n = to ?? nextSuggestion(segments, polishMap, polishAt.current); if (n) jumpTo(n); }} />}
        {!memoNote && <ol className={`transcript ${diarized ? "has-speakers" : ""} ${polish.running ? "is-polishing" : ""}`} ref={list}>
          {rows.map((r, i) =>
            r.kind === "seg" ? (
              <SegmentRow
                key={r.seg.id}
                seg={r.seg}
                index={r.index}
                isActive={r.index === active}
                isEditing={r.seg.id === editingId}
                isFind={r.seg.id === curMatch?.id}
                order={i}
                onSeek={seekTo}
                onEdit={startEdit}
                onEditDone={finishEdit}
                speaker={diarized ? speakerName(r.seg.speaker, speakers) : undefined}
                slot={slotOf.get(r.seg.speaker ?? "")}
                turnStart={!!r.turnStart}
                flow={!!r.flow}
                onChip={openChip}
                suggestion={polishMap.get(r.seg.id)}
                glowing={!!glowing?.has(r.seg.id)}
                deciding={deciding.size > 0}
                onDecide={decidePolish}
                onListen={pb.playClip}
              />
            ) : (
              <MemoRow
                key={`m${i}`}
                memo={r.memo}
                onSeek={seekTo}
                onSave={(text) => saveMarks(editMark(detail.memos, detail.memos.indexOf(r.memo), text))}
                onDelete={() => saveMarks(deleteMark(detail.memos, detail.memos.indexOf(r.memo)))}
              />
            ),
          )}
        </ol>}
        </div>

        <div className="sticky bottom-0 z-10 mt-auto bg-background/90 backdrop-blur-md">
        {dockShown !== "side" && dock}
        {!memoNote && <NotePlayer pb={pb} audioPath={detail.audio_path} marks={detail.memos} visible={visible} filter={filter} editing={editing} editError={editError} />}
        <RecordPill memoNote={memoNote} attach={attach} target={{ id, title: info.title }} />
        </div>
        {!memoNote && menu && (
          <SpeakerMenu
            target={menu}
            stats={stats}
            attendees={detail.attendees}
            busy={editing}
            onClose={() => setMenu(null)}
            onSet={(segment, label) => void editSpeakers({ op: "set", segment, label })}
            onRename={renameSpeaker}
            onStartRename={setRenaming}
            onAskMerge={setMerge}
          />
        )}
      </article>
      {polish.running && <div aria-hidden className="polish-frame pointer-events-none col-start-1 row-start-1 max-[1180px]:hidden" />}
      {dockShown === "side" && (
        <div className="pointer-events-none relative z-20 col-start-1 row-start-1 max-[1180px]:hidden">
          <div className="absolute inset-y-3 right-3 flex items-center [&_[role=toolbar]]:pointer-events-auto">{dock}</div>
        </div>
      )}

      <NoteViewProvider value={noteView}>
        <NoteRail
          rail={railState}
          onSelectSummary={setSelectedSummary}
          sendToMemo={sendToMemo}
          onCite={onCite}
          memoTab={{ target: memoTarget, body: noteBody, segments: memoSegs, rev: memoRev, onSaved: onMemoSaved, onState: setMemoSave }}
        />
      </NoteViewProvider>
      {exp.printable && <PrintSheet doc={exp.printable} />}
    </div>
  );
}
