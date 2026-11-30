// 택트 메뉴의 동작과 패널로 가는 지름길 (docs/design/tact.md 3.2). 메뉴는 패널을 열고, 패널이 자기 선택(요약 유형·AI 공급자)으로 시작한다.
export type TactAction = "ask" | "polish" | "summary" | "minutes" | "enhance";

/** 메뉴가 패널에 남기는 요청. nonce가 오를 때마다 새 요청이다 (내보내기의 ExportReq와 같다) */
export interface TactRequest {
  action: "ask" | "summary" | "minutes" | "enhance";
  nonce: number;
  question?: string;
}

/**
 * 패널이 요청을 어떻게 할지: 자기 요청이 아니거나 이미 처리했으면 none, 아직 읽는 중이면 wait,
 * 결과가 있으면 다시 만들지 않고 open(열기만), 그 밖에는 run.
 */
export function requestToRun(req: TactRequest | null, action: TactRequest["action"], handled: number, ready: boolean, hasResult: boolean): "none" | "wait" | "run" | "open" {
  if (!req || req.action !== action || req.nonce <= handled) return "none";
  if (!ready) return "wait";
  return hasResult ? "open" : "run";
}
