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
  blend?: number;
  stateAge?: number;
  time: number;
  seed?: number;
  look?: { x: number; y: number; weight: number } | null;
  quiet?: number;
  pokeAge?: number;
  boingAge?: number;
  style?: Partial<BotStyleConfig>;
  reducedMotion?: boolean;
  scale?: number;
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
  k?: number;
}

export interface BotFrame {
  state: BotState;
  bodyPath: string;
  bodyRot: number;
  eyes: RenderedEye[];
  offX: number;
  offY: number;
  scale: number;
  gear: Gear;
}

export const DEFAULT_STYLE: BotStyleConfig = {
  shape: "soft-drop",
  eyeScale: 1.8,
  eyeGap: 1,
  wobble: 1,
};
