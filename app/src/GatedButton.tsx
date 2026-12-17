import { useState, type ButtonHTMLAttributes } from "react";
import type { Decision } from "./caps";
import { t } from "./i18n";
import { useCapabilities } from "./useCapabilities";
import { Popover } from "./Popover";
import { Button } from "@/components/ui/button";
import { cn } from "@/components/ui/utils";

type GateProps = { gate: Decision };

export function GateHint({ gate, className = "" }: GateProps & { className?: string }) {
  const { fixAction } = useCapabilities();
  if (gate.ok) return null;
  return (
    <p className={cn("m-0 flex flex-wrap items-center gap-x-2 gap-y-1 text-xs text-muted-foreground", className)} role="status">
      <span>{gate.reason}</span>
      {gate.fix && (
        <Button variant="outline" size="sm" className="h-6" onClick={() => gate.fix && fixAction(gate.fix)}>
          {gate.fix.label}
        </Button>
      )}
    </p>
  );
}

export function GatedButton({ gate, onClick, className = "", disabled, children, ...rest }: GateProps & ButtonHTMLAttributes<HTMLButtonElement>) {
  const { fixAction } = useCapabilities();
  const [anchor, setAnchor] = useState<HTMLButtonElement | null>(null);
  const [open, setOpen] = useState(false);

  if (gate.ok || disabled) {
    return (
      <button {...rest} type={rest.type ?? "button"} className={className} disabled={disabled} onClick={onClick}>
        {children}
      </button>
    );
  }
  return (
    <>
      <button
        {...rest}
        ref={setAnchor}
        type="button"
        className={`${className} is-gated`}
        aria-disabled
        aria-haspopup="dialog"
        aria-expanded={open}
        title={gate.reason}
        onClick={(e) => {
          e.preventDefault();
          setOpen((o) => !o);
        }}
      >
        {children}
      </button>
      {open && anchor && (
        <Popover anchor={anchor} label={t("지금 쓸 수 없는 이유")} role="dialog" onClose={() => setOpen(false)}>
          {(close) => (
            <div className="grid max-w-[280px] gap-2.5 p-2">
              <p className="m-0 text-[13px] leading-relaxed text-muted-foreground">{gate.reason}</p>
              {gate.fix && (
                <Button
                  variant="outline"
                  size="sm"
                  className="justify-self-start"
                  autoFocus
                  onClick={() => {
                    close();
                    if (gate.fix) fixAction(gate.fix);
                  }}
                >
                  {gate.fix.label}
                </Button>
              )}
            </div>
          )}
        </Popover>
      )}
    </>
  );
}
