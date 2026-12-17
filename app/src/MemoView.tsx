import { useCallback, useEffect, useRef, useState } from "react";
import { api, errDetail, errText, type MeetingDetail } from "./api";
import type { Notify } from "./App";
import { editQueue } from "./editQueue";
import { t } from "./i18n";
import { isImeKey, type Segment } from "./lib";
import { checkTitle, citedRange, createAutosave, registerMemo, SAVE_STATUS, TITLE_MAX, type Autosave, type SaveState } from "./memo";
import { checkAtClick, continueList, toggleCheck, wrapSelection, type Edit } from "./memoEdit";
import { EDIT_BLOCKED } from "./remove";
import { Pencil } from "lucide-react";
import { cn } from "@/components/ui/utils";
import { forOs, isMod, isOtherMod } from "./platform";

const TITLE = "m-0 text-[22px] font-semibold leading-tight tracking-tight";

export interface MemoTarget {
  segId: string | null;
  nonce: number;
}

export function MemoEditor({
  id,
  initial,
  savedBody,
  segments,
  target,
  notify,
  onSaved,
  onState,
  variant = "page",
  locked = null,
}: {
  id: string;
  initial: string;
  savedBody: string;
  segments: Segment[];
  target: MemoTarget | null;
  notify: Notify;
  onSaved: (m: MeetingDetail) => void;
  onState: (s: SaveState) => void;
  variant?: "page" | "rail";
  locked?: string | null;
}) {
  const [text, setText] = useState(initial);
  const [state, setState] = useState<SaveState>({ status: "saved" });
  const box = useRef<HTMLTextAreaElement>(null);
  const textRef = useRef(text);
  textRef.current = text;
  const live = useRef({ notify, onSaved, onState });
  live.current = { notify, onSaved, onState };
  const settled = useRef<SaveState["status"]>("saved");

  const auto = useRef<Autosave | null>(null);
  if (!auto.current) {
    auto.current = createAutosave({
      initial,
      setTimer: (fn, ms) => setTimeout(fn, ms),
      clearTimer: (h) => clearTimeout(h as ReturnType<typeof setTimeout>),
      save: async (body) => {
        const r = await editQueue.run(id, () => api.noteSave(id, body));
        if (!r) throw new Error(EDIT_BLOCKED);
        live.current.onSaved(r.meeting);
      },
      onState: (s) => {
        setState(s);
        live.current.onState(s);
        if (s.status === "failed" && settled.current !== "failed") live.current.notify({ text: errText(s.error), detail: errDetail(s.error), error: true });
        if (s.status !== "saving") settled.current = s.status;
      },
    });
  }
  const a = auto.current;

  useEffect(() => registerMemo(id, { flush: () => a.flush(), drop: () => a.dispose() }), [id, a]);
  useEffect(() => () => void a.flush(), [a]);
  useEffect(() => {
    const hide = () => document.visibilityState === "hidden" && void a.flush();
    document.addEventListener("visibilitychange", hide);
    return () => document.removeEventListener("visibilitychange", hide);
  }, [a]);

  const place = useCallback(() => {
    const el = box.current;
    if (!el) return;
    const r = target?.segId ? citedRange(textRef.current, savedBody, segments, target.segId) : null;
    if (r) el.setSelectionRange(r.start, r.end);
    else el.setSelectionRange(textRef.current.length, textRef.current.length);
    el.focus();
  }, [target, savedBody, segments]);
  const placed = useRef<number | null>(null);
  useEffect(() => {
    const key = target?.nonce ?? 0;
    if (placed.current === key) return;
    placed.current = key;
    if (variant === "rail" && !target) return;
    place();
  }, [target, place, variant]);

  const flushSoon = () => void a.flush();
  const apply = (el: HTMLTextAreaElement, e: Edit) => {
    const old = el.value;
    let p = 0;
    while (p < old.length && p < e.text.length && old[p] === e.text[p]) p++;
    let s = 0;
    while (s < old.length - p && s < e.text.length - p && old[old.length - 1 - s] === e.text[e.text.length - 1 - s]) s++;
    el.setSelectionRange(p, old.length - s);
    const inserted = e.text.slice(p, e.text.length - s);
    const ok = inserted ? document.execCommand("insertText", false, inserted) : document.execCommand("delete");
    if (ok && el.value === e.text) {
      el.setSelectionRange(e.start, e.end);
      return;
    }
    setText(e.text);
    a.change(e.text);
    requestAnimationFrame(() => el.setSelectionRange(e.start, e.end));
  };
  return (
    <div className={cn("flex min-h-0 flex-1 flex-col", variant === "rail" ? "pb-2" : "max-w-[46rem] pb-7")}>
      <textarea
        ref={box}
        className={cn(
          "w-full flex-1 resize-none border-0 bg-transparent p-0 text-foreground outline-none placeholder:text-subtle-foreground read-only:text-muted-foreground",
          variant === "rail" ? "min-h-[50vh] text-[14px] leading-6" : "min-h-[55vh] text-[15px] leading-7",
        )}
        value={text}
        placeholder={t("여기에 메모를 쓰세요. 쓰는 대로 자동으로 저장됩니다")}
        aria-label={t("메모 내용")}
        aria-keyshortcuts={forOs("Meta+S Meta+Enter Meta+B Meta+I")}
        readOnly={!!locked}
        onChange={(e) => {
          setText(e.target.value);
          a.change(e.target.value);
        }}
        onBlur={flushSoon}
        onClick={(e) => {
          const el = e.currentTarget;
          if (locked || el.selectionStart !== el.selectionEnd) return;
          const r = checkAtClick(el.value, el.selectionStart);
          if (r) apply(el, r);
        }}
        onKeyDown={(e) => {
          if (isImeKey(e.nativeEvent) || locked) return;
          const el = e.currentTarget;
          const { selectionStart: s, selectionEnd: end, value } = el;
          if (isMod(e) && e.code === "KeyS") {
            e.preventDefault();
            flushSoon();
            return;
          }
          let r: Edit | null = null;
          if (e.key === "Enter" && !e.shiftKey && !e.altKey && !isOtherMod(e)) r = isMod(e) ? toggleCheck(value, s, end) : continueList(value, s, end);
          else if (isMod(e) && !e.shiftKey && !e.altKey && (e.code === "KeyB" || e.code === "KeyI")) r = wrapSelection(value, s, end, e.code === "KeyB" ? "**" : "*");
          if (!r) return;
          e.preventDefault();
          e.stopPropagation();
          apply(el, r);
        }}
      />
      {(variant === "rail" || locked || state.status === "failed") && (
        <p className={cn("sticky bottom-0 m-0 bg-background pt-2 text-xs", state.status === "failed" ? "text-destructive" : "text-subtle-foreground")} role="status">
          {locked ?? SAVE_STATUS[state.status]}
        </p>
      )}
    </div>
  );
}

