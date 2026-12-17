export type DockPos = "center" | "left" | "right" | "side";

type Store = Pick<Storage, "getItem" | "setItem">;

const POS_KEY = "tractus.dock.pos";
const TALK_KEY = "tractus.tact.talk";
const POSITIONS: DockPos[] = ["center", "left", "right", "side"];

const defaultStore = (): Store | null => {
  try {
    return window.localStorage;
  } catch {
    return null;
  }
};

const read = (key: string, store: Store | null): string | null => {
  try {
    return store?.getItem(key) ?? null;
  } catch {
    return null;
  }
};

const write = (key: string, value: string, store: Store | null): void => {
  try {
    store?.setItem(key, value);
  } catch {
  }
};

export function readDockPos(store: Store | null = defaultStore()): DockPos {
  const v = read(POS_KEY, store);
  return POSITIONS.find((p) => p === v) ?? "center";
}

export const writeDockPos = (p: DockPos, store: Store | null = defaultStore()): void => write(POS_KEY, p, store);

export const readTalk = (store: Store | null = defaultStore()): boolean => read(TALK_KEY, store) !== "0";

export const writeTalk = (on: boolean, store: Store | null = defaultStore()): void => write(TALK_KEY, on ? "1" : "0", store);

export function nearestDockPos(x: number, y: number, r: { left: number; top: number; width: number; height: number }): DockPos {
  if (x >= r.left + r.width * 0.82 && y >= r.top + r.height * 0.2 && y <= r.top + r.height * 0.8) return "side";
  const third = (x - r.left) / r.width;
  return third < 1 / 3 ? "left" : third < 2 / 3 ? "center" : "right";
}

export const effectiveDockPos = (p: DockPos, narrow: boolean): DockPos => (narrow && p === "side" ? "center" : p);
