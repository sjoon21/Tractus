import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { expect, test } from "vitest";
import { Tact } from "./tact";

test("멈춘 얼굴도 첫 그림에 몸과 눈이 있다 (SSR)", () => {
  const h = renderToStaticMarkup(createElement(Tact, { state: "idle", size: 36 }));
  expect(h).toContain('width="36"'); expect(h).toContain("var(--tact)"); expect(h).toContain("<path"); expect(h).toContain('aria-hidden="true"');
});
test("이름을 주면 그림으로 읽힌다", () => {
  const h = renderToStaticMarkup(createElement(Tact, { state: "error", size: 16, label: "택트" }));
  expect(h).toContain('role="img"'); expect(h).toContain('aria-label="택트"'); expect(h).toContain("var(--tact-muted)");
});
test("한 화면에 둘이 있어도 그라디언트·필터 id가 겹치지 않는다", () => {
  const h = renderToStaticMarkup(createElement("div", null, createElement(Tact, { state: "idle", size: 16 }), createElement(Tact, { state: "idle", size: 16 })));
  const ids = [...h.matchAll(/id="([^"]+)"/g)].map((m) => m[1]); expect(new Set(ids).size).toBe(ids.length);
});
