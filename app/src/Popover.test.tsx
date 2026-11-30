// @vitest-environment jsdom
// 단추 옆 작은 창: 세로 Dock에서는 단추 왼쪽에 열고, 대화 상자는 창 밖으로 나가는 Tab에서만 닫는다.
import { cleanup, fireEvent, render } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { Popover } from "./Popover";

afterEach(cleanup);

function anchorAt(left: number, top: number) {
  const a = document.createElement("button");
  a.getBoundingClientRect = () => ({ left, top, right: left + 40, bottom: top + 40, width: 40, height: 40, x: left, y: top, toJSON: () => ({}) });
  document.body.append(a);
  return a;
}

test("side=left면 단추 왼쪽, 단추 위 끝에 맞춘다", () => {
  Object.defineProperty(HTMLElement.prototype, "offsetWidth", { configurable: true, get: () => 200 });
  const { getByRole } = render(
    <Popover anchor={anchorAt(900, 300)} label="x" side="left" onClose={() => {}}>
      {() => <span />}
    </Popover>,
  );
  const box = getByRole("menu");
  expect(box.style.left).toBe("696px");
  expect(box.style.top).toBe("300px");
});

test("대화 상자는 안에서 옮기는 Tab으로 닫지 않고 마지막 칸에서 닫는다", () => {
  const onClose = vi.fn();
  const { getByLabelText } = render(
    <Popover anchor={anchorAt(10, 10)} label="d" role="dialog" onClose={onClose}>
      {() => (
        <>
          <textarea aria-label="q" />
          <button type="button">last</button>
        </>
      )}
    </Popover>,
  );
  getByLabelText("q").focus();
  fireEvent.keyDown(document, { key: "Tab" });
  expect(onClose).not.toHaveBeenCalled();
  (document.querySelector("[role=dialog] button") as HTMLElement).focus();
  fireEvent.keyDown(document, { key: "Tab" });
  expect(onClose).toHaveBeenCalledTimes(1);
});