export function TitleEditor({ title, onSave, onReject }: { title: string; onSave: (title: string) => void; onReject: (error: string) => void }) {
  const [draft, setDraft] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const composing = useRef(false);
  const input = useRef<HTMLInputElement>(null);
  const done = useRef(false);

  const start = () => {
    done.current = false;
    setError(null);
    setDraft(title);
  };
  useEffect(() => {
    if (draft !== null && !done.current) input.current?.select();
  }, [draft === null]); // eslint-disable-line react-hooks/exhaustive-deps

  const commit = (leaving: boolean) => {
    if (draft === null || done.current) return;
    const c = checkTitle(draft);
    if (!c.ok) {
      if (!leaving) return setError(c.error);
      done.current = true;
      setDraft(null);
      return onReject(c.error);
    }
    done.current = true;
    setDraft(null);
    if (c.title !== title) onSave(c.title);
  };

  if (draft === null)
    return (
      <h1 className={TITLE}>
        <button className="group inline-flex max-w-full cursor-text items-center gap-1.5 rounded-md text-left outline-none focus-visible:ring-2 focus-visible:ring-ring" onClick={start} title={t("제목 수정")} aria-label={t("제목 수정: {title}", { title: title || t("제목 없음") })}>
          <span className="[overflow-wrap:anywhere]">{title || t("제목 없음")}</span>
          <span className="grid size-6 shrink-0 place-items-center rounded-md text-muted-foreground opacity-0 transition-opacity group-hover:bg-accent group-hover:opacity-100 group-focus-visible:opacity-100" aria-hidden>
            <Pencil className="size-3.5" />
          </span>
        </button>
      </h1>
    );
  return (
    <div>
      <h1 className={TITLE}>
        <input
          ref={input}
          className="-mx-1.5 -my-0.5 w-[calc(100%+0.75rem)] rounded-md border-0 bg-foreground/[0.05] px-1.5 py-0.5 outline-none focus-visible:ring-2 focus-visible:ring-ring aria-invalid:ring-[3px] aria-invalid:ring-destructive/30"
          value={draft}
          maxLength={TITLE_MAX + 40}
          autoFocus
          aria-label={t("노트 제목 (Enter 저장, Esc 취소)")}
          aria-invalid={!!error}
          onChange={(e) => {
            setDraft(e.target.value);
            setError(null);
          }}
          onCompositionStart={() => (composing.current = true)}
          onCompositionEnd={() => (composing.current = false)}
          onKeyDown={(e) => {
            if (isImeKey(e.nativeEvent, composing.current)) return;
            if (e.key === "Enter") {
              e.preventDefault();
              commit(false);
            } else if (e.key === "Escape") {
              e.preventDefault();
              e.stopPropagation();
              done.current = true;
              setDraft(null);
            }
          }}
          onBlur={() => commit(true)}
        />
      </h1>
      {error && (
        <p className="m-0 mt-2 text-xs text-destructive" role="alert">
          {error}
        </p>
      )}
    </div>
  );
}
