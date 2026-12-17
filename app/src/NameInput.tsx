import { useEffect, useRef, useState } from "react";
import { isImeKey } from "./lib";
import { checkFolderName, MAX_FOLDER_NAME, type Folder } from "./organize";
import { inputClass } from "@/components/ui/input";
import { cn } from "@/components/ui/utils";

export function NameInput({
  initial = "",
  siblings,
  self,
  ariaLabel,
  placeholder,
  cancelOnBlur,
  onSubmit,
  onCancel,
}: {
  initial?: string;
  siblings: readonly Folder[];
  self?: string;
  ariaLabel: string;
  placeholder?: string;
  cancelOnBlur?: boolean;
  onSubmit: (name: string) => void | Promise<void>;
  onCancel: () => void;
}) {
  const [draft, setDraft] = useState(initial);
  const [error, setError] = useState<string | null>(null);
  const composing = useRef(false);
  const input = useRef<HTMLInputElement>(null);
  const finished = useRef(false);
  useEffect(() => {
    input.current?.focus();
    input.current?.select();
  }, []);

  const submit = () => {
    const c = checkFolderName(draft, siblings, self);
    if (!c.ok) return setError(c.error);
    finished.current = true;
    void onSubmit(c.name);
  };
  const id = `name-error-${self ?? "new"}`;
  return (
    <div className="min-w-0 flex-1">
      <input
        className={cn(inputClass, "h-7")}
        ref={input}
        value={draft}
        maxLength={MAX_FOLDER_NAME + 20}
        placeholder={placeholder}
        aria-label={ariaLabel}
        aria-invalid={!!error}
        aria-describedby={error ? id : undefined}
        onChange={(e) => {
          setDraft(e.target.value);
          setError(null);
        }}
        onCompositionStart={() => (composing.current = true)}
        onCompositionEnd={() => (composing.current = false)}
        onKeyDown={(e) => {
          if (isImeKey(e.nativeEvent, composing.current)) return;
          if (e.key === "Enter") {
            e.preventDefault();
            submit();
          } else if (e.key === "Escape") {
            e.preventDefault();
            e.stopPropagation();
            finished.current = true;
            onCancel();
          }
        }}
        onBlur={() => {
          if (cancelOnBlur && !finished.current) {
            finished.current = true;
            onCancel();
          }
        }}
      />
      {error && (
        <p id={id} className="m-0 mt-1 text-xs text-destructive" role="alert">
          {error}
        </p>
      )}
    </div>
  );
}
