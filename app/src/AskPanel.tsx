import { listen } from "@tauri-apps/api/event";
import { Fragment, useEffect, useRef, useState } from "react";
import { api, errFull, errText, type ChatEntry } from "./api";
import { ErrorDetail } from "./ErrorDetail";
import { t } from "./i18n";
import { answerParts, askReduce, citeLabel, citeTarget, isAsking, isMemoCite, isNoteGone, askFolder, isTaggedMemo, scopeLabel, sendNotice, START_ASK, trimHistory, turnsHistory, type AskEvent, type AskPhase, type AskSource, type AskState, type LlmConfig } from "./ask";
import { APP_ERROR, fmtTime, isImeKey } from "./lib";
import { KEY_CHANGED, llmErrorView, providerDisplayName } from "./llmKey";
import { LlmServicePicker, useLlmServices } from "./LlmServicePicker";
import { OpenSettings } from "./OpenSettings";
import { flushMemos } from "./memo";
import { NOTE_GONE } from "./remove";
import { buildFolderTree, folderPath, visibleRows, type Folder } from "./organize";
import { FILLER_AFTER_MS, fillerFor, tactLine } from "./tact/lines";
import { useElapsed } from "./tact/useElapsed";
import { useTactRequest } from "./tact/useTact";
import type { BotState } from "./tact/types";
import { ArrowUp, CalendarRange, ChevronRight, Square } from "lucide-react";
import { CHIP } from "@/components/panel/chip";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { inputClass } from "@/components/ui/input";
import { Select } from "@/components/ui/select";
import { Tact } from "@/components/ui/tact";
import { cn } from "@/components/ui/utils";

export type AskScope = { kind: "meeting"; id: string; starts: Map<string, number>; memoLines?: Map<string, number>; memoNote?: boolean } | { kind: "global" };
type Turn = { id: string; question: string; state: AskState; providerLabel?: string | null };
type OnCite = (meetingId: string, segId: string, t: number) => void;

const fromEntry = (e: ChatEntry, i: number): Turn => ({
  id: `h${i}`,
  question: e.question,
  state: { ...START_ASK, phase: "done", answer: e.answer, citations: e.citations, provider: e.provider, model: e.model },
});

