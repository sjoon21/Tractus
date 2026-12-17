import { useRef, useState, type ReactNode } from "react";
import { Pencil, Trash2 } from "lucide-react";
import { Button } from "@/components/ui/button";
import { GrowTextarea } from "@/components/ui/textarea";
import type { Memo } from "./lib";
import { MARK_EDIT_HINT, MARK_EDIT_LABEL, MEMO_TEXT_MAX, markDeleteLabel } from "./marks";

export function EditableMark({ memo, onSave, onDelete, children }: { memo: Memo; onSave: (text: string) => void; onDelete: () => void; children: ReactNode }) {
  const [editing, setEditing] = useState(false);
  const composing = useRef(false);
  const done = useRef(false);
  const isMemo = memo.kind === "memo";
  const open = () => {
    done.current = false;
    setEditing(true);
  };
  const finish = (value: string | null) => {
    if (done.current) return;
    done.current = true;
    setEditing(false);
    if (value !== null && value.trim() !== (memo.text ?? "")) onSave(value);
  };

  return (
    <div className="group flex min-w-0 items-start gap-1">
      {editing ? (
        <GrowTextarea
          autoFocus
          className="flex-1 py-1.5"
          onFocus={(e) => e.currentTarget.setSelectionRange(e.currentTarget.value.length, e.currentTarget.value.length)}
          defaultValue={memo.text ?? ""}
          maxLength={MEMO_TEXT_MAX}
          aria-label={MARK_EDIT_LABEL}
          title={MARK_EDIT_HINT}
          onCompositionStart={() => (composing.current = true)}
          onCompositionEnd={() => (composing.current = false)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && !composing.current && !e.nativeEvent.isComposing) {
              e.preventDefault();
              finish(e.currentTarget.value);
            } else if (e.key === "Escape") finish(null);
          }}
          onBlur={(e) => finish(e.currentTarget.value)}
        />
      ) : (
        <div className="min-w-0 flex-1" onDoubleClick={isMemo ? open : undefined} title={isMemo ? MARK_EDIT_HINT : undefined}>
          {children}
        </div>
      )}
      {!editing && (
        <span className="flex shrink-0 opacity-0 transition-opacity group-hover:opacity-100 group-focus-within:opacity-100">
          {isMemo && (
            <Button variant="ghost" size="icon-sm" aria-label={MARK_EDIT_LABEL} title={MARK_EDIT_LABEL} onClick={open}>
              <Pencil aria-hidden />
            </Button>
          )}
          <Button variant="ghost" size="icon-sm" aria-label={markDeleteLabel(memo)} title={markDeleteLabel(memo)} onClick={onDelete}>
            <Trash2 aria-hidden />
          </Button>
        </span>
      )}
    </div>
  );
}
