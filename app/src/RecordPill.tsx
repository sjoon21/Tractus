import { Mic } from "lucide-react";
import { ADD_RECORDING, ADD_TITLE, type AttachControls, type AttachTarget } from "./attach";
import { Button } from "@/components/ui/button";

export function RecordPill({ memoNote, attach, target }: { memoNote: boolean; attach?: AttachControls; target: AttachTarget }) {
  if (!memoNote || !attach || attach.lock) return null;
  return (
    <div className="pointer-events-none flex shrink-0 justify-center pt-1 pb-5">
      <Button variant="outline" size="lg" className="pointer-events-auto rounded-full shadow-pop" disabled={!!attach.blocked} title={attach.blocked ?? ADD_TITLE} onClick={() => attach.onRecord(target)}>
        <span aria-hidden className="size-2 rounded-full bg-rec" />
        <Mic aria-hidden />
        {ADD_RECORDING}
      </Button>
    </div>
  );
}
