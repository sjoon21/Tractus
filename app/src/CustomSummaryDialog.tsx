import { useEffect, useId, useRef, useState } from "react";
import { t } from "./i18n";
import { isImeKey } from "./lib";
import { checkCustom, customSpec, MAX_NAME, promptCounter, type SummarySpec } from "./summaries";
import { Button } from "@/components/ui/button";
import { DIALOG, DIALOG_BODY, DIALOG_FOOTER, DIALOG_TEXT, DIALOG_TITLE } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { checkClass } from "@/components/ui/switch";
import { Textarea } from "@/components/ui/textarea";
import { cn } from "@/components/ui/utils";
import { forOs } from "./platform";

export const EXAMPLE_PROMPT = t("예: 고객이 말한 불만을 유형별로 모아서, 유형마다 어떤 대화에서 나왔는지 정리해 줘");

export function CustomSummaryDialog({ onCancel, onSubmit }: { onCancel: () => void; onSubmit: (spec: SummarySpec) => void }) {
  const dialog = useRef<HTMLDialogElement>(null);
  const [prompt, setPrompt] = useState("");
  const [save, setSave] = useState(false);
  const [name, setName] = useState("");
  const [tried, setTried] = useState(false);
  const [composing, setComposing] = useState(false);
  const ids = { prompt: useId(), name: useId(), promptErr: useId(), nameErr: useId(), hint: useId() };
  const check = checkCustom({ prompt, save, name });

  useEffect(() => {
    const d = dialog.current;
    if (!d) return;
    if (!d.open) d.showModal();
    return () => d.close();
  }, []);

  const submit = () => {
    setTried(true);
    if (check.ok) onSubmit(customSpec({ prompt, save, name }));
  };
  const enter = (e: React.KeyboardEvent, needMeta: boolean) => {
    if (e.key !== "Enter" || isImeKey(e.nativeEvent, composing) || e.shiftKey) return;
    if (needMeta && !(e.metaKey || e.ctrlKey)) return;
    e.preventDefault();
    submit();
  };
  const imeProps = { onCompositionStart: () => setComposing(true), onCompositionEnd: () => setComposing(false) };

  return (
    <dialog
      ref={dialog}
      className={cn(DIALOG, "w-[min(680px,calc(100vw-48px))]")}
      aria-labelledby="custom-summary-title"
      aria-describedby={ids.hint}
      onCancel={(e) => {
        e.preventDefault();
        if (!composing) onCancel();
      }}
    >
      <div className={cn(DIALOG_BODY, "gap-3")}>
        <div className="flex flex-col gap-1">
          <h2 id="custom-summary-title" className={DIALOG_TITLE}>
            {t("직접 프롬프트로 요약")}
          </h2>
          <p id={ids.hint} className={DIALOG_TEXT}>
            {t("원하는 요약 방법을 적으면 AI가 그대로 정리합니다. 항목마다 근거가 된 대화가 함께 표시됩니다.")}
          </p>
        </div>
        <div className="flex flex-col gap-1.5">
          <label className="text-[13px] font-medium" htmlFor={ids.prompt}>
            {t("요약 방법")}
          </label>
          <Textarea
            id={ids.prompt}
            className="min-h-36 resize-y aria-invalid:border-destructive aria-invalid:ring-destructive/20"
            rows={7}
            value={prompt}
            placeholder={EXAMPLE_PROMPT}
            spellCheck={false}
            autoFocus
            aria-invalid={tried && !!check.prompt}
            aria-describedby={tried && check.prompt ? ids.promptErr : undefined}
            onChange={(e) => setPrompt(e.target.value)}
            onKeyDown={(e) => enter(e, true)}
            {...imeProps}
          />
          <div className="flex min-h-4 justify-between gap-3 text-xs">
            <span id={ids.promptErr} className="text-destructive" role="alert">
              {tried || prompt.trim().length > 0 ? check.prompt : null}
            </span>
            <span className={cn("shrink-0 tabular-nums", check.prompt && prompt.trim() ? "text-destructive" : "text-subtle-foreground")}>{promptCounter(prompt)}</span>
          </div>
        </div>
        <label className="flex cursor-pointer items-start gap-2 text-[13px]">
          <input type="checkbox" className={cn(checkClass, "mt-0.5")} checked={save} onChange={(e) => setSave(e.target.checked)} />
          <span>{t("템플릿으로 저장 — 다음에도 이 요약 유형으로 고를 수 있습니다")}</span>
        </label>
        {save && (
          <div className="flex flex-col gap-1.5">
            <label className="text-[13px] font-medium" htmlFor={ids.name}>
              {t("이름 ({n}자까지)", { n: MAX_NAME })}
            </label>
            <Input
              id={ids.name}
              className="max-w-sm aria-invalid:border-destructive aria-invalid:ring-destructive/20"
              value={name}
              spellCheck={false}
              aria-invalid={tried && !!check.name}
              aria-describedby={tried && check.name ? ids.nameErr : undefined}
              onChange={(e) => setName(e.target.value)}
              onKeyDown={(e) => enter(e, false)}
              {...imeProps}
            />
            <span id={ids.nameErr} className="min-h-4 text-xs text-destructive" role="alert">
              {tried ? check.name : null}
            </span>
          </div>
        )}
      </div>
      <div className={DIALOG_FOOTER}>
        <Button variant="outline" onClick={onCancel}>
          {t("취소")}
        </Button>
        <Button aria-disabled={!check.ok} title={forOs("⌘Enter")} onClick={submit}>
          {t("요약 만들기")}
        </Button>
      </div>
    </dialog>
  );
}
