// 하위 프로세스 이벤트·경고/오류 코드·변환 작업 및 녹음 상태 리듀서.
import { ASR_ENGINE_MISSING_WARNING, ASR_FALLBACK_WARNING, MODEL_LOAD_FAILED_ERROR, MODEL_MISSING_ERROR } from "../caps";
import { t } from "../i18n";
import type { PolishSuggestion } from "../polish";
import type { Memo } from "./transcript";

// ── 하위 프로세스 이벤트 → 화면 상태 (docs/desktop.md §1·§2). 이벤트 끝에는 Rust가 붙인 exit가 온다 ──

/** stderr 끝 세 줄 (typer 접두어 `Error: `·`Error: Invalid value for MEETING: `(따옴표는 있을 수도 있다)는 뗀다). 비어 있으면 fallback. */
export const stderrTail = (stderr: string, fallback: string) =>
  stderr
    .trim()
    .split("\n")
    .slice(-3)
    .map((l) => l.replace(/^Error: (?:Invalid value for [^:]*: )?/, ""))
    .join("\n") || fallback;

/** 프로세스 종료 문장. code null = 신호로 끝남(kill -9, 메모리 부족) → 괄호 없이 문장만 */
export const exitSentence = (sentence: string, code: number | null) => (code === null ? sentence : t("{sentence} (종료 코드 {code})", { sentence, code }));

/** 이벤트 없이 끝난 프로세스: 첫 줄은 앱 문장(…(종료 코드 N)), 다음 줄부터 stderr 끝 (자세히) */
export const exitMessage = (sentence: string, stderr: string) => [sentence, stderrTail(stderr, "")].filter(Boolean).join("\n");

const JOB_EXIT = t("작업이 예기치 않게 끝났습니다");

// ── 코어 경고·오류 코드 → 화면 문장 (WORDS.md §4.7). 모르는 코드는 코어 문구 그대로(경고) / 작업별 기본 문장(오류) ──

export const WARNING_TEXT: Record<string, string> = {
  duplicate: t("이미 텍스트로 변환한 파일입니다."),
  diarizer_missing: t("참석자 구분에 필요한 파일이 없어 참석자 구분 없이 변환했습니다."),
  diarizer_failed: t("말하는 사람을 구분하지 못해 참석자 구분 없이 변환했습니다. 노트에서 참석자를 직접 지정할 수 있습니다."),
  diarizer_cap_failed: t("참석자가 많아 정밀하게 구분하지 못했습니다. 최대 8명까지만 구분했습니다."),
  diarizer_cap: t("참석자가 8명을 넘을 수 있지만 최대 8명까지만 구분했습니다."),
  fluid_missing: t("참석자가 8명을 넘을 수 있지만 최대 8명까지만 구분했습니다."),
  voices_model_missing: t("목소리 인식에 필요한 파일이 없어 등록된 참석자를 확인하지 않았습니다."),
  voices_failed: t("등록된 참석자 목소리를 확인하지 못했습니다. 참석자 이름은 노트에서 직접 지정할 수 있습니다."),
  aligner_missing: t("단어 싱크에 필요한 파일이 없어 단어 싱크 없이 저장했습니다."),
  asr_track_fallback: ASR_FALLBACK_WARNING,
  asr_engine_missing: ASR_ENGINE_MISSING_WARNING,
  tracks_missing: t("보관한 녹음 원본이 없어 저장된 오디오로 변환했습니다. 음질이 조금 낮을 수 있습니다."),
  aligner_failed: t("단어 싱크를 맞추지 못했습니다. 노트의 ‘단어 싱크 맞추기’로 다시 시도할 수 있습니다."),
  chat_save_failed: t("질문 기록을 저장하지 못했습니다. 답변은 그대로 볼 수 있습니다."),
  append_remap_failed: t("요약이나 질문 기록의 일부를 새 내용에 맞게 옮기지 못했습니다."),
  live_lagging: t("실시간 텍스트 변환이 녹음을 따라가지 못해 일부 구간을 건너뜁니다. 녹음과 녹음 종료 후 변환에는 영향이 없습니다."),
  system_zero: t("상대방 소리(시스템 오디오)가 5초 동안 들리지 않습니다. 시스템 설정 > 개인정보 보호 및 보안 > 화면 및 시스템 오디오 녹음 권한을 확인하세요."),
};

