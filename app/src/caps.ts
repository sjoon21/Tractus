import { t } from "./i18n";

export type CapId = "record" | "convert" | "diarize" | "diarize-many" | "align" | "smart-search" | "live" | "voices";

export type ModelState = "installed" | "missing" | "partial" | "corrupt";

export interface DoctorCap {
  id: string;
  name: string;
  ready: boolean;
  missing: string[];
  hint: string;
}

export interface DoctorTool {
  found: boolean;
  path: string | null;
  version: string | null;
}

export interface Doctor {
  system: { arch: string | null; macos_version: string | null; memory_gb: number | null; meets_min: boolean | null; disk_free_bytes: number | null; standard_recommended?: boolean | null; problems?: string[] };
  tools: { ffmpeg: DoctorTool; recorder: DoctorTool; diar_helper: DoctorTool; brew: DoctorTool | null };
  models: { id: string; state: ModelState; installed: boolean }[];
  capabilities: DoctorCap[];
  recommended_track: string | null;
}

export interface DoctorReport {
  doctor: Doctor | null;
  core_error: string | null;
  tractus_bin: string;
  tractus_bin_exists: boolean;
  rec_bin: string;
  rec_bin_exists: boolean;
  tractus_source?: string;
  rec_source?: string;
  stale_saved?: string[];
  home?: string;
  home_risk?: string | null;
}

export type FixKind = "models" | "checkup" | "settings" | "pick-tractus" | "auto-tractus" | "pick-rec" | "auto-rec" | "pick-home" | "mic-request" | "privacy-mic" | "privacy-audio";
export interface Fix {
  kind: FixKind;
  label: string;
}

export type Decision = { ok: true } | { ok: false; reason: string; missing: string[]; fix: Fix | null };

export const OK: Decision = { ok: true };

export const PLATFORM_MISSING = "platform";

const TOOL_IDS = new Set(["ffmpeg", "recorder", "tractus-rec", "diar_helper", "diar-helper", "tractus-diar"]);
const RECORDER_IDS = new Set(["recorder", "tractus-rec"]);

export const CAP_NAME: Record<CapId, string> = {
  record: t("녹음"),
  convert: t("텍스트 변환"),
  diarize: t("참석자 구분"),
  "diarize-many": t("9명 이상 구분"),
  align: t("단어 싱크"),
  "smart-search": t("스마트 검색"),
  live: t("실시간 텍스트 변환"),
  voices: t("목소리 등록"),
};

export const MODELS_LABEL = t("모델");
export const MODELS_OPEN = t("모델 화면 열기");
export const ONBOARD_MODELS = { label: t("변환 모델 받기"), hint: t("녹음을 텍스트로 바꾸는 모델입니다. 이 Mac에만 저장됩니다."), action: MODELS_OPEN };
export const CHECKUP_LABEL = t("시작 점검");
export const CHECKUP_OPEN = t("시작 점검 열기");

export const FIX_MODELS: Fix = { kind: "models", label: t("모델 설치") };
export const FIX_CHECKUP: Fix = { kind: "checkup", label: CHECKUP_OPEN };
export const FIX_SETTINGS: Fix = { kind: "settings", label: t("설정 열기") };

const REASON = {
  platform: t("Windows 미리보기에서는 아직 쓸 수 없는 기능입니다. 다음 판에서 하나씩 엽니다."),
  convert: t("변환 엔진이 없어 텍스트로 변환할 수 없습니다. 모델 화면에서 설치하세요."),
  convertBoth: t("변환 엔진과 ffmpeg가 없어 텍스트로 변환할 수 없습니다. 모델 화면에서 변환 엔진을 설치하고, 터미널에서 brew install ffmpeg를 실행하세요."),
  ffmpeg: t("음성 파일을 읽는 데 필요한 ffmpeg가 없어 텍스트로 변환할 수 없습니다. 터미널에서 brew install ffmpeg로 설치한 뒤 시작 점검에서 다시 확인하세요."),
  diarize: t("참석자 구분 모델이 없어 참석자를 나누지 못했습니다. 모델 화면에서 설치하면 다음 변환부터 참석자를 나눕니다."),
  diarizeMany: t("9명 이상 구분에 필요한 도구가 없어 참석자를 최대 8명까지만 구분합니다. 모델 화면에서 안내를 확인하세요."),
  align: t("단어 싱크 모델이 없어 단어 싱크를 맞출 수 없습니다. 모델 화면에서 설치하세요."),
  smartSearch: t("스마트 검색 모델이 없어 단어 일치로만 찾습니다. 모델 화면에서 설치하세요."),
  liveLite: t("실시간 텍스트 변환에는 작은 변환 엔진(0.6B)이 따로 필요합니다. 표준 변환 엔진을 설치했어도 마찬가지입니다. 모델 화면에서 설치하세요."),
  liveFiles: t("실시간 텍스트 변환에 필요한 파일(목소리 구간 감지)이 없습니다. 모델 화면에서 설치하세요."),
  liveMemory: t("이 Mac은 메모리가 16 GB 미만이라 실시간 텍스트 변환을 켜지 않습니다. 녹음은 정상 진행되고, 녹음 종료 후 텍스트로 변환합니다."),
  liveRecorder: t("녹음 프로그램(tractus-rec)을 찾지 못해 실시간 텍스트 변환을 쓸 수 없습니다. 설정에서 실행 파일 경로를 확인하세요."),
  record: t("녹음 프로그램(tractus-rec)을 찾지 못해 녹음할 수 없습니다. 설정에서 실행 파일 경로를 확인하세요."),
  alignFfmpeg: t("음성 파일을 읽는 데 필요한 ffmpeg가 없어 단어 싱크를 맞출 수 없습니다. 터미널에서 brew install ffmpeg로 설치한 뒤 시작 점검에서 다시 확인하세요."),
  voicesFfmpeg: t("음성 파일을 읽는 데 필요한 ffmpeg가 없어 목소리를 등록할 수 없습니다. 이름만 바꿀 수 있습니다. 터미널에서 brew install ffmpeg로 설치한 뒤 시작 점검에서 다시 확인하세요."),
  voices: t("목소리 인식 모델이 없어 목소리를 등록할 수 없습니다. 이름만 바꿀 수 있습니다. 모델 화면에서 설치하세요."),
} as const;

