import type { DoctorReport, FixKind } from "./caps";
import type { Settings } from "./api";
import { t } from "./i18n";

export type BinKind = "tractus" | "rec";

export const BIN_FIELD = { tractus: "tractus_bin", rec: "rec_bin" } as const;
export const BIN_LABEL: Record<BinKind, string> = { tractus: t("tractus 실행 파일"), rec: t("tractus-rec 실행 파일") };
const BIN_ENV: Record<BinKind, string> = { tractus: "TRACTUS_BIN", rec: "TRACTUS_REC_BIN" };

export const AUTO_BADGE = t("자동");
export const CUSTOM_BADGE = t("직접 지정");
export const PICK_CUSTOM = t("직접 지정");
export const BROWSE = t("찾아보기…");
export const REVERT_AUTO = t("자동으로 되돌리기");
export const FULL_PATH_HINT = t("전체 경로로 적습니다 (앱은 터미널의 PATH를 읽지 않습니다)");
export const CHECKING = t("확인 중…");
export const HOME_MOVED = t("데이터 폴더를 바꿨습니다. 노트는 옮겨지지 않으니 새 폴더로 직접 옮긴 뒤 앱을 다시 시작하세요.");
export const HOME_PICK = t("폴더 바꾸기…");

export interface BinView {
  path: string;
  found: boolean;
  custom: boolean;
  note: string;
}

const NOTE: Record<string, string> = {
  custom: t("직접 지정한 경로입니다"),
  bundle: t("앱 안에서 찾았습니다"),
  repo: t("빌드한 저장소에서 찾았습니다"),
  known: t("설치된 위치에서 찾았습니다"),
  none: t("찾지 못했습니다"),
};

export function binView(report: DoctorReport | null | undefined, kind: BinKind): BinView | null {
  if (!report) return null;
  const [path, found, source] = kind === "tractus" ? [report.tractus_bin, report.tractus_bin_exists, report.tractus_source] : [report.rec_bin, report.rec_bin_exists, report.rec_source];
  const src = source ?? (found ? "known" : "none");
  return { path, found, custom: src === "custom", note: src === "env" ? t("환경변수 {name}에서 찾았습니다", { name: BIN_ENV[kind] }) : (NOTE[src] ?? NOTE.known) };
}

export function fixPatch(kind: FixKind, picked: string | null): Partial<Settings> | null {
  switch (kind) {
    case "pick-tractus":
      return picked ? { tractus_bin: picked } : null;
    case "pick-rec":
      return picked ? { rec_bin: picked } : null;
    case "auto-tractus":
      return { tractus_bin: "" };
    case "auto-rec":
      return { rec_bin: "" };
    case "pick-home":
      return picked ? { home: picked } : null;
    default:
      return null;
  }
}

export const isPathFix = (kind: FixKind): boolean => kind.startsWith("pick-") || kind.startsWith("auto-");
export const needsFolder = (kind: FixKind): boolean => kind === "pick-home";
export const needsPick = (kind: FixKind): boolean => kind.startsWith("pick-");