export function AskPanel({
  scope,
  onCite,
  inputRef,
  notes,
  memoIds,
  folders = [],
  request,
  onRequestDone,
  onPhase,
}: {
  scope: AskScope;
  onCite: OnCite;
  inputRef?: React.RefObject<HTMLTextAreaElement | null>;
  notes?: ReadonlySet<string> | null;
  memoIds?: ReadonlySet<string>;
  folders?: readonly Folder[];
  request?: { nonce: number; question: string } | null;
  onRequestDone?: (nonce: number) => void;
  onPhase?: (p: AskPhase | null) => void;
}) {
  const meetingId = scope.kind === "meeting" ? scope.id : null;
  const [turns, setTurns] = useState<Turn[]>([]);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [llm, setLlm] = useState<LlmConfig | null>(null);
  const [draft, setDraft] = useState("");
  const [range, setRange] = useState({ from: "", to: "" });
  const [rangeOpen, setRangeOpen] = useState(false);
  const [pickedFolder, setFolder] = useState("");
  const folder = askFolder(pickedFolder, folders.map((f) => f.id));
  const services = useLlmServices("ask");
  const provider = services.provider;
  const composing = useRef(false);
  const running = turns.find((x) => isAsking(x.state));
  const runningId = useRef<string | null>(null);
  runningId.current = running?.id ?? null;

  useEffect(() => {
    if (!meetingId) return;
    let alive = true;
    api.loadChat(meetingId).then(
      (entries) => alive && setTurns((ts) => [...entries.map(fromEntry), ...ts]),
      (e) => alive && setLoadError(t("지난 질문을 읽지 못했습니다: {error}", { error: errText(e) })),
    );
    return () => {
      alive = false;
    };
  }, [meetingId]);

  useEffect(() => {
    const refetch = () => void api.llmConfig(provider).then(setLlm, () => setLlm(null));
    refetch();
    window.addEventListener(KEY_CHANGED, refetch);
    return () => window.removeEventListener(KEY_CHANGED, refetch);
  }, [provider]);

  useEffect(() => {
    const un = listen<AskEvent>("ask", ({ payload: ev }) => setTurns((ts) => ts.map((x) => (x.id === ev.job ? { ...x, state: askReduce(x.state, ev) } : x))));
    return () => void un.then((f) => f());
  }, []);

  const phase = running?.state.phase ?? null;
  useEffect(() => onPhase?.(phase), [phase, onPhase]);
  useEffect(() => () => onPhase?.(null), [onPhase]);

  useEffect(() => () => void (runningId.current && api.askCancel(runningId.current).catch(() => {})), []);

  const end = useRef<HTMLDivElement>(null);
  const pinned = useRef(true);
  useEffect(() => {
    const el = end.current;
    if (!el) return;
    const io = new IntersectionObserver(([e]) => (pinned.current = e.isIntersecting), { rootMargin: "0px 0px 120px 0px" });
    io.observe(el);
    return () => io.disconnect();
  }, []);
  useEffect(() => {
    if (pinned.current) end.current?.scrollIntoView({ block: "end" });
  }, [turns]);

  const flushing = useRef(false);
  const send = async (text?: string) => {
    const question = (text ?? draft).trim();
    if (!question || running || flushing.current) return;
    flushing.current = true;
    const saved = await flushMemos().finally(() => (flushing.current = false));
    if (!saved) return;
    const job = crypto.randomUUID();
    const history = trimHistory(turnsHistory(turns));
    const providerLabel = services.providerLabel ?? providerDisplayName(llm?.provider, null, llm?.host, llm?.name);
    pinned.current = true;
    setTurns((ts) => [...ts, { id: job, question, state: START_ASK, providerLabel }]);
    if (text === undefined) setDraft("");
    try {
      await api.askStart({ job, meeting: meetingId, from: range.from || null, to: range.to || null, folder: folder || null, question, history, provider });
    } catch (e) {
      setTurns((ts) => ts.map((x) => (x.id === job ? { ...x, state: { ...x.state, phase: "error", error: errFull(e), errorCode: APP_ERROR } } : x)));
    }
  };
  useTactRequest(request ? { action: "ask", ...request } : null, onRequestDone, "ask", services.loaded && !running && !flushing.current, false, (r) => void send(r.question));

  const cancel = () => {
    if (!running) return;
    setTurns((ts) => ts.map((x) => (x.id === running.id ? { ...x, state: { ...x.state, phase: "cancelled" } } : x)));
    api.askCancel(running.id).catch(() => {});
  };

  const notice = llm && sendNotice(llm);

  return (
    <div className="flex flex-1 flex-col">
      {turns.length === 0 && (
        <p className="m-0 mb-4 max-w-[34ch] text-[13px] leading-relaxed text-muted-foreground">
          {meetingId
            ? t("이 노트 내용을 바탕으로 AI가 답변합니다. 답변 속 시각을 누르면 그 부분으로 이동합니다.")
            : t("모든 노트 내용을 바탕으로 AI가 답변합니다. 시각을 누르면 그 노트의 해당 부분을 엽니다.")}
        </p>
      )}
      {turns.length === 0 && (
        <ul className="m-0 mb-4 flex list-none flex-col items-start gap-1.5 p-0" aria-label={t("예시 질문")}>
          {(meetingId ? EXAMPLES_NOTE : EXAMPLES_ALL).map((q) => (
            <li key={q}>
              <button
                type="button"
                className="rounded-full border border-border bg-background px-3 py-1 text-left text-xs text-muted-foreground outline-none transition-colors hover:bg-accent hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring"
                onClick={() => {
                  setDraft(q);
                  inputRef?.current?.focus();
                }}
              >
                {q}
              </button>
            </li>
          ))}
        </ul>
      )}
      {loadError && <p className="m-0 mb-3 text-xs text-destructive">{loadError}</p>}
      <ol className="m-0 flex flex-1 list-none flex-col gap-7 p-0" aria-label={t("질문과 답변")}>
        {turns.map((x, i) => (
          <TurnItem key={x.id} turn={x} index={i} scope={scope} onCite={onCite} notes={notes} memoIds={memoIds} />
        ))}
      </ol>
      <div ref={end} aria-hidden />

      <form
        className={cn("sticky bottom-0 mt-4 flex flex-col gap-2 pt-2 pb-4", "bg-background")}
        onSubmit={(e) => {
          e.preventDefault();
          void send();
        }}
      >
        {!meetingId && (folders.length > 0 || (!rangeOpen && !range.from && !range.to)) && (
          <div className="flex flex-wrap items-center gap-2">
            {folders.length > 0 && (
              <Select className="h-7 max-w-[16rem] text-xs" aria-label={t("질문할 폴더")} value={folder} onChange={(e) => setFolder(e.target.value)}>
                <option value="">{t("모든 폴더")}</option>
                <option value="none">{t("폴더 없음")}</option>
                {visibleRows(buildFolderTree(folders, []), new Set(folders.map((f) => f.id))).map((n) => (
                  <option key={n.folder.id} value={n.folder.id}>
                    {folderPath(folders, n.folder.id)}
                  </option>
                ))}
              </Select>
            )}
            {!rangeOpen && !range.from && !range.to && (
              <Button type="button" variant="ghost" size="sm" className="h-7 px-2 text-xs text-muted-foreground" onClick={() => setRangeOpen(true)}>
                <CalendarRange aria-hidden />
                {t("기간 지정")}
              </Button>
            )}
          </div>
        )}
        {!meetingId && (rangeOpen || !!range.from || !!range.to) && (
          <fieldset className="m-0 flex min-w-0 items-center gap-1.5 border-0 p-0 text-xs text-muted-foreground">
            <legend className="float-left mr-1 p-0 font-medium">{t("기간")}</legend>
            <input type="date" className={DATE} aria-label={t("시작 날짜")} value={range.from} max={range.to || undefined} onChange={(e) => setRange({ ...range, from: e.target.value })} />
            <span aria-hidden>–</span>
            <input type="date" className={DATE} aria-label={t("끝 날짜")} value={range.to} min={range.from || undefined} onChange={(e) => setRange({ ...range, to: e.target.value })} />
          </fieldset>
        )}
        <div className="flex flex-col rounded-xl border border-border bg-background transition-[border-color,box-shadow] focus-within:border-border-strong focus-within:shadow-sm">
          <textarea
            ref={inputRef}
            className="max-h-[14em] min-h-[3.25rem] w-full resize-none border-0 bg-transparent px-3 pt-2.5 pb-1 text-[14px] leading-6 outline-none [field-sizing:content] placeholder:text-subtle-foreground"
            rows={2}
            maxLength={2000}
            value={draft}
            placeholder={meetingId ? t("예: 예산은 얼마로 정했나요?") : t("예: 지난주 노트들에서 정한 출시일은?")}
            aria-label={meetingId ? t("이 노트에 대해 택트에게 질문") : t("택트에게 질문")}
            aria-description={t("Enter 보내기, Shift+Enter 줄바꿈")}
            onChange={(e) => setDraft(e.target.value)}
            onCompositionStart={() => (composing.current = true)}
            onCompositionEnd={() => (composing.current = false)}
            onKeyDown={(e) => {
              if (e.key !== "Enter" || e.shiftKey || isImeKey(e.nativeEvent, composing.current)) return;
              e.preventDefault();
              void send();
            }}
          />
          <div className="flex items-center gap-2 px-2 pb-2">
            <LlmServicePicker services={services} disabled={!!running} />
            {running ? (
              <Button variant="secondary" size="icon-sm" className="ml-auto rounded-full" aria-label={t("멈추기")} title={t("멈추기")} onClick={cancel}>
                <Square className="size-3 fill-current" />
              </Button>
            ) : (
              <Button type="submit" size="icon-sm" className="ml-auto rounded-full" aria-label={t("보내기")} title={t("보내기 (Enter)")} disabled={!draft.trim()}>
                <ArrowUp />
              </Button>
            )}
          </div>
        </div>
        <p className={cn("m-0 text-xs leading-snug empty:hidden", notice?.warn ? "text-memo" : "text-subtle-foreground")}>{notice?.text}</p>
      </form>
    </div>
  );
}

