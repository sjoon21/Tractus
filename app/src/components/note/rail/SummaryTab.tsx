import { flushMemos } from "../../../memo";
import { useNoteView } from "../../../note/NoteViewContext";
import { railNotice } from "../../../recorded";
import { SummariesPanel } from "../../../SummariesPanel";
import type { SummaryDoc } from "../../../summaries";
import { PENDING } from "../styles";
import { TimeChip } from "../TimeChip";

export function SummaryTab({ onSelect, sendToMemo }: { onSelect: (d: SummaryDoc | null) => void; sendToMemo: (markdown: string) => Promise<void> }) {
  const n = useNoteView();
  if (n.recorded)
    return (
      <p className={PENDING} role="status">
        {railNotice("summary", true)}
      </p>
    );
  return (
    <SummariesPanel
      id={n.id}
      memoNote={n.memoNote}
      rev={n.summaryRev}
      prepare={async () => !n.attach?.lock && (await flushMemos())}
      blocked={n.busy || !!n.attach?.lock}
      editSeq={n.edit.editSeq}
      editSeqRef={n.edit.editSeqRef}
      editKinds={n.edit.editKinds}
      chip={(ids) => <TimeChip ids={ids} starts={n.railStarts} onSeek={n.seekTo} memo={n.memoLines.size > 0 ? { lines: n.memoLines, onPick: n.openMemoLine, tagged: !n.memoNote } : null} />}
      notify={n.notify}
      onRunning={n.setRunning.summary}
      onSelect={onSelect}
      onChanged={n.onChanged}
      onToMemo={n.memoNote || n.recorded ? undefined : sendToMemo}
    />
  );
}