export const ERROR_TEXT: Record<string, string> = {
  model_missing: MODEL_MISSING_ERROR,
  model_load_failed: MODEL_LOAD_FAILED_ERROR,
  platform: t("Windows 미리보기에서는 아직 쓸 수 없는 기능입니다."),
  unsupported_platform: t("Windows 미리보기에서는 아직 지원하지 않습니다."),
  runtime_missing: t("텍스트로 변환하는 데 필요한 구성 요소를 불러오지 못했습니다. 앱을 다시 설치하세요."),
  audio_failed: t("음성 파일을 읽지 못했습니다. 소리가 있는 오디오·동영상 파일인지 확인하세요."),
  ffmpeg_missing: t("음성 파일을 읽는 데 필요한 ffmpeg가 없습니다. 터미널에서 brew install ffmpeg로 설치하세요."),
  recording_missing: t("녹음된 소리가 없습니다. 마이크 권한과 입력 장치를 확인하세요."),
  note_audio_missing: t("이 노트의 녹음 파일을 찾을 수 없습니다."),
  interrupted: t("변환을 중단했습니다. 다시 변환하면 멈춘 곳부터 이어서 진행합니다."),
  incomplete: t("변환이 끝나지 않은 구간이 있습니다. 다시 변환하면 멈춘 곳부터 이어서 진행합니다."),
  not_recorded: t("이미 텍스트로 변환한 노트입니다."),
  not_converted: t("먼저 텍스트로 변환하세요."),
  align_interrupted: t("단어 싱크를 맞추다가 중단했습니다. 대화 내용은 저장했고, 노트의 ‘단어 싱크 맞추기’로 나중에 맞출 수 있습니다."),
  no_segments: t("인식된 대화가 없어 요약할 수 없습니다."),
  bad_input: t("요약 유형이나 요약 방법을 확인해 주세요. 지운 유형이거나 입력이 올바르지 않을 수 있습니다."),
  llm_config: t("AI 공급자 설정이 없거나 잘못되었습니다. 설정에서 API 키를 등록하세요."),
  llm_local_only: t("로컬 전용 모드에서는 외부 AI 공급자를 쓸 수 없습니다."),
  llm_api: t("AI 공급자에서 오류가 났습니다. 잠시 후 다시 시도하세요."),
  llm_auth: t("API 키가 맞지 않거나 사용 권한이 없습니다. 설정에서 키를 확인하세요."),
  llm_rate: t("AI 공급자의 사용량 한도를 넘었거나 요청이 몰렸습니다. 잠시 후 다시 시도하세요."),
  llm_model: t("AI 모델을 찾을 수 없습니다. 설정에서 AI 모델 이름과 공급자 주소를 확인하거나, ‘AI 모델 목록 불러오기’로 쓸 수 있는 이름을 고르세요."),
  llm_busy: t("AI 공급자가 바쁩니다. 잠시 뒤 다시 시도하세요."),
  llm_context: t("대화 내용이 너무 길어 AI가 처리하지 못했습니다. 더 큰 AI 모델을 쓰거나 질문 범위를 줄여 보세요."),
  llm_conn: t("AI 공급자에 연결하지 못했습니다. 인터넷 연결과 공급자 주소를 확인하세요."),
  llm_invalid: t("AI 응답이 형식에 맞지 않았습니다. 다시 시도해 주세요."),
  live_low_memory: t("이 Mac은 메모리가 16 GB 미만이라 실시간 텍스트 변환을 켜지 않습니다. 녹음은 정상 진행되고, 녹음 종료 후 텍스트로 변환합니다."),
  live_failed: t("실시간 텍스트 변환을 계속하지 못했습니다."),
  append_has_audio: t("이미 녹음이 있는 노트에는 녹음을 추가할 수 없습니다."),
  append_note_missing: t("노트를 찾을 수 없습니다. 삭제되었거나 옮겨졌을 수 있습니다."),
};

/** 코드가 없는 오류의 작업별 기본 문장 */
export const JOB_ERROR = {
  transcribe: t("텍스트로 변환하지 못했습니다"),
  convert: t("텍스트로 변환하지 못했습니다"),
  finish: t("녹음을 저장하지 못했습니다"),
  import: t("텍스트로 변환하지 못했습니다"),
  summarize: t("요약하지 못했습니다"),
  align: t("단어 싱크를 맞추지 못했습니다"),
  ask: t("답변을 받지 못했습니다"),
  polish: t("교정하지 못했습니다"),
  live: t("실시간 변환이 일시 중지되었습니다 (녹음은 정상 진행 중)"),
} as const;

/** 앱(Rust invoke 거부)이 만든 오류: 첫 줄이 이미 WORDS.md 문장이라 그대로 보이고, 둘째 줄부터(OS 오류 문구 등)는 접힌 '자세히'로 간다 (예: 실행 파일 경로를 확인하세요) */
export const APP_ERROR = "app";

/** 첫 줄 = 화면 문장, 나머지 = 원래 문구('자세히'). Rust 오류 문자열의 규칙 (removal.rs) */
export function splitMessage(message: string): { text: string; detail: string | null } {
  const [text, ...rest] = message.split("\n");
  return { text, detail: rest.join("\n").trim() || null };
}

