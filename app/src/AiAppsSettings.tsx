import { useEffect, useState } from "react";
import { Button } from "@/components/ui/button";
import { Row, Section } from "@/components/ui/section";
import { Switch } from "@/components/ui/switch";
import { cn } from "@/components/ui/utils";
import { OK_TEXT } from "@/components/settings/tone";
import { api, errDetail, errText, type AiAppLink } from "./api";
import { ConfirmDialog } from "./ConfirmDialog";
import { ErrorDetail } from "./ErrorDetail";
import { t } from "./i18n";
import { isWindows } from "./platform";

export const AI_APPS_SECTION = t("AI 앱에서 연결");

const NAME: Record<AiAppLink["id"], string> = { "claude-code": "Claude Code", codex: "Codex", "claude-desktop": "Claude" };
const RESTART: Record<AiAppLink["id"], string> = {
  "claude-code": t("연결했습니다. Claude Code를 새로 시작하면 노트를 찾을 수 있습니다."),
  codex: t("연결했습니다. Codex를 새로 시작하면 노트를 찾을 수 있습니다."),
  "claude-desktop": t("연결했습니다. Claude를 완전히 종료한 뒤 다시 여세요."),
};

export function stateHint(a: AiAppLink): string | undefined {
  switch (a.state) {
    case "missing":
      return t("설치되어 있지 않습니다");
    case "other":
      return t("다른 위치의 Tractus에 연결되어 있습니다");
    case "plugin":
      return t("플러그인으로 연결되어 있습니다");
    default:
      return undefined;
  }
}

type Msg = { text: string; detail: string | null };

export function AiAppsSection({ liveOn, initialLive }: { liveOn: boolean; initialLive: boolean }) {
  const [apps, setApps] = useState<AiAppLink[]>([]);
  const [asking, setAsking] = useState<AiAppLink | null>(null);
  const [live, setLive] = useState(initialLive);
  const [busy, setBusy] = useState(false);
  const [msg, setMsg] = useState<Msg | null>(null);
  const fail = (e: unknown) => setMsg({ text: errText(e), detail: errDetail(e) });
  useEffect(() => void api.aiApps().then(setApps, fail), []);

  const set = async (a: AiAppLink, connect: boolean) => {
    setBusy(true);
    try {
      const next = await api.aiAppSet(a.id, connect);
      setApps((all) => all.map((x) => (x.id === next.id ? next : x)));
      setMsg({ text: connect ? RESTART[a.id] : t("연결을 해제했습니다."), detail: null });
    } catch (e) {
      fail(e);
    } finally {
      setBusy(false);
      setAsking(null);
    }
  };
  const shareLive = async (on: boolean) => {
    try {
      await api.setMcpLive(on);
      setLive(on);
    } catch (e) {
      fail(e);
    }
  };

  return (
    <Section title={AI_APPS_SECTION} description={t("연결한 AI 앱이 노트를 찾아 읽고 요약을 저장할 수 있습니다. 읽은 내용은 그 앱의 AI로 전송됩니다.")}>
      {apps.map((a) => (
        <Row
          key={a.id}
          label={NAME[a.id]}
          hint={stateHint(a)}
          control={
            a.state === "on" ? (
              <>
                <span className={cn("text-xs", OK_TEXT)}>{t("연결됨")}</span>
                <Button variant="ghost" size="sm" disabled={busy} aria-label={t("{name} 연결 해제", { name: NAME[a.id] })} onClick={() => void set(a, false)}>
                  {t("연결 해제")}
                </Button>
              </>
            ) : a.state === "off" || a.state === "other" ? (
              <Button variant="outline" size="sm" disabled={busy} aria-label={t("{name} 연결", { name: NAME[a.id] })} onClick={() => setAsking(a)}>
                {a.state === "other" ? t("이 앱으로 바꾸기") : t("연결")}
              </Button>
            ) : null
          }
        />
      ))}
      {!isWindows() && (
        <Row
          label={t("녹음 중 대화도 읽기")}
          hint={liveOn ? t("다음 녹음부터 실시간으로 변환된 대화를 연결한 AI 앱이 읽을 수 있습니다.") : t("녹음 중 실시간 텍스트 변환을 켜야 쓸 수 있습니다.")}
          htmlFor="mcp-live"
          control={<Switch id="mcp-live" checked={live} disabled={!liveOn && !live} onChange={(e) => void shareLive(e.target.checked)} />}
        />
      )}
      {msg && (
        <div className="px-4 py-2.5 text-xs leading-relaxed text-muted-foreground" role="status">
          {msg.text}
          <ErrorDetail detail={msg.detail} />
        </div>
      )}
      {asking && (
        <ConfirmDialog
          safe
          title={t("{name}에 연결할까요?", { name: NAME[asking.id] })}
          body={
            asking.current
              ? t("{file}의 Tractus 연결을 이 앱으로 바꿉니다. 지금 연결: {current}", { file: asking.file, current: asking.current })
              : t("{file}에 Tractus를 추가합니다. 다른 설정은 바꾸지 않습니다.", { file: asking.file })
          }
          cancelLabel={t("취소")}
          confirmLabel={asking.current ? t("바꾸기") : t("연결")}
          busy={busy}
          onCancel={() => setAsking(null)}
          onConfirm={() => void set(asking, true)}
        />
      )}
    </Section>
  );
}
