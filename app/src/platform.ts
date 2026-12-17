export type Os = "mac" | "windows";

export function detectOs(search: string, userAgent: string): Os {
  const forced = new URLSearchParams(search).get("os");
  if (forced === "windows" || forced === "mac") return forced;
  return /Windows/i.test(userAgent) ? "windows" : "mac";
}

export const OS: Os = detectOs(globalThis.location?.search ?? "", globalThis.navigator?.userAgent ?? "");

export const isWindows = (): boolean => OS === "windows";

type ModKeys = { metaKey: boolean; ctrlKey: boolean };
export const isMod = (e: ModKeys, os: Os = OS): boolean => (os === "windows" ? e.ctrlKey : e.metaKey);
export const isOtherMod = (e: ModKeys, os: Os = OS): boolean => (os === "windows" ? e.metaKey : e.ctrlKey);

const WINDOWS_WORDS: readonly (readonly [string, string])[] = [
  ["⌥⌘", "Ctrl+Alt+"],
  ["⇧⌘", "Ctrl+Shift+"],
  ["⌘", "Ctrl+"],
  ["Meta+", "Control+"],
  ["이 Mac은", "이 컴퓨터는"], // i18n-ok
  ["이 Mac이", "이 컴퓨터가"], // i18n-ok
  ["이 Mac", "이 컴퓨터"], // i18n-ok
  ["미만 Mac", "미만 컴퓨터"], // i18n-ok
  ["메뉴 막대", "알림 영역"], // i18n-ok
  ["brew install ffmpeg", "winget install Gyan.FFmpeg"],
  ["this Mac", "this computer"],
  ["This Mac", "This computer"],
  ["on Macs with", "on computers with"],
  ["menu bar", "notification area"],
  ["Menu bar", "Notification area"],
  ["Trash", "Recycle Bin"],
];

export const forOs = (s: string, os: Os = OS): string => (os === "windows" ? WINDOWS_WORDS.reduce((acc, [a, b]) => acc.replaceAll(a, b), s) : s);
