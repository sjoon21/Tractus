import { useEffect, useState } from "react";
import type { MeetingInfo } from "../../api";
import { CoachMark } from "../../CoachMark";
import { t } from "../../i18n";
import { greeting, HOME_ASK, HOME_DONE, homeFacts, workLine, type HomeWork } from "../../tact/home";
import { Button } from "@/components/ui/button";
import { Kbd } from "@/components/ui/kbd";
import { TactLiquid } from "@/components/ui/tact-liquid";

export function HomeTact({ notes, eventsToday, small, work, doneId, onOpen, onAsk, tipReady, paused }: { notes: readonly MeetingInfo[]; eventsToday: number | null; small: boolean; work: HomeWork | null; doneId: string | null; onOpen: (id: string) => void; onAsk: () => void; tipReady: boolean; paused?: boolean }) {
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