/**
 * 오류 → 화면 문장(text)과 원래 문구(detail, 접힌 '자세히'). 앱 오류 > 코드 문장 > 앱이 만든 종료 문장(첫 줄이 "(종료 코드 N)"으로 끝남) > 기본 문장.
 */
export function errorView(message: string | null, code: string | null | undefined, fallback: string): { text: string; detail: string | null } {
  if (code === APP_ERROR && message) return splitMessage(message);
  const mapped = code ? ERROR_TEXT[code] : undefined;
  if (mapped) return { text: mapped, detail: message || null };
  const [first, ...rest] = (message ?? "").split("\n");
  if (first === fallback || first === JOB_EXIT || /\((?:종료 코드|exit code) \d+\)$/.test(first)) return { text: first, detail: rest.join("\n") || null }; // i18n-ok: exitSentence의 두 언어 꼴
  return { text: fallback, detail: message || null };
}

export type JobEvent =
  | { job: string; event: "stage"; stage: string }
  | { job: string; event: "progress"; done: number; total: number; suggestions?: PolishSuggestion[]; range?: [string, string] }
  | { job: string; event: "done"; meeting_id: string; meeting_dir: string; summary_key?: string }
  | { job: string; event: "warning"; code: string; message: string }
  | { job: string; event: "error"; message: string; code?: string }
  | { job: string; event: "exit"; code: number | null; stderr: string };

export interface JobState {
  running: boolean;
  stage: string | null;
  done: number;
  total: number;
  meetingId: string | null;
  /** 코어 원래 문구 (화면에는 errorView로) */
  error: string | null;
  /** 코어 오류 코드 (ERROR_TEXT) */
  errorCode: string | null;
  /** 끝나지 않는 경고 (예: diarizer_missing → 화자 없이 계속) */
  warnings: { code: string; message: string }[];
}

export const IDLE_JOB: JobState = { running: false, stage: null, done: 0, total: 0, meetingId: null, error: null, errorCode: null, warnings: [] };

/** 성공은 exit 0 + done 이벤트. 그 밖의 종료는 error 이벤트 메시지(+코드), 없으면 "작업이 예기치 않게 끝났습니다 (종료 코드 N)" + stderr 끝부분. */
export function jobReduce(s: JobState, ev: JobEvent): JobState {
  switch (ev.event) {
    case "stage":
      return { ...s, stage: ev.stage, done: 0, total: 0 };
    case "progress":
      return { ...s, done: ev.done, total: ev.total };
    case "done":
      return { ...s, meetingId: ev.meeting_id };
    case "warning":
      return s.warnings.some((w) => w.code === ev.code) ? s : { ...s, warnings: [...s.warnings, { code: ev.code, message: ev.message }] };
    case "error":
      return { ...s, error: ev.message, errorCode: ev.code ?? null };
    case "exit": {
      const ok = ev.code === 0 && s.meetingId !== null;
      if (ok) return { ...s, running: false, error: null, errorCode: null };
      return { ...s, running: false, error: s.error ?? exitMessage(exitSentence(JOB_EXIT, ev.code), ev.stderr) };
    }
    default:
      // event 없는 줄(`tractus align`의 {"aligned": N, …} 결과)과 모르는 이벤트는 무시한다
      return s;
  }
}

/** 녹음 프로그램 stdin 명령 (Rust procs::recorder_line, docs/desktop.md §1) */
export type RecCommand = "bookmark" | "memo" | "mark_edit" | "mark_delete" | "stop" | "pause" | "resume" | "mute" | "unmute";

export type RecEvent =
  | { event: "started"; dir: string; tracks: string[]; started_at: string }
  | { event: "level"; t: number; mic: number | null; system: number | null }
  | { event: "mark"; t: number; kind: string; text: string | null }
  /** 메모를 고치거나 지운 뒤의 전체 목록 (mark_edit·mark_delete) */
  | { event: "marks"; marks: Memo[] }
  /** 일시정지·계속. elapsed는 일시정지한 시간을 뺀 녹음 시각(초) */
  | { event: "paused"; elapsed: number }
  | { event: "resumed"; elapsed: number }
  /** 마이크 끄기·켜기 (녹음은 계속, 마이크 트랙만 무음) */
  | { event: "muted"; elapsed: number }
  | { event: "unmuted"; elapsed: number }
  | { event: "warning"; code: string; message: string }
  | { event: "stopped"; dir: string; duration: number }
  | { event: "error"; message: string }
  | { event: "exit"; code: number | null; stderr: string };

// ── 녹음 방식. 기본은 대면 회의(방 안 여러 사람, 마이크 하나) ──

