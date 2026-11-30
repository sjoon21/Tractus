// @vitest-environment jsdom
// 지름길 요청: 패널이 준비된 뒤 한 번만 시작하고, 다시 그려도 두 번 시작하지 않는다. 처리한 뒤의 새 요청도 받는다.
import { act, renderHook } from "@testing-library/react";
import { expect, test, vi } from "vitest";
import type { TactRequest } from "./actions";
import { useTactRequest, useTactShortcuts } from "./useTact";

test("마운트 전에 보낸 질문은 준비된 뒤 한 번만 보낸다", () => {
  const run = vi.fn();
  const done = vi.fn();
  const req: TactRequest = { action: "ask", nonce: 1, question: "q" };
  const { rerender } = renderHook(({ ready }) => useTactRequest(req, done, "ask", ready, false, run), { initialProps: { ready: false } });
  expect(run).not.toHaveBeenCalled();
  rerender({ ready: true });
  rerender({ ready: true });
  expect(run).toHaveBeenCalledTimes(1);
  expect(run).toHaveBeenCalledWith(req);
  expect(done).toHaveBeenCalledWith(1);
});

test("탭을 열고 요청을 남기며, 처리한 뒤의 요청은 더 큰 nonce다", () => {
  const openTab = vi.fn();
  const polish = vi.fn();
  const { result } = renderHook(() => useTactShortcuts(openTab, polish));
  act(() => result.current.runTact("enhance"));
  expect(openTab).toHaveBeenCalledWith("memo");
  const first = result.current.tactReq!;
  act(() => result.current.doneTact(first.nonce));
  expect(result.current.tactReq).toBeNull();
  act(() => result.current.runTact("ask", "질문"));
  expect(result.current.tactReq).toEqual({ action: "ask", nonce: first.nonce + 1, question: "질문" });
  act(() => result.current.runTact("polish"));
  expect(polish).toHaveBeenCalledTimes(1);
});
