import type { InputHTMLAttributes } from "react";
import { cn } from "./utils";

export const switchClass =
  "relative h-[18px] w-8 shrink-0 cursor-pointer appearance-none rounded-full bg-border-strong outline-none transition-colors before:absolute before:top-0.5 before:left-0.5 before:size-3.5 before:rounded-full before:bg-white before:shadow-sm before:transition-transform checked:bg-[#34c759] checked:before:translate-x-3.5 focus-visible:ring-2 focus-visible:ring-ring disabled:cursor-default disabled:opacity-45";

export function Switch({ className, ...props }: Omit<InputHTMLAttributes<HTMLInputElement>, "type">) {
  return <input type="checkbox" role="switch" className={cn(switchClass, className)} {...props} />;
}

export const checkClass = "size-4 shrink-0 cursor-pointer accent-[var(--ring)] disabled:cursor-default";
