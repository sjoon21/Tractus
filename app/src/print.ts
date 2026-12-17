import { clock, t } from "./i18n";
import { isMemo, memoLineNumbers } from "./memo";
import { printSummary, type PrintSummary, type SummaryDoc } from "./summaries";
import { dayParts, evidenceLabel, fmtTime, segText, speakerName, speakerStats, type NoteMemo, type Segment, type Speakers, type SummaryLike } from "./lib";

export interface PrintDoc {
  title: string;
  date: string;
  duration: string;
  speakers: string[];
  memo: boolean;
  summary: {
    lead: string;
    decisions: { text: string; at: string | null }[];
    actions: { text: string; meta: string; at: string | null }[];
    topics: { text: string; at: string | null }[];
  } | null;
  generic: PrintSummary | null;
  rows: { id: string; time: string; speaker: string | null; text: string }[];
  memoLines: { id: string; text: string }[];
}

export function printDoc(d: {
  info: { title: string; created_at: string; duration_sec: number; kind?: string };
  segments: Segment[];
  speakers: Speakers;
  summary: SummaryLike | null;
  note_memo?: NoteMemo | null;
}, selected?: SummaryDoc | null): PrintDoc {
  const p = dayParts(d.info.created_at.slice(0, 10));
  const m = /T(\d{2}):(\d{2})/.exec(d.info.created_at);
  const hm = m ? clock(Number(m[1]), Number(m[2])) : undefined;
  const memo = isMemo(d.info);
  const starts = new Map(memo ? [] : d.segments.map((s) => [s.id, s.start]));
  const lineOf = memo ? undefined : memoLineNumbers(d.note_memo);
  const at = (ids: string[]) => evidenceLabel(ids, starts, lineOf);
  const speakers = speakerStats(d.segments, d.speakers).map((s) => s.display);
  const diarized = speakers.length > 0;
  const s = selected === undefined ? d.summary : (selected?.legacy ?? null);
  const generic = selected && !selected.legacy ? printSummary(selected, at) : null;
  return {
    title: d.info.title || t("제목 없음"),
    date: p.weekday ? t("{month} {day}일 ({weekday})", p) + (hm ? ` ${hm}` : "") : "",
    duration: memo ? "" : fmtTime(d.info.duration_sec),
    speakers,
    memo,
    summary: s && {
      lead: s.summary,
      decisions: s.decisions.map((x) => ({ text: x.text, at: at(x.segment_ids) })),
      actions: s.action_items.map((x) => ({ text: x.task, meta: [x.owner, x.due].filter(Boolean).join(" · "), at: at(x.segment_ids) })),
      topics: s.topics.map((x) => ({ text: x.title, at: at(x.segment_ids) })),
    },
    generic,
    rows: d.segments.map((seg, i) => {
      const turn = diarized && (i === 0 || (d.segments[i - 1].speaker ?? null) !== (seg.speaker ?? null));
      return { id: seg.id, time: memo ? "" : fmtTime(seg.start), speaker: turn ? (speakerName(seg.speaker, d.speakers) ?? t("알 수 없음")) : null, text: segText(seg) };
    }),
    memoLines: memo ? [] : (d.note_memo?.lines ?? []).map((l) => ({ id: l.id, text: l.text })),
  };
}
