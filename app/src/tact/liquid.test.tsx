// @vitest-environment jsdom
// 액체 택트: WebGL2를 만들지 못하면(jsdom처럼) 캔버스를 치우고 SVG 재질로 몸과 눈을 그린다
import { render } from "@testing-library/react";
import { expect, test, vi } from "vitest";
import { TactLiquid } from "@/components/ui/tact-liquid";

test("WebGL2가 없으면 SVG로 몸과 눈을 그린다", () => {
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(null);
  // jsdom에는 없는 브라우저 API
  vi.stubGlobal("matchMedia", () => ({ matches: false, addEventListener() {}, removeEventListener() {} }));
  vi.stubGlobal("IntersectionObserver", class { observe() {} disconnect() {} });
  const { container } = render(<TactLiquid state="idle" size={192} animate={false} />);
  expect(container.querySelector("canvas")).toBeNull();
  expect(container.querySelector("svg path")).not.toBeNull();
  expect(container.innerHTML).toContain("var(--tact-eye)");
});
