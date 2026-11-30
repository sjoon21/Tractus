import type { ReactNode } from "react";
import { cn } from "./utils";

// 가운데 화면 아래에 뜨는 도크: 둥근 알약 하나에 자주 쓰는 것(패널 탭·도구)을 모은다. 안쪽은 DockGroup으로 나누고 그 사이에 구분선이 선다
// 좁으면 가로로 스크롤한다(줄을 바꾸지 않는다). size="md"(docs/design/tact.md 3.2 M 크기)는 알약 안쪽이 넓고 아이콘 단추가 34px이다.
// align은 아래 묶음 안의 자리(왼쪽·가운데·오른쪽), vertical은 본문 오른쪽에 겹치는 세로 도크다(구분선이 가로로 눕는다).

const ALIGN = { start: "justify-start", center: "justify-center", end: "justify-end" } as const;

export function Dock({ children, label, className, size, align = "center", vertical = false }: { children: ReactNode; label: string; className?: string; size?: "md"; align?: "start" | "center" | "end"; vertical?: boolean }) {
  return (
    <div className={cn("flex", vertical ? "max-h-full flex-col" : cn(ALIGN[align], "px-4 pt-2 pb-2"))}>
      <div
        role="toolbar"
        aria-label={label}
        aria-orientation={vertical ? "vertical" : undefined}
        className={cn(
          "flex max-w-full items-center gap-1 border border-border bg-card px-1.5 py-1 shadow-pop",
          vertical ? "is-vertical max-h-full flex-col overflow-y-auto rounded-[26px]" : "overflow-x-auto rounded-full",
          size === "md" && "px-[7px] py-[5px] [&_.size-7]:size-[34px]",
          className,
        )}
      >
        {children}
      </div>
    </div>
  );
}

/** 도크 안의 묶음: 앞 묶음과 구분선으로 나뉜다 (세로 도크에서는 위에 가로선) */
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
