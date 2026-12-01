// 홈 자리의 큰 택트: 인사·사실 줄·뒤에서 도는 변환 줄 (docs/design/tact.md "홈 자리")
import { describe, expect, test } from "vitest";
import { greeting, homeFacts, homeWork, workLine } from "./home";

describe("홈 택트", () => {
  test("시간대 인사", () => {
    expect(greeting(8)).toBe("좋은 아침이에요");
    expect(greeting(13)).toBe("좋은 오후예요");
    expect(greeting(20)).toBe("좋은 저녁이에요");
    expect(greeting(2)).toBe("안녕하세요");
  });

  test("이번 주에 만든 노트와 오늘 일정만 세고, 0개는 말하지 않는다", () => {
    const now = new Date(2026, 11, 3, 10); // 수요일, 주는 11월 30일 월요일부터
    const notes = [{ created_at: "2026-11-30T09:00:00+09:00" }, { created_at: "2026-12-02T09:00:00+09:00" }, { created_at: "2026-11-29T23:00:00+09:00" }, { created_at: "2026-12-01T09:00:00+09:00", sample: true }];
    expect(homeFacts(notes, now, 2)).toBe("이번 주 노트 2개 · 오늘 일정 2개");
    expect(homeFacts(notes, now, 0)).toBe("이번 주 노트 2개");
    expect(homeFacts([], now, null)).toBe("");
  });

  test("변환 줄: 변환 전 노트만 여러 개면 n/total, 섞이면 남은 개수", () => {
    const idle = { transcribing: false, waiting: 0, converting: false, convProgress: null };
    expect(homeWork(idle)).toBeNull();
    const bulk = homeWork({ ...idle, converting: true, convProgress: { n: 1, total: 2 } })!;
    expect(workLine(bulk)).toBe("녹음 2개를 텍스트로 변환하는 중 · 1/2");
    expect(workLine(homeWork({ ...idle, transcribing: true, waiting: 1 })!)).toBe("녹음 2개를 텍스트로 변환하는 중");
    expect(homeWork({ transcribing: true, waiting: 0, converting: true, convProgress: { n: 2, total: 3 } })).toEqual({ count: 3, step: null });
  });
});
