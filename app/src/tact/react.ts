// 홈의 큰 택트를 눌렀을 때의 반응(2026-12-03, 소유자 요청 "누르면 반응이 여러 개"). 누르는 동안 말랑하게 눌리고, 떼면 반응 하나를 고른다.
// 통 튀기·간지럼(웃는 눈 + 떨림)·놀람(눈이 커지고 출렁)·윙크 중 바로 앞과 다른 것. 2.5초 안에 다섯 번째로 누르면 뾰로통(눈을 흘긴다)하고 센 것을 비운다.
// 모든 반응에서 두 귀가 엇갈려 떤다(gear.ts boing)

export type Reaction = "hop" | "giggle" | "surprise" | "wink" | "pout";

export const REACTIONS: readonly Reaction[] = ["hop", "giggle", "surprise", "wink"];
const RAPID_SEC = 2.5;
const RAPID_N = 5;

/** 반응이 이어지는 초(눈꺼풀·떨림이 끝나는 때) */
export const REACT_SEC: Record<Reaction, number> = { hop: 0.6, giggle: 1.1, surprise: 0.9, wink: 0.45, pout: 1.4 };

/** 누른 시각들(초)과 바로 앞 반응으로 다음 반응을 고른다. rand는 0..1. 돌려준 taps를 다음에 넘긴다 */
export function pickReaction(taps: readonly number[], now: number, last: Reaction | null, rand: number): { kind: Reaction; taps: number[] } {
  const recent = [...taps.filter((t) => now - t < RAPID_SEC), now];
  if (recent.length >= RAPID_N) return { kind: "pout", taps: [] };
  const pool = REACTIONS.filter((r) => r !== last);
  return { kind: pool[Math.min(pool.length - 1, Math.floor(rand * pool.length))]!, taps: recent };
}

/** 반응 중 두 눈의 눈꺼풀 [왼, 오른](tact-liquid의 Lid 모양). 반응이 없거나 끝났으면 null(상태 눈꺼풀을 쓴다) */
export function reactionLids(kind: Reaction | null, age: number): [Lid, Lid] | null {
  if (!kind || age < 0 || age > REACT_SEC[kind]) return null;
  const open: Lid = { up: 0, ang: 0, bend: 0, low: 0, lowBend: 0 };
  // 웃는 눈: 아래 눈꺼풀이 위로 휘어 올라 초승달(^^)이 된다
  if (kind === "giggle") return [{ ...open, low: 0.5, lowBend: 0.55 }, { ...open, low: 0.5, lowBend: 0.55 }];
  if (kind === "wink") return [open, { ...open, up: 1.05 }];
  // 흘기는 눈: 위 눈꺼풀이 내려오고 안쪽 끝이 내려간다
  if (kind === "pout") return [{ ...open, up: 0.38, ang: 14 }, { ...open, up: 0.38, ang: 14 }];
  return null;
}

/** 간지럼 떨림: 몸이 좌우로 빠르게 흔들리는 양(몸 반지름 단위) */
export const giggleShake = (kind: Reaction | null, age: number): number =>
  (kind === "giggle" || kind === "pout") && age >= 0 && age < REACT_SEC[kind] ? (kind === "giggle" ? 0.035 : 0.015) * Math.sin(age * Math.PI * 2 * (kind === "giggle" ? 9 : 14)) * (1 - age / REACT_SEC[kind]) : 0;

export type Lid = { up: number; ang: number; bend: number; low: number; lowBend: number };
