import { useCallback, useState } from "react";
import { editQueue } from "../editQueue";
import { EDIT_BLOCKED } from "../remove";

export function useEditQueue(id: string) {
  const [editError, setEditError] = useState<string | null>(null);
  const [inFlight, setInFlight] = useState(0);
  const run = useCallback(
    <T,>(task: () => Promise<T>): Promise<T | undefined> => {
      setInFlight((n) => n + 1);
      return Promise.resolve(editQueue.run(id, task)).finally(() => setInFlight((n) => n - 1));
    },
    [id],
  );
  const isBlocked = useCallback(() => editQueue.isBlocked(id), [id]);
  const guard = useCallback(() => {
    if (!editQueue.isBlocked(id)) return false;
    setEditError(EDIT_BLOCKED);
    return true;
  }, [id]);
  const serial = useCallback((task: () => Promise<void>) => (guard() ? Promise.resolve() : run(task).then(() => {})), [guard, run]);
  return { editing: inFlight > 0, editError, setEditError, isBlocked, guard, run, serial };
}
export type EditQueue = ReturnType<typeof useEditQueue>;
