// @vitest-environment jsdom
import { act, cleanup, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import type { JobEvent } from "./lib";
import { OPEN_SETTINGS } from "./llmKey";

const tauri = vi.hoisted(() => ({
  invoke: vi.fn(),
  emitJob: null as ((ev: { payload: JobEvent }) => void) | null,
}));

vi.mock("@tauri-apps/api/core", () => ({ invoke: tauri.invoke }));
vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn((event: string, cb: (ev: { payload: JobEvent }) => void) => {
    if (event === "job") tauri.emitJob = cb;
    return Promise.resolve(() => {
      if (tauri.emitJob === cb) tauri.emitJob = null;
    });
  }),
}));

import { usePolish } from "./PolishControls";

beforeEach(() => {
  localStorage.clear();
  tauri.emitJob = null;
  tauri.invoke.mockReset();
  tauri.invoke.mockImplementation(async (cmd: string) => {
    if (cmd === "llm_settings") {
      return {
        registered: ["custom"],
        default: "custom",
        provider_fixed: false,
        profiles: { custom: { base_url: "http://127.0.0.1:8317/v1", model: "claude" } },
      };
    }
    return null;
  });
});

afterEach(cleanup);

test("usePolish attaches provider attribution and 설정 열기 action on llm_auth, but omits action on llm_busy", async () => {
  const notify = vi.fn();
  const { result } = renderHook(() => usePolish("n1", notify, async () => {}));
  await act(async () => {});

  await act(async () => {
    await result.current.start(async () => true);
  });

  const jobId = tauri.invoke.mock.calls.find(([cmd]) => cmd === "polish_start")?.[1]?.job as string;
  expect(jobId).toBeTruthy();

  act(() => {
    tauri.emitJob?.({
      payload: {
        job: jobId,
        event: "error",
        code: "llm_auth",
        message: "127.0.0.1:8317 HTTP 503: no auth available",
      },
    });
    tauri.emitJob?.({
      payload: { job: jobId, event: "exit", code: 1, stderr: "" },
    });
  });

  expect(notify).toHaveBeenCalledTimes(1);
  const authToast = notify.mock.calls[0][0];
  expect(authToast.error).toBe(true);
  expect(authToast.text).toContain("(AI 공급자: 직접 입력 · 127.0.0.1:8317)");
  expect(authToast.action?.label).toBe("설정 열기");

  const onSettings = vi.fn();
  window.addEventListener(OPEN_SETTINGS, onSettings);
  authToast.action.run();
  window.removeEventListener(OPEN_SETTINGS, onSettings);
  expect(onSettings).toHaveBeenCalledTimes(1);

  await act(async () => {
    await result.current.start(async () => true);
  });
  const jobId2 = tauri.invoke.mock.calls.filter(([cmd]) => cmd === "polish_start").at(-1)?.[1]?.job as string;

  act(() => {
    tauri.emitJob?.({
      payload: {
        job: jobId2,
        event: "error",
        code: "llm_busy",
        message: "127.0.0.1:8317 HTTP 503: overloaded",
      },
    });
    tauri.emitJob?.({
      payload: { job: jobId2, event: "exit", code: 1, stderr: "" },
    });
  });

  expect(notify).toHaveBeenCalledTimes(2);
  const busyToast = notify.mock.calls[1][0];
  expect(busyToast.text).toContain("(AI 공급자: 직접 입력 · 127.0.0.1:8317)");
  expect(busyToast.action).toBeUndefined();
});
