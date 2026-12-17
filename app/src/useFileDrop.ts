import { getCurrentWebview } from "@tauri-apps/api/webview";
import { useEffect, useRef, useState } from "react";
import type { AttachTarget } from "./attach";

export function useFileDrop(enqueue: (paths: string[]) => void) {
  const [dropping, setDropping] = useState(false);
  const [dropCount, setDropCount] = useState(0);
  const dropNote = useRef<AttachTarget | null>(null);
  const [dropAsk, setDropAsk] = useState<{ target: AttachTarget; path: string } | null>(null);
  useEffect(() => {
    const un = getCurrentWebview().onDragDropEvent(({ payload }) => {
      if (payload.type === "enter") {
        setDropping(payload.paths.length > 0);
        setDropCount(payload.paths.length);
      } else if (payload.type === "leave") setDropping(false);
      else if (payload.type === "drop") {
        setDropping(false);
        if (dropNote.current && payload.paths.length === 1) setDropAsk({ target: dropNote.current, path: payload.paths[0] });
        else if (payload.paths.length) enqueue(payload.paths);
      }
    });
    return () => void un.then((f) => f());
  }, [enqueue]);
  return { dropping, dropCount, dropNote, dropAsk, setDropAsk };
}
