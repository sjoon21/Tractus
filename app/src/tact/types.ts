// bot-lab에서 옮김 (docs/design/tact.md)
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

export interface DecorDot {
  x: number;
  y: number;
  r: number;
  opacity: number;
  accent?: boolean;
}

export interface DecorRing {
  cx: number;
  cy: number;
  r: number;
  strokeWidth: number;
  opacity: number;
  dash?: string;
}

export interface MetaballOrb {
  x: number;
  y: number;
  r: number;
}

export interface BotFrame {
  state: BotState;
  bodyPath: string;
  eyes: RenderedEye[];
  dots: DecorDot[];
  rings: DecorRing[];
  metaballs: MetaballOrb[];
  auraOpacity: number;
  offX: number;
  offY: number;
  scale: number;
}

export const DEFAULT_STYLE: BotStyleConfig = {
  shape: "soft-drop",
  eyeScale: 1.2,
  eyeGap: 1,
  wobble: 1,
};
