import { useCallback, useEffect, useRef, useState, type RefObject } from "react";
import { api, errDetail, errText } from "../api";
import type { Notify } from "../App";
import { inverseEdits, segText } from "../lib";
import { nextSuggestion, NO_SUGGESTIONS, termsFromSuggestions, type PolishSuggestion } from "../polish";
import { usePolish } from "../PolishControls";
import type { Note } from "./useNote";

export function usePolishReview({ id, notify, note, setFollow, list }: { id: string; notify: Notify; note: Note; setFollow: (f: boolean) => void; list: RefObject<HTMLOListElement | null> }) {
  const { data, queue, noteSaved, suggestTerms } = note;
  const { undoStack } = note.text;
  const { confirmed, commit } = data;
  const { guard, serial } = queue;
  const polish = usePolish(id, notify, async () => {
    const d = await api.loadMeeting(id);
    commit(d);
    if (!d.polish?.length) notify({ text: NO_SUGGESTIONS });
  });
  const [deciding, setDeciding] = useState<ReadonlySet<string>>(new Set());
  const polishLive = useRef<Map<string, PolishSuggestion>>(new Map());
  const [jump, setJump] = useState<{ id: string } | null>(null);
  const polishAt = useRef<string | undefined>(undefined);
  const jumpTo = useCallback((to: string) => {
    polishAt.current = to;
    setJump({ id: to });
  }, []);
  useEffect(() => {
    if (!jump) return;
    setFollow(false);
    const row = list.current?.querySelector<HTMLElement>(`[data-seg-id="${jump.id}"]`);
    const reduce = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
    row?.scrollIntoView({ block: "center", behavior: reduce ? "auto" : "smooth" });
    row?.querySelector<HTMLButtonElement>(".seg-polish button[data-accept]")?.focus({ preventScroll: true });
    if (!reduce) row?.querySelector(".seg-polish")?.animate([{ boxShadow: "0 0 0 4px color-mix(in srgb, var(--ring) 60%, transparent)" }, { boxShadow: "0 0 0 0 transparent" }], { duration: 1400, easing: "ease-out" });
  }, [jump]);
  const decidePolish = useCallback(
    (ids: string[], accept: boolean) => {
      if (!ids.length) return;
      if (guard()) return;
      setDeciding((d) => new Set([...d, ...ids]));
      const chosen = ids.flatMap((i) => polishLive.current.get(i) ?? []);
      void serial(async () => {
        const before = confirmed.current;
        try {
          const { changed, meeting } = await api.polishResolve(id, ids, accept);
          noteSaved(meeting, "text", accept && changed > 0);
          const rest = new Map([...polishLive.current].filter(([k]) => !ids.includes(k)));
          const to = nextSuggestion(meeting.segments, rest, ids.length === 1 ? ids[0] : undefined);
          if (to) jumpTo(to);
          if (accept && changed > 0) {
            const now = new Map(meeting.segments.map((s) => [s.id, s]));
            const edits = ids.flatMap((i) => (now.has(i) ? [{ id: i, text: segText(now.get(i)!) }] : []));
            if (before) undoStack.current.push(inverseEdits(before.segments, edits));
            suggestTerms(termsFromSuggestions(chosen.filter((x) => now.has(x.id) && segText(now.get(x.id)!) === x.text)));
          }
        } catch (e) {
          notify({ text: errText(e), detail: errDetail(e), error: true });
        } finally {
          setDeciding((d) => new Set([...d].filter((x) => !ids.includes(x))));
        }
      });
    },
    [id, guard, serial, confirmed, noteSaved, undoStack, suggestTerms, notify, jumpTo],
  );
  return { polish, deciding, polishLive, polishAt, jumpTo, decidePolish };
}