const isTool = (id: string) => TOOL_IDS.has(id);

export function decide(report: DoctorReport | null | undefined, id: CapId): Decision {
  if (id === "record") return report && !report.rec_bin_exists ? { ok: false, reason: REASON.record, missing: ["recorder"], fix: FIX_SETTINGS } : OK;
  const cap = report?.doctor?.capabilities.find((c) => c.id === id);
  if (!cap || cap.ready) return OK;
  if (cap.missing.includes(PLATFORM_MISSING)) return { ok: false, reason: REASON.platform, missing: cap.missing, fix: null };
  const models = cap.missing.filter((m) => !isTool(m));
  const tools = cap.missing.filter(isTool);
  const noFfmpeg = tools.includes("ffmpeg");
  const noRecorder = tools.some((t) => RECORDER_IDS.has(t));
  const fail = (reason: string, fix: Fix): Decision => ({ ok: false, reason, missing: cap.missing, fix });
  switch (id) {
    case "convert":
      if (models.length > 0 && noFfmpeg) return fail(REASON.convertBoth, FIX_MODELS);
      if (models.length === 0 && noFfmpeg) return fail(REASON.ffmpeg, FIX_CHECKUP);
      return fail(REASON.convert, FIX_MODELS);
    case "live":
      if (cap.missing.includes("memory")) return fail(REASON.liveMemory, FIX_CHECKUP);
      if (noRecorder && models.length === 0) return fail(REASON.liveRecorder, FIX_SETTINGS);
      return fail(models.length > 0 && !models.includes("asr-lite") ? REASON.liveFiles : REASON.liveLite, FIX_MODELS);
    case "diarize":
      return fail(REASON.diarize, FIX_MODELS);
    case "diarize-many":
      return fail(REASON.diarizeMany, FIX_MODELS);
    case "align":
      return models.length === 0 && noFfmpeg ? fail(REASON.alignFfmpeg, FIX_CHECKUP) : fail(REASON.align, FIX_MODELS);
    case "smart-search":
      return fail(REASON.smartSearch, FIX_MODELS);
    case "voices":
      return models.length === 0 && noFfmpeg ? fail(REASON.voicesFfmpeg, FIX_CHECKUP) : fail(REASON.voices, FIX_MODELS);
  }
}

export const MODEL_MISSING_ERROR = t("변환 엔진 파일이 없어 진행하지 못했습니다. 모델 화면에서 설치하거나 설정의 ‘변환 엔진 위치’를 확인하세요.");
export const ASR_FALLBACK_WARNING = t("권장 변환 엔진이 없어 설치된 다른 변환 엔진으로 변환했습니다. 권장 엔진은 모델 화면에서 설치할 수 있습니다.");
export const MODEL_LOAD_FAILED_ERROR = t("변환 엔진을 불러오지 못했습니다. 모델 화면에서 다른 엔진을 고르거나 그 엔진을 지우고 다시 받으세요.");
export const ASR_ENGINE_MISSING_WARNING = t("고른 기본 변환 엔진이 없어 메모리에 맞는 기본 엔진으로 변환했습니다. 모델 화면에서 받거나 다른 엔진을 고르세요.");

export const RECORD_NOTICE_MODELS = t("녹음만 저장됩니다 · 변환 엔진 설치");
export const RECORD_NOTICE_FFMPEG = t("녹음만 저장됩니다 · ffmpeg 설치");
export function recordNotice(d: Decision): string | null {
  if (d.ok) return null;
  return d.fix?.kind === "checkup" ? RECORD_NOTICE_FFMPEG : RECORD_NOTICE_MODELS;
}

export const DROP_UNAVAILABLE = t("지금은 파일을 텍스트로 변환할 수 없습니다");

export const UNCONVERTED_SAVED = t("녹음을 저장했습니다. 지금은 텍스트로 변환할 수 없어 ‘변환 대기 중인 녹음’에 남겨 두었습니다. 준비가 끝나면 왼쪽 목록에서 변환하세요.");

export const SPEAKER_HINT = t("참석자 구분 모델이 없어 참석자를 나누지 못했습니다");
export const SPEAKER_HINT_DISMISS = t("이 안내 닫기");

export function speakerHintVisible(o: { diarize: Decision; isRecording: boolean; segments: number; speakers: number; dismissed: boolean }): boolean {
  return !o.diarize.ok && o.diarize.fix !== null && o.isRecording && o.segments > 0 && o.speakers === 0 && !o.dismissed;
}

export const showSearchNotice = (vectorUsed: boolean, smart: Decision): boolean => !vectorUsed && !smart.ok;

export function trackOf(recommended: string | null | undefined): "std" | "lite" {
  return /lite|0\.6|저사양/i.test(recommended ?? "") ? "lite" : "std"; // i18n-ok: 코어가 주는 이름을 읽는 정규식
}
