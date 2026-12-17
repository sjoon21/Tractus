import { t } from "./i18n";
import { isWindows } from "./platform";

export const LIVE_BLOCKS_RECORD = t("실시간 텍스트 변환을 켜 두면 변환이 끝난 뒤에 녹음할 수 있습니다. 설정에서 끄면 변환 중에도 녹음할 수 있습니다");

export interface RecordBusy {
  converting: boolean;
  saving: boolean;
  asking: boolean;
  liveOn: boolean;
}

export function recordBlock(b: RecordBusy): "asking" | "saving" | "live" | null {
  if (b.asking) return "asking";
  if (b.saving) return "saving";
  if (b.converting && b.liveOn) return "live";
  return null;
}

export const convertsWhileRecording = (recording: boolean, liveRec: boolean, windows = isWindows()): boolean => !recording || (!liveRec && !windows);