const EXAMPLES_ALL = [t("지난주에 정한 것을 정리해 줘"), t("내가 해야 할 일을 모아 줘"), t("아직 정하지 못한 것은?")];
const EXAMPLES_NOTE = [t("이 노트를 세 줄로 요약해 줘"), t("정한 것과 할 일을 알려 줘"), t("숫자나 날짜가 나온 부분은?")];

const DATE = cn(inputClass, "h-7 w-auto px-1.5 text-xs");
const SHIMMER = "bg-[linear-gradient(90deg,var(--subtle-foreground)_0%,var(--subtle-foreground)_40%,var(--foreground)_50%,var(--subtle-foreground)_60%,var(--subtle-foreground)_100%)] bg-[length:200%_100%] bg-clip-text text-transparent animate-shine motion-reduce:animate-none motion-reduce:bg-none motion-reduce:text-subtle-foreground";

const FACE: Partial<Record<AskState["phase"], BotState>> = { starting: "thinking", retrieve: "retrieve", answer: "writing", error: "error" };
const DONE_FACE_MS = 2000;

function TurnItem({ turn: { question, state: s, providerLabel }, index, scope, onCite, notes, memoIds }: { turn: Turn; index: number; scope: AskScope; onCite: OnCite; notes?: ReadonlySet<string> | null; memoIds?: ReadonlySet<string> }) {
  const ctx = { meetingId: scope.kind === "meeting" ? scope.id : undefined, citations: s.citations, sources: s.sources, starts: scope.kind === "meeting" ? scope.starts : undefined };
  const asking = isAsking(s);
  const line = tactLine(scope.kind, s, scope.kind === "meeting" ? scope.starts.size : 0);
  const slow = useElapsed(line, asking) > FILLER_AFTER_MS;
  const [rested, setRested] = useState(() => !asking);
  useEffect(() => {
    if (s.phase !== "done" || rested) return;
    const id = setTimeout(() => setRested(true), DONE_FACE_MS);
    return () => clearTimeout(id);
  }, [s.phase, rested]);
  const face: BotState = FACE[s.phase] ?? (s.phase === "done" && !rested ? "done" : "idle");
  const found = scope.kind === "global" ? [...new Map(s.sources.map((x) => [x.meeting_id, x])).values()].slice(0, 3) : [];
  return (
    <li className="flex flex-col gap-2 animate-in fade-in-0 slide-in-from-bottom-1 duration-300">
      <p className="m-0 ml-auto max-w-[88%] rounded-lg bg-foreground/[0.06] px-3 py-1.5 text-[14px] leading-6 whitespace-pre-wrap">{question}</p>
      <div className="flex items-start gap-2.5">
        <Tact size={36} state={face} animate={asking} />
        <div className="flex min-w-0 flex-1 flex-col gap-2 pt-2">
          {found.length > 0 && (
            <div className="flex flex-wrap gap-1">
              {found.map((x) => (
                <CiteChip key={x.meeting_id} label={x.title} title={x.title} gone={isNoteGone(notes, x.meeting_id)} onClick={() => onCite(x.meeting_id, x.segment_id, x.start)} />
              ))}
            </div>
          )}
          {(s.answer || s.phase === "done") && (
            <p className="m-0 text-[14px] leading-6 whitespace-pre-wrap">
              {answerParts(s.answer).map((p, i) => {
                if (p.kind === "text") return <Fragment key={i}>{p.text}</Fragment>;
                const to = citeTarget(p, ctx);
                const src = to && s.sources.find((x) => x.meeting_id === to.meetingId && x.segment_id === to.segId);
                const memo = !!to && isMemoCite({ segment_id: to.segId, source: src?.source }, inMemoNote(scope, memoIds, to.meetingId, to.line));
                const label = to && chipLabel(to.t, { src: scope.kind === "global" ? src : undefined, memo, tagged: isTaggedMemo({ segment_id: to.segId, source: src?.source }), line: (scope.kind === "meeting" ? scope.memoLines?.get(to.segId) : undefined) ?? to.line });
                return to ? (
                  <CiteChip
                    key={i}
                    label={label ?? ""}
                    title={memo ? (scope.kind === "global" && src ? t("{title} · 메모의 줄로 이동", { title: src.title }) : t("메모의 줄로 이동")) : scope.kind === "global" && src ? t("{title} · {time} 위치로 이동", { title: src.title, time: fmtTime(to.t) }) : t("{time} 위치로 이동", { time: fmtTime(to.t) })}
                    gone={scope.kind === "global" && isNoteGone(notes, to.meetingId)}
                    onClick={() => onCite(to.meetingId, to.segId, to.t)}
                  />
                ) : null;
              })}
            </p>
          )}
          <p className="m-0 flex items-center gap-2 text-xs text-subtle-foreground empty:hidden" role="status">
            {line && !(s.phase === "answer" && s.answer) ? <span className={asking ? SHIMMER : undefined}>{slow ? fillerFor(index) : line}</span> : null}
            {s.phase === "done" && s.citations.length === 0 && <Badge>{t("근거 대화 없음")}</Badge>}
            {s.phase === "cancelled" && t("멈췄습니다")}
          </p>
          {s.phase === "done" && scopeLabel(s.scope) && <p className="m-0 text-xs text-subtle-foreground">{scopeLabel(s.scope)}</p>}
          {s.error && <AskError error={s.error} code={s.errorCode} provider={providerLabel} />}
          {s.warning && <p className="m-0 text-xs text-memo">{s.warning}</p>}
          {s.sources.length > 0 && <Sources sources={s.sources} scope={scope} onCite={onCite} notes={notes} memoIds={memoIds} />}
        </div>
      </div>
    </li>
  );
}

