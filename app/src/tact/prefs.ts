// 택트·Dock의 화면 편의 설정 (docs/design/tact.md 5절): 앱 전체에 하나, localStorage. 막히거나 비어 있으면 기본값으로 돈다.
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
    // 저장하지 못하면 이번 화면에서만 바뀐다
  }
};

export function readDockPos(store: Store | null = defaultStore()): DockPos {
  const v = read(POS_KEY, store);
  return POSITIONS.find((p) => p === v) ?? "center";
}

export const writeDockPos = (p: DockPos, store: Store | null = defaultStore()): void => write(POS_KEY, p, store);

/** 택트가 먼저 말 걸기 (기본 켬, "0"이 끔) */
export const readTalk = (store: Store | null = defaultStore()): boolean => read(TALK_KEY, store) !== "0";

export const writeTalk = (on: boolean, store: Store | null = defaultStore()): void => write(TALK_KEY, on ? "1" : "0", store);

/** 끌어 놓은 점에서 가장 가까운 자리: 오른쪽 끝 가운데 높이면 세로, 그 밖에는 가로를 셋으로 나눈 아래 자리 */
export function nearestDockPos(x: number, y: number, r: { left: number; top: number; width: number; height: number }): DockPos {
  if (x >= r.left + r.width * 0.82 && y >= r.top + r.height * 0.2 && y <= r.top + r.height * 0.8) return "side";
  const third = (x - r.left) / r.width;
  return third < 1 / 3 ? "left" : third < 2 / 3 ? "center" : "right";
}

/** 좁은 창(1180px 이하)은 본문 위 겹치기가 통하지 않아 세로를 아래 가운데로 그린다. 저장된 선택은 그대로 둔다 */
export const effectiveDockPos = (p: DockPos, narrow: boolean): DockPos => (narrow && p === "side" ? "center" : p);
