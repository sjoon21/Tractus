import { useEffect, useRef, useState } from "react";
import type { Decision } from "./caps";
import { AFTER_ASK, askView, type AskChoice } from "./afterRecord";
import { useCapabilities } from "./useCapabilities";
import { Button, buttonVariants } from "@/components/ui/button";
import { DIALOG, DIALOG_BODY, DIALOG_FOOTER, DIALOG_TEXT, DIALOG_TITLE } from "@/components/ui/dialog";
import { checkClass } from "@/components/ui/switch";
import { cn } from "@/components/ui/utils";

export function AfterRecordDialog({ seconds, convert, onChoose }: { seconds: number; convert: Decision; onChoose: (choice: AskChoice, remember: boolean) => void }) {
  const { fixAction } = useCapabilities();
  const view = askView(convert);
  const dialog = useRef<HTMLDialogElement>(null);
  const first = useRef<HTMLButtonElement>(null);
  const [remember, setRemember] = useState(false);
  const done = useRef(false);
  const pick = (choice: AskChoice, keep: boolean) => {
    if (done.current) return;
    done.current = true;
    onChoose(choice, keep);
  };
  useEffect(() => {
    const d = dialog.current;
    if (!d) return;
    if (!d.open) d.showModal();
    first.current?.focus();
    return () => d.close();
  }, []);
  return (
    <dialog
      ref={dialog}
      className={DIALOG}
      role="alertdialog"
      aria-labelledby="after-title"
      aria-describedby="after-body"
      onCancel={(e) => {
        e.preventDefault();
        pick("later", false);
      }}
    >
      <div className={DIALOG_BODY}>
        <h2 id="after-title" className={DIALOG_TITLE}>{AFTER_ASK.title}</h2>
        <p id="after-body" className={DIALOG_TEXT}>{AFTER_ASK.body(seconds)}</p>
        {view.reason && !convert.ok && (
          <p className="m-0 flex flex-wrap items-center gap-2 rounded-md bg-memo-wash px-3 py-2 text-xs" role="status">
            <span>{view.reason}</span>
            {convert.fix && (
              <Button variant="outline" size="sm" className="h-6" onClick={() => convert.fix && fixAction(convert.fix)}>
                {convert.fix.label}
              </Button>
            )}
          </p>
        )}
        <label className="mt-2 flex items-start gap-2.5 text-[13px]">
          <input type="checkbox" className={cn(checkClass, "mt-0.5")} checked={remember} onChange={(e) => setRemember(e.target.checked)} />
          <span>
            {AFTER_ASK.remember}
            <small className="mt-0.5 block text-xs text-muted-foreground">{AFTER_ASK.rememberHint}</small>
          </span>
        </label>
      </div>
      <div className={DIALOG_FOOTER}>
        <button ref={view.focus === "later" ? first : undefined} type="button" className={buttonVariants({ variant: "outline" })} onClick={() => pick("later", remember)}>
          {AFTER_ASK.later}
        </button>
        <button
          ref={view.focus === "convert" ? first : undefined}
          type="button"
          className={buttonVariants()}
          aria-disabled={view.convertEnabled ? undefined : true}
          title={view.reason ?? undefined}
          onClick={() => view.convertEnabled && pick("convert", remember)}
        >
          {AFTER_ASK.convert}
        </button>
      </div>
    </dialog>
  );
}
