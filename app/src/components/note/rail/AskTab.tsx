import { AskPanel } from "../../../AskPanel";
import { LOCK_NOTICE } from "../../../attach";
import { useNoteView } from "../../../note/NoteViewContext";
import { railNotice } from "../../../recorded";
import { PENDING } from "../styles";

export function AskTab({ onCite }: { onCite: (m: string, segId: string, sec: number) => void }) {
  const n = useNoteView();
  if (n.recorded)
    return (
      <p className={PENDING} role="status">
        {railNotice("ask", true)}
      </p>
    );
  if (n.attach?.lock)
    return (
      <p className={PENDING} role="status">
        {LOCK_NOTICE[n.attach.lock]}
      </p>
    );
  const req = n.tactReq?.action === "ask" ? { nonce: n.tactReq.nonce, question: n.tactReq.question ?? "" } : null;
  return (
    <AskPanel
      scope={{ kind: "meeting", id: n.id, starts: n.starts, memoLines: n.memoLines.size > 0 ? n.memoLines : undefined, memoNote: n.memoNote }}
      onCite={onCite}
      request={req}
      onRequestDone={n.doneTact}
      onPhase={n.setAskPhase}
    />
  );
}
