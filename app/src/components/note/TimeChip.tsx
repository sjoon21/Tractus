import { CHIP } from "@/components/panel/chip";
import { citeLabel } from "../../ask";
import { evidenceStart, fmtTime } from "../../lib";
import { t } from "../../i18n";

export type MemoChips = { lines: Map<string, number>; onPick: (segId: string) => void; tagged?: boolean };

export function TimeChip({ ids, starts, onSeek, memo }: { ids: string[]; starts: Map<string, number>; onSeek: (t: number) => void; memo?: MemoChips | null }) {
  const line = memo && ids.filter((i) => memo.lines.has(i)).sort((a, b) => (memo.lines.get(a) ?? 0) - (memo.lines.get(b) ?? 0))[0];
  const at = evidenceStart(ids, starts);
  if (at === null && !line) return null;
  return (
    <>
      {at !== null && (
        <button className={CHIP} onClick={() => onSeek(at)} title={t("근거 대화로 이동 ({time})", { time: fmtTime(at) })}>
          {fmtTime(at)}
        </button>
      )}
      {memo && line && (
        <button className={CHIP} onClick={() => memo.onPick(line)} title={t("메모의 줄로 이동")}>
          {citeLabel(0, { memo: true, line: memo.lines.get(line), tagged: memo.tagged })}
        </button>
      )}
    </>
  );
}
