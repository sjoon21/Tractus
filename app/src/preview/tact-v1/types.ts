// 비교용 v1 고정본 (tact-lab.html): app/src/tact/types.ts를 83662af에서 그대로 얼렸다. 고치지 않는다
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
  /** Elapsed time in seconds */
  time: number;
  /** Pointer gaze target in [-1, 1] */
  look?: { x: number; y: number } | null;
  style?: Partial<BotStyleConfig>;
  reducedMotion?: boolean;
  /** Render radius in SVG viewBox units (viewBox is -100..100) */
  scale?: number;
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
  eyeScale: 1,
  eyeGap: 1,
  wobble: 1,
};
