// @vitest-environment jsdom
// AI 공급자 선택: 한 화면(요약 탭)에서 고르면 같은 기능을 쓰는 다른 화면(스마트 교정)도 따라간다.
import { act, cleanup, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";

const api = vi.hoisted(() => ({ llmSettings: vi.fn() }));
vi.mock("./api", () => ({ api }));

import { useLlmServices } from "./LlmServicePicker";

beforeEach(() => {
  localStorage.clear();
  api.llmSettings.mockResolvedValue({
    registered: ["upstage", "gemini", "custom"],
    default: "upstage",
    provider_fixed: false,
    profiles: { custom: { base_url: "http://127.0.0.1:8317/v1", model: "claude" } },
  });
});
afterEach(cleanup);

test("한 곳에서 고른 공급자를 다른 인스턴스도 따른다", async () => {
  const summary = renderHook(() => useLlmServices("summary"));
  const polish = renderHook(() => useLlmServices("summary"));
  const ask = renderHook(() => useLlmServices("ask"));
  await act(async () => {});
  expect(polish.result.current.provider).toBe("upstage");
  expect(polish.result.current.providerLabel).toBe("Upstage");
  act(() => summary.result.current.choose("gemini"));
  expect(polish.result.current.provider).toBe("gemini");
  expect(polish.result.current.providerLabel).toBe("Gemini");
  expect(ask.result.current.provider).toBe("upstage"); // 질문은 따로 기억한다
  act(() => summary.result.current.choose("custom"));
  expect(polish.result.current.providerLabel).toBe("직접 입력 · 127.0.0.1:8317");
  expect(polish.result.current.baseUrls.custom).toBe("http://127.0.0.1:8317/v1");
});

test("등록된 공급자가 없으면 providerLabel은 null이다", async () => {
  api.llmSettings.mockResolvedValue({ registered: [], default: "upstage", provider_fixed: false, profiles: {} });
  const s = renderHook(() => useLlmServices("summary"));
  await act(async () => {});
  expect(s.result.current.providerLabel).toBeNull();
});

test("환경이 공급자를 정하면 목록은 비어도 쓸 수 있다고 알린다", async () => {
  api.llmSettings.mockResolvedValue({ registered: ["upstage"], default: "upstage", provider_fixed: true, profiles: {} });
  const s = renderHook(() => useLlmServices("summary"));
  await act(async () => {});
  expect(s.result.current).toMatchObject({ registered: [], fixed: true, provider: null, providerLabel: null, baseUrls: {} });
});
