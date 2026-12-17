import { useEffect, useMemo, useRef, type RefObject } from "react";
import { segText, segmentIndexAt, tokenOffsets, usableWords, wordClock, wordIndexAt, type Match, type Segment, type Row } from "../lib";

export function useReadingHighlights({
  segments,
  rows,
  editingId,
  list,
  audio,
  playing,
  pos,
  active,
  follow,
  setFollow,
  holding,
  curMatch,
  detailKey,
}: {
  segments: Segment[];
  rows: Row[];
  editingId: string | null;
  list: RefObject<HTMLOListElement | null>;
  audio: RefObject<HTMLAudioElement | null>;
  playing: boolean;
  pos: number;
  active: number;
  follow: boolean;
  setFollow: (f: boolean) => void;
  holding: boolean;
  curMatch: Match | null;
  detailKey: unknown;
}) {
  const karaoke = useRef<Highlight | null>(null);
  const usable = useMemo(() => new Map(segments.map((s) => [s.id, usableWords(s)])), [detailKey]);
  const pausedT = playing ? -1 : pos;
  useEffect(() => {
    if (!("highlights" in CSS)) return;
    const h = (karaoke.current ??= Object.assign(new Highlight(), { priority: -1 }));
    if (!CSS.highlights.has("karaoke")) CSS.highlights.set("karaoke", h);
    let last: string | null = null;
    let raf = 0;
    const paint = () => {
      const now = audio.current?.currentTime ?? pos;
      const seg = segments[segmentIndexAt(segments, now)];
      const cand = seg && seg.id !== editingId ? usable.get(seg.id) : null;
      const words = cand && now <= Math.max(seg.end, wordClock(cand).end) ? cand : null;
      const k = words ? wordIndexAt(words, now) : -1;
      const key = k < 0 ? "" : `${seg.id}:${k}`;
      if (key !== last) {
        last = key;
        h.clear();
        const node = k < 0 ? null : list.current?.querySelector(`[data-seg-id="${seg.id}"] .seg-text:not(.seg-editor)`)?.firstChild;
        const o = node ? tokenOffsets(segText(seg))[k] : undefined;
        if (node && o) {
          try {
            const r = new Range();
            r.setStart(node, o.start);
            r.setEnd(node, o.end);
            h.add(r);
          } catch {
          }
        }
      }
      if (playing) raf = requestAnimationFrame(paint);
    };
    paint();
    return () => cancelAnimationFrame(raf);
  }, [playing, pausedT, usable, rows, editingId]);
  useEffect(() => () => void ("highlights" in CSS && CSS.highlights.delete("karaoke")), []);
  useEffect(() => {
    if (!curMatch) return;
    setFollow(false);
    list.current?.querySelector(`[data-seg-id="${curMatch.id}"]`)?.scrollIntoView({ block: "center" });
  }, [curMatch]);

  useEffect(() => {
    if (!follow || active < 0 || holding) return;
    const el = list.current?.querySelector<HTMLElement>(`[data-seg="${active}"]`);
    if (!el) return;
    const box = el.getBoundingClientRect();
    if (box.top < 80 || box.bottom > window.innerHeight - 140) {
      const reduce = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
      el.scrollIntoView({ block: "center", behavior: reduce ? "auto" : "smooth" });
    }
  }, [active, follow, holding]);
}
