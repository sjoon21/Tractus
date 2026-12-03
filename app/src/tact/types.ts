// bot-lab에서 옮김 (docs/design/tact.md)
import type { Gear } from "./gear";
export type BotState = "idle" | "retrieve" | "thinking" | "writing" | "done" | "error";

export type BlobShape = "round" | "soft-drop" | "squircle" | "pebble";

export interface BotStyleConfig {
  shape: BlobShape;
  eyeScale: number;
  eyeGap: number;
  wobble: number;
}

export interface SampleOptions {
  state: BotState;
  prevState?: BotState;
  /** 0..1 transition progress from prevState -> state */
  blend?: number;
  /** 지금 상태가 시작된 뒤 지난 초. done 깡충·error 움찔은 이 값으로 한 번만 일어난다(없으면 다 지나간 것) */
  stateAge?: number;
  /** Elapsed time in seconds */
  time: number;
  /** 깜빡임·시선 배회를 정하는 값. 택트마다 다르게 주면 함께 깜빡이지 않는다(기본 0) */
  seed?: number;
  /** 포인터 쪽 시선(-1..1, x 오른쪽·y 아래)과 가중치 0..1. follow.ts의 followLook이 만든다 */
  look?: { x: number; y: number; weight: number } | null;
  /** 조용히 하기 0..1(홈에서 포인터가 20초 없을 때): idle의 시선 배회·흔들림을 이만큼 줄이고 숨쉬기·깜빡임만 남긴다 */
  quiet?: number;
  /** 눌린 뒤 지난 초. 0.6초 동안 한 번 통 튄다(상태를 바꾸지 않는다). 없으면 튀지 않는다 */
  pokeAge?: number;
  /** 귀가 떨리기 시작한 뒤 지난 초. 없으면 pokeAge를 쓴다(홈의 여러 반응은 튀지 않고 귀만 떨기도 한다) */
  boingAge?: number;
  style?: Partial<BotStyleConfig>;
  reducedMotion?: boolean;
  /** Render radius in SVG viewBox units (viewBox is -100..100) */
  scale?: number;
  /** 그리는 상자 크기(px). 작은 크기에서 눈 최소 두께를 지키는 데 쓴다 */
  size?: number;
}

export interface RenderedEye {
  d: string;
  matrix: string;
  alpha: number;
}

export interface MetaballOrb {
  x: number;
  y: number;
  r: number;
  /** 몸과 잇는 부드러움(셰이더 smooth-min k). 없으면 기본(16). 꼬리는 작게 줘 가늘게 남긴다 */
  k?: number;
}

export interface BotFrame {
  state: BotState;
  bodyPath: string;
  /** 몸 기울기(라디안): WebGL 셰이더가 SVG와 같은 기울기로 그리도록 넘긴다 */
  bodyRot: number;
  eyes: RenderedEye[];
  offX: number;
  offY: number;
  scale: number;
  /** 귀·꼬리·헤드셋(gear.ts): 귀·꼬리는 몸과 함께 털로, 헤드셋은 몸 위에 그린다 */
  gear: Gear;
}

export const DEFAULT_STYLE: BotStyleConfig = {
  shape: "soft-drop",
  eyeScale: 1.8, // 2026-12-03 소유자: 눈을 더 크게 (1.4 → 1.8)
  eyeGap: 1,
  wobble: 1,
};