export type RecMode = "in_person" | "hybrid";

export const REC_MODES: { mode: RecMode; label: string; note: string }[] = [
  { mode: "in_person", label: t("대면 녹음"), note: t("마이크 하나로 방 안의 모든 사람을 녹음합니다. 노트북을 테이블 가운데에 두세요.") },
  { mode: "hybrid", label: t("화상·하이브리드"), note: t("상대방 소리(시스템 오디오)와 내 마이크를 함께 녹음합니다. 스피커로 들어도 에코를 제거합니다.") },
];

/** 설정 파일의 값 → 녹음 방식. 모르는 값이면 대면 회의. */
export const recMode = (v: unknown): RecMode => (v === "hybrid" ? "hybrid" : "in_person");

/** 녹음 방식 → tractus-rec record 추가 인수 (docs/desktop.md §1). */
export const recFlags = (mode: RecMode): string[] => (mode === "hybrid" ? ["--echo-cancel"] : ["--no-system"]);


/** 녹음을 계속하면서 알리는 경고 중 헬퍼 메시지에 설명을 덧붙이는 것 */
const WARNING_NOTE: Record<string, string> = {
  echo_cancel_failed: t("에코 제거 없이 녹음을 계속합니다. 스피커 소리가 마이크에 섞여 같은 말이 두 번 기록될 수 있습니다."),
};

/** 경고 → 화면 문장: 코드 문장(WARNING_TEXT) > 헬퍼 메시지 + 설명(WARNING_NOTE) > 코어 메시지 그대로 */
export const warningText = (w: { code: string; message: string }): string =>
  WARNING_TEXT[w.code] ?? (WARNING_NOTE[w.code] ? `${w.message} — ${WARNING_NOTE[w.code]}` : w.message);

export type RecPhase = "idle" | "starting" | "recording" | "paused" | "stopping" | "stopped" | "error";

/** 소리를 받고 있거나(녹음 중) 일시정지한 녹음: 끝내기·북마크·메모가 되고, 새 녹음은 시작하지 못한다 */
export const isRecLive = (phase: RecPhase): boolean => phase === "recording" || phase === "paused";

export interface RecState {
  phase: RecPhase;
  mode: RecMode;
  dir: string | null;
  t: number;
  mic: number | null;
  system: number | null;
  tracks: string[];
  /** 마이크를 껐다 (일시정지·계속을 지나도 그대로) */
  muted: boolean;
  marks: Memo[];
  warnings: { code: string; message: string }[];
  error: string | null;
}

export const IDLE_REC: RecState = { phase: "idle", mode: "in_person", dir: null, t: 0, mic: null, system: null, tracks: [], muted: false, marks: [], warnings: [], error: null };

/** 같은 경고는 한 번만 보인다. stopped 없이 끝나면(exit) 오류다. */
export function recReduce(s: RecState, ev: RecEvent): RecState {
  switch (ev.event) {
    case "started":
      return { ...s, phase: "recording", dir: ev.dir, tracks: ev.tracks };
    case "level":
      // 일시정지 중에는 시계가 멈춘다: 헬퍼가 level을 계속 보내도 t는 일시정지한 시각 그대로
      return s.phase === "paused" ? { ...s, mic: ev.mic, system: ev.system } : { ...s, t: ev.t, mic: ev.mic, system: ev.system };
    case "paused":
      // 헬퍼는 일시정지 중 level을 내지 않는다 (docs/desktop.md §1): 미터를 비우고 계속한 뒤 다시 받는다
      return s.phase === "recording" ? { ...s, phase: "paused", t: ev.elapsed, mic: null, system: null } : s;
    case "resumed":
      return s.phase === "paused" || s.phase === "recording" ? { ...s, phase: "recording", t: ev.elapsed } : s;
    case "muted":
    case "unmuted":
      return isRecLive(s.phase) ? { ...s, muted: ev.event === "muted" } : s;
    case "mark":
      return { ...s, marks: [...s.marks, { t: ev.t, kind: ev.kind, text: ev.text }] };
    case "marks":
      return { ...s, marks: ev.marks };
    case "warning":
      return s.warnings.some((w) => w.code === ev.code) ? s : { ...s, warnings: [...s.warnings, { code: ev.code, message: ev.message }] };
    case "stopped":
      return { ...s, phase: "stopped", t: ev.duration, dir: ev.dir };
    case "error":
      return { ...s, phase: "error", error: ev.message };
    case "exit":
      if (s.phase === "stopped" || s.phase === "error") return s;
      return { ...s, phase: "error", error: stderrTail(ev.stderr, exitSentence(t("녹음이 예기치 않게 끝났습니다"), ev.code)) };
  }
}

