import type { ReactNode } from "react";
import { cn } from "./utils";

const ALIGN = { start: "justify-start", center: "justify-center", end: "justify-end" } as const;

export function Dock({ children, label, className, size, align = "center", vertical = false, lead }: { children: ReactNode; label: string; className?: string; size?: "md"; align?: "start" | "center" | "end"; vertical?: boolean; lead?: ReactNode }) {
  const pill = cn(
    "flex max-w-full items-center gap-1 border border-border bg-card px-1.5 py-1 shadow-pop",
    vertical ? "is-vertical max-h-full flex-col overflow-y-auto rounded-[26px]" : "overflow-x-auto rounded-full",
    size === "md" && "px-[7px] py-[5px] [&_.size-7]:size-[34px]",
    className,
  );
  return (
    <div className={cn("flex", vertical ? "max-h-full flex-col" : cn(ALIGN[align], "px-4 pt-2 pb-2"))}>
      {lead ? (
        <div role="toolbar" aria-label={label} aria-orientation={vertical ? "vertical" : undefined} className={cn("flex min-w-0 max-w-full", vertical ? "max-h-full flex-col items-center" : "items-center")}>
          <div className={cn("relative z-10 shrink-0", vertical ? "-mb-3" : "-mr-3 -translate-y-2.5")}>{lead}</div>
          <div className={cn(pill, vertical ? "pt-4" : "pl-4")}>{children}</div>
        </div>
      ) : (
        <div role="toolbar" aria-label={label} aria-orientation={vertical ? "vertical" : undefined} className={pill}>
          {children}
        </div>
      )}
    </div>
  );
}

export function DockGroup({ children, className }: { children: ReactNode; className?: string }) {
  return (
    <div
      className={cn(
        "flex shrink-0 items-center gap-0.5 in-[.is-vertical]:flex-col",
        "[&:not(:first-child)]:ml-1 [&:not(:first-child)]:border-l [&:not(:first-child)]:border-border [&:not(:first-child)]:pl-1.5",
        "in-[.is-vertical]:[&:not(:first-child)]:mt-1 in-[.is-vertical]:[&:not(:first-child)]:ml-0 in-[.is-vertical]:[&:not(:first-child)]:border-t in-[.is-vertical]:[&:not(:first-child)]:border-l-0 in-[.is-vertical]:[&:not(:first-child)]:pt-1.5 in-[.is-vertical]:[&:not(:first-child)]:pl-0",
        className,
      )}
    >
      {children}
    </div>
  );
}
