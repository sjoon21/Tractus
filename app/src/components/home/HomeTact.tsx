// 홈 자리의 큰 택트 (docs/design/tact.md "홈 자리", WORDS.md §4.35): 인사와 이 기기가 아는 사실, 뒤에서 도는 변환의 진행, ⌘J 입구.
// 액체 택트(tact-liquid.tsx: 몸은 WebGL2, 안 되면 SVG)가 포인터를 따라보고 누르면 통 튄다. '동작 줄이기'에서는 멈춘 얼굴과 글만 보인다
import { useEffect, useState } from "react";
import type { MeetingInfo } from "../../api";
import { CoachMark } from "../../CoachMark";
import { t } from "../../i18n";
import { greeting, HOME_ASK, HOME_DONE, homeFacts, workLine, type HomeWork } from "../../tact/home";
import { Button } from "@/components/ui/button";
import { Kbd } from "@/components/ui/kbd";
import { TactLiquid } from "@/components/ui/tact-liquid";

/** small: 시작하기 목록이 보이는 동안 96px. 아니면 창 폭 900·1280·1600에서 128·160·192px */
export function HomeTact({ notes, eventsToday, small, work, doneId, onOpen, onAsk, tipReady, paused }: { notes: readonly MeetingInfo[]; eventsToday: number | null; small: boolean; work: HomeWork | null; doneId: string | null; onOpen: (id: string) => void; onAsk: () => void; tipReady: boolean; paused?: boolean }) {
  // 끝난 얼굴은 2초 동안만, 그 뒤에는 쉬는 얼굴 (글과 단추는 열 때까지 남는다)
  const [cheer, setCheer] = useState(false);
  useEffect(() => {
    if (!doneId) return setCheer(false);
    setCheer(true);
    const id = setTimeout(() => setCheer(false), 2000);
    return () => clearTimeout(id);
  }, [doneId]);
  const facts = homeFacts(notes, new Date(), eventsToday);
  return (
    <section aria-label={t("택트")} className="flex flex-col items-center gap-3 text-center">
      <div data-tip="ask">
        <TactLiquid state={work ? "writing" : cheer ? "done" : "idle"} size={small ? 96 : 192} animate={!paused} follow className={small ? "size-24" : "size-32 min-[1280px]:size-40 min-[1600px]:size-48"} />
      </div>
      <div role="status" className="flex min-h-11 flex-col items-center justify-center gap-1">
        {work ? (
          <p className="m-0 text-[15px] font-medium tabular-nums">{workLine(work)}</p>
        ) : doneId ? (
          <p className="m-0 flex items-center gap-2 text-[15px] font-medium">
            {HOME_DONE}
            <Button variant="outline" size="sm" onClick={() => onOpen(doneId)}>
              {t("열기")}
            </Button>
          </p>
        ) : (
          <>
            <p className="m-0 text-[15px] font-semibold">{greeting(new Date().getHours())}</p>
            {facts && <p className="m-0 text-xs text-subtle-foreground tabular-nums">{facts}</p>}
          </>
        )}
      </div>
      <Button variant="outline" size="sm" className="text-muted-foreground" onClick={onAsk}>
        {HOME_ASK}
        <Kbd>⌘J</Kbd>
      </Button>
      <CoachMark id="ask" ready={tipReady} />
    </section>
  );
}
