import { useEffect } from "react";
import { canStartConvert, canStartImport, canStartTranscribe, type Activity } from "./jobSchedule";

export function useWorkScheduler({
  activity,
  listLoaded,
  startNextTranscribe,
  tryStartConvert,
  convertWatch,
  startNextImport,
  waitKey,
  importKey,
}: {
  activity: Activity;
  listLoaded: boolean;
  startNextTranscribe: () => void;
  tryStartConvert: (listLoaded: boolean, canStart: boolean) => void;
  convertWatch: unknown;
  startNextImport: () => void;
  waitKey: unknown;
  importKey: unknown;
}) {
  const a = activity;
  useEffect(() => {
    if (canStartTranscribe(a)) startNextTranscribe();
  }, [waitKey, a.transcribeRunning, a.importRunning, a.convertRunning, a.recording, a.liveRec, startNextTranscribe]);

  const canConvert = canStartConvert(a);
  useEffect(() => {
    tryStartConvert(listLoaded, canConvert);
  }, [tryStartConvert, convertWatch, listLoaded, canConvert, a.convertRunning]);

  useEffect(() => {
    if (canStartImport(a)) startNextImport();
  }, [importKey, a.importRunning, a.transcribeRunning, a.transcribeWaiting, a.finishRunning, a.converting, startNextImport]);
}
