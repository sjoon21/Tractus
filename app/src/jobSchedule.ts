import { convertsWhileRecording } from "./recordBusy";

export interface Activity {
  recording: boolean;
  liveRec: boolean;
  asking: boolean;
  transcribeRunning: boolean;
  transcribeWaiting: boolean;
  finishRunning: boolean;
  converting: boolean;
  convertRunning: boolean;
  importRunning: boolean;
  importWaiting: boolean;
}

export const isTranscribing = (a: Activity): boolean => a.transcribeRunning || a.transcribeWaiting || a.finishRunning || a.converting;

export const canStartTranscribe = (a: Activity): boolean =>
  a.transcribeWaiting && !a.transcribeRunning && !a.importRunning && !a.convertRunning && convertsWhileRecording(a.recording, a.liveRec);

export const canStartConvert = (a: Activity): boolean =>
  a.converting && convertsWhileRecording(a.recording, a.liveRec) && !a.asking && !a.transcribeRunning && !a.transcribeWaiting && !a.finishRunning && !a.importRunning;

export const canStartImport = (a: Activity, windows?: boolean): boolean =>
  a.importWaiting && !a.importRunning && !isTranscribing(a) && convertsWhileRecording(a.recording, false, windows);
