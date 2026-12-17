import { useEffect, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import { DIALOG, DIALOG_BODY, DIALOG_FOOTER, DIALOG_TITLE } from "@/components/ui/dialog";
import { api, errText } from "./api";
import { NEW_VERSION_DIALOG, NOTES_LABEL } from "./update";

export function UpdateDialog({ version, notes, onOpen, onLater }: { version: string; notes: string | null; onOpen: () => void; onLater: () => void }) {
  const dialog = useRef<HTMLDialogElement>(null);
  const safe = useRef<HTMLButtonElement>(null);
  const [linkError, setLinkError] = useState<string | null>(null);
  useEffect(() => {
    const d = dialog.current;
    if (!d) return;
    if (!d.open) d.showModal();
    safe.current?.focus();
    return () => d.close();
  }, []);
  return (
    <dialog
      ref={dialog}
      className={DIALOG}
      aria-labelledby="update-title"
      onCancel={(e) => {
        e.preventDefault();
        onLater();
      }}
    >
      <div className={DIALOG_BODY}>
        <h2 id="update-title" className={DIALOG_TITLE}>
          {NEW_VERSION_DIALOG.title(version)}
        </h2>
        {notes && <pre className="m-0 mt-1 max-h-64 overflow-auto whitespace-pre-wrap rounded-md bg-secondary px-3 py-2.5 font-sans text-[13px] leading-relaxed text-muted-foreground">{notes}</pre>}
        <span className="text-xs">
          <Button variant="link" size="sm" className="h-auto px-0 text-xs" onClick={() => void api.openReleaseNotes(version).then(() => setLinkError(null), (e) => setLinkError(errText(e)))}>
            {NOTES_LABEL} ({version})
          </Button>
          {linkError && <span className="ml-2 text-destructive">{linkError}</span>}
        </span>
      </div>
      <div className={DIALOG_FOOTER}>
        <Button ref={safe} variant="outline" onClick={onLater}>
          {NEW_VERSION_DIALOG.later}
        </Button>
        <Button onClick={onOpen}>
          {NEW_VERSION_DIALOG.open}
        </Button>
      </div>
    </dialog>
  );
}
