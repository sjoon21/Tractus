import { useEffect, useRef } from "react";
import { Button } from "@/components/ui/button";
import { DIALOG, DIALOG_BODY, DIALOG_FOOTER, DIALOG_TEXT, DIALOG_TITLE, DIALOG_WARN } from "@/components/ui/dialog";

export function ConfirmDialog({
  title,
  body,
  warning = null,
  cancelLabel,
  confirmLabel,
  busy,
  safe: harmless = false,
  onCancel,
  onConfirm,
}: {
  title: string;
  body: string;
  warning?: string | null;
  cancelLabel: string;
  confirmLabel: string;
  busy: boolean;
  safe?: boolean;
  onCancel: () => void;
  onConfirm: () => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const safe = useRef<HTMLButtonElement>(null);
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
      role="alertdialog"
      aria-labelledby="confirm-title"
      aria-describedby={warning ? "confirm-warning confirm-body" : "confirm-body"}
      aria-busy={busy}
      onCancel={(e) => {
        e.preventDefault();
        if (!busy) onCancel();
      }}
    >
      <div className={DIALOG_BODY}>
        <h2 id="confirm-title" className={DIALOG_TITLE}>{title}</h2>
        {warning && (
          <p id="confirm-warning" className={DIALOG_WARN}>
            {warning}
          </p>
        )}
        <p id="confirm-body" className={DIALOG_TEXT}>{body}</p>
      </div>
      <div className={DIALOG_FOOTER}>
        <Button ref={safe} variant="outline" disabled={busy} onClick={onCancel}>
          {cancelLabel}
        </Button>
        <Button variant={harmless ? "default" : "destructive"} disabled={busy} onClick={onConfirm}>
          {confirmLabel}
        </Button>
      </div>
    </dialog>
  );
}
