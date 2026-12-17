export const speakerHintKey = (noteId: string): string => `tractus.hint.speakers.${noteId}`;

type Store = Pick<Storage, "getItem" | "setItem">;

const defaultStore = (): Store | null => {
  try {
    return window.localStorage;
  } catch {
    return null;
  }
};

export function isDismissed(key: string, store: Store | null = defaultStore()): boolean {
  try {
    return store?.getItem(key) === "1";
  } catch {
    return false;
  }
}

export function dismiss(key: string, store: Store | null = defaultStore()): void {
  try {
    store?.setItem(key, "1");
  } catch {
  }
}
