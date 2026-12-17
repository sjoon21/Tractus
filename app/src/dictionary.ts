import { engineInUse, type ModelRow } from "./models";
import { termFromEdit } from "./vocab";

export const FIND_MIN = 10;

export const isMulti = (text: string) => /[,\n]/.test(text);

export function splitTerms(text: string): string[] {
  const out = text
    .split(/[,\n]/)
    .map((x) => x.trim().replace(/^[-*]\s+/, "").replace(/\s+/g, " ").trim())
    .filter(Boolean);
  return [...new Set(out)];
}

export function matchTerms(terms: readonly string[], q: string): string[] {
  const k = q.trim().toLowerCase();
  return k ? terms.filter((x) => x.toLowerCase().includes(k)) : [...terms];
}

export function engineSkipsVocab(models: Pick<ModelRow, "id" | "engine" | "installed">[], chosen: string | null | undefined, recommendedTrack: string | null | undefined): boolean {
  const id = engineInUse(models, chosen, recommendedTrack);
  const engine = models.find((m) => m.id === id)?.engine;
  return !!engine && engine !== "qwen3";
}

export const SUGGEST_MAX = 8;

export function suggestFromCorrections(pairs: readonly (readonly [string, string])[], terms: readonly string[], dismissed: ReadonlySet<string>, limit = SUGGEST_MAX): { term: string; count: number }[] {
  const have = new Set(terms.map((x) => x.toLowerCase()));
  const count = new Map<string, number>();
  for (const [before, after] of pairs) {
    const term = termFromEdit(before, after);
    if (term && !have.has(term.toLowerCase()) && !dismissed.has(term)) count.set(term, (count.get(term) ?? 0) + 1);
  }
  return [...count].map(([term, count]) => ({ term, count })).sort((a, b) => b.count - a.count).slice(0, limit);
}
