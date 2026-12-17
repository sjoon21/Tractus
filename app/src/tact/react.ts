export type Reaction = "hop" | "giggle" | "surprise" | "wink" | "pout";

export const REACTIONS: readonly Reaction[] = ["hop", "giggle", "surprise", "wink"];
const RAPID_SEC = 2.5;
const RAPID_N = 5;

export const REACT_SEC: Record<Reaction, number> = { hop: 0.6, giggle: 1.1, surprise: 0.9, wink: 0.45, pout: 1.4 };

export function pickReaction(taps: readonly number[], now: number, last: Reaction | null, rand: number): { kind: Reaction; taps: number[] } {
  const recent = [...taps.filter((t) => now - t < RAPID_SEC), now];
  if (recent.length >= RAPID_N) return { kind: "pout", taps: [] };
  const pool = REACTIONS.filter((r) => r !== last);
  return { kind: pool[Math.min(pool.length - 1, Math.floor(rand * pool.length))]!, taps: recent };
}

export function reactionLids(kind: Reaction | null, age: number): [Lid, Lid] | null {
  if (!kind || age < 0 || age > REACT_SEC[kind]) return null;
  const open: Lid = { up: 0, ang: 0, bend: 0, low: 0, lowBend: 0 };
  if (kind === "giggle") return [{ ...open, low: 0.5, lowBend: 0.55 }, { ...open, low: 0.5, lowBend: 0.55 }];
  if (kind === "wink") return [open, { ...open, up: 1.05 }];
  if (kind === "pout") return [{ ...open, up: 0.38, ang: 14 }, { ...open, up: 0.38, ang: 14 }];
  return null;
}

export const giggleShake = (kind: Reaction | null, age: number): number =>
  (kind === "giggle" || kind === "pout") && age >= 0 && age < REACT_SEC[kind] ? (kind === "giggle" ? 0.035 : 0.015) * Math.sin(age * Math.PI * 2 * (kind === "giggle" ? 9 : 14)) * (1 - age / REACT_SEC[kind]) : 0;

export type Lid = { up: number; ang: number; bend: number; low: number; lowBend: number };
