// @vitest-environment jsdom
// AI 공급자 선택: 한 화면(요약 탭)에서 고르면 같은 기능을 쓰는 다른 화면(스마트 교정)도 따라간다.
import { act, cleanup, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";

const api = vi.hoisted(() => ({ llmSettings: vi.fn() }));
vi.mock("./api", () => ({ api }));

import { useLlmServices } from "./LlmServicePicker";

beforeEach(() => {
  localStorage.clear();
  api.llmSettings.mockResolvedValue({ registered: ["upstage", "gemini"], default: "upstage", provider_fixed: false, profiles: {} });
});
afterEach(cleanup);

test("한 곳에서 고른 공급자를 다른 인스턴스도 따른다", async () => {
  const summary = renderHook(() => useLlmServices("summary"));
  const polish = renderHook(() => useLlmServices("summary"));
  const ask = renderHook(() => useLlmServices("ask"));
  await act(async () => {});
  expect(polish.result.current.provider).toBe("upstage");
  act(() => summary.result.current.choose("gemini"));
  expect(polish.result.current.provider).toBe("gemini");
  expect(ask.result.current.provider).toBe("upstage"); // 질문은 따로 기억한다
});
