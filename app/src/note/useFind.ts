import { useEffect, useMemo, useRef, useState, type RefObject } from "react";
import { api, errText } from "../api";
import type { Notify } from "../App";
import { t } from "../i18n";
import { findMatches, replaceEdits, type Match, type Segment, type TextEdit, type Row } from "../lib";
import type { FindState } from "../TranscriptTools";

export function useFind({
  visible,
  rows,
  editingId,
  list,
  saveText,
  setEditError,
  notify,
}: {
  visible: Segment[];
  rows: Row[];
  editingId: string | null;
  list: RefObject<HTMLOListElement | null>;
  saveText: (edits: TextEdit[], suggestTerm?: boolean) => void;
  setEditError: (e: string | null) => void;
  notify: Notify;
}) {
  const [find, setFind] = useState<FindState | null>(null);
  const [cur, setCur] = useState(0);
  const findInput = useRef<HTMLInputElement>(null);
  const matches = useMemo(() => (find ? findMatches(visible, find.q) : []), [visible, find?.q]);
  const curMatch: Match | null = matches.length ? matches[Math.min(cur, matches.length - 1)] : null;
  const curIndex = curMatch ? matches.indexOf(curMatch) : 0;
  useEffect(() => setCur(0), [find?.q]);
  const replace = (all: boolean) => {
    if (!find || !curMatch) return;
    const edits = replaceEdits(visible, find.q, find.r, all ? undefined : curMatch);
    if (!edits.length) return setEditError(t("바꿔도 내용이 같거나 비게 되어 바꾸지 않았습니다"));
    saveText(edits);
    const term = find.r.trim();
    if (find.glossary && term) {
      api.glossaryAdd([term]).then(
        ({ added }) => notify({ text: added ? t("사전에 추가했습니다 — {term}", { term }) : t("이미 사전에 있습니다 — {term}", { term }) }),
        (e) => notify({ text: t("사전에 추가하지 못했습니다: {error}", { error: errText(e) }), error: true }),
      );
    }
  };

  useEffect(() => {
    if (!("highlights" in CSS)) return;
    const nodes = new Map<string, Node>();
    if (matches.length)
      for (const el of list.current?.querySelectorAll<HTMLElement>(".seg-text:not(.seg-editor)") ?? []) {
        const segId = el.closest<HTMLElement>("[data-seg-id]")?.dataset.segId;
        if (segId && el.firstChild) nodes.set(segId, el.firstChild);
      }
    const range = (m: Match) => {
      const node = nodes.get(m.id);
      if (!node) return [];
      try {
        const r = new Range();
        r.setStart(node, m.start);
        r.setEnd(node, m.start + m.length);
        return [r];
      } catch {
        return [];
      }
    };
    CSS.highlights.set("find", new Highlight(...matches.flatMap(range)));
    CSS.highlights.set("find-current", new Highlight(...(curMatch ? range(curMatch) : [])));
    return () => {
      CSS.highlights.delete("find");
      CSS.highlights.delete("find-current");
    };
  }, [matches, curMatch, rows, editingId]);
  return { find, setFind, cur, setCur, findInput, matches, curMatch, curIndex, replace };
}
