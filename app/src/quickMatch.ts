import type { MeetingInfo } from "./api";

export const QUICK_MAX = 6;

export function quickMatches<T extends Pick<MeetingInfo, "title">>(notes: readonly T[], query: string, limit = QUICK_MAX): T[] {
  const terms = query.toLowerCase().split(/\s+/).filter(Boolean);
  if (!terms.length) return [];
  const hits = notes.filter((n) => {
    const title = (n.title ?? "").toLowerCase();
    return terms.every((w) => title.includes(w));
  });
  const q = terms.join(" ");
  const head = hits.filter((n) => (n.title ?? "").toLowerCase().startsWith(q));
  return [...head, ...hits.filter((n) => !head.includes(n))].slice(0, limit);
}