function AskError({ error, code, provider }: { error: string; code: string | null; provider?: string | null }) {
  const e = llmErrorView("ask", error, code, provider);
  return (
    <div className="text-xs leading-5 text-destructive" role="alert">
      {e.text}
      {e.settings && <OpenSettings />}
      <ErrorDetail detail={e.detail} />
    </div>
  );
}

const chipLabel = (sec: number, o: { src?: AskSource | null; memo?: boolean; tagged?: boolean; line?: number }): string => citeLabel(sec, { date: o.src?.date, memo: o.memo, tagged: o.tagged, line: o.line });

function CiteChip({ label, title, gone, onClick }: { label: string; title: string; gone?: boolean; onClick: () => void }) {
  return (
    <button type="button" className={cn(CHIP, "mx-0.5 align-[0.1em]", gone && "cursor-default line-through opacity-60 hover:border-border-strong hover:bg-transparent hover:text-muted-foreground")} title={gone ? NOTE_GONE : title} aria-disabled={gone || undefined} aria-label={gone ? `${label} (${NOTE_GONE})` : undefined} onClick={gone ? undefined : onClick}>
      {label}
    </button>
  );
}

function Sources({ sources, scope, onCite, notes, memoIds }: { sources: AskSource[]; scope: AskScope; onCite: OnCite; notes?: ReadonlySet<string> | null; memoIds?: ReadonlySet<string> }) {
  const global = scope.kind === "global";
  return (
    <details className="group text-xs">
      <summary className="flex w-fit cursor-pointer list-none items-center gap-1 font-medium text-muted-foreground transition-colors hover:text-foreground [&::-webkit-details-marker]:hidden">
        <ChevronRight className="size-3.5 transition-transform group-open:rotate-90" aria-hidden />
        {t("참고한 대화")} <span className="text-subtle-foreground tabular-nums">{sources.length}</span>
      </summary>
      <ol className="m-0 mt-2 ml-1.5 flex list-none flex-col gap-2 border-l border-border-strong p-0 pl-3">
        {sources.map((s) => (
          <li key={`${s.meeting_id}#${s.segment_id}`} className="flex items-baseline gap-2 leading-5 text-muted-foreground">
            <CiteChip
              label={chipLabel(s.start, { src: global ? s : undefined, memo: isMemoCite(s, inMemoNote(scope, memoIds, s.meeting_id, s.line)), tagged: isTaggedMemo(s), line: (scope.kind === "meeting" ? scope.memoLines?.get(s.segment_id) : undefined) ?? s.line })}
              title={isMemoCite(s, inMemoNote(scope, memoIds, s.meeting_id, s.line)) ? t("{title} · 메모의 줄", { title: s.title }) : `${s.title} · ${fmtTime(s.start)}`}
              gone={global && isNoteGone(notes, s.meeting_id)}
              onClick={() => onCite(s.meeting_id, s.segment_id, s.start)}
            />
            <span className="min-w-0">
              {global && <span className="mr-1.5 font-medium text-foreground">{s.title}</span>}
              {s.speaker && <span className="mr-1.5 font-medium text-foreground">{s.speaker}</span>}
              {s.text}
            </span>
          </li>
        ))}
      </ol>
    </details>
  );
}

const inMemoNote = (scope: AskScope, memoIds: ReadonlySet<string> | undefined, meetingId: string, line?: number): boolean =>
  scope.kind === "meeting" ? !!scope.memoNote : !!memoIds?.has(meetingId) || line !== undefined;
