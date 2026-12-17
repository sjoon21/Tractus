import { useState } from "react";
import { Button } from "@/components/ui/button";
import { ProviderLogo } from "@/components/ui/provider-logo";
import { Row } from "@/components/ui/section";
import { api } from "./api";
import { ConfirmDialog } from "./ConfirmDialog";
import { t } from "./i18n";

export function ChatGptAccount({ signedIn, email, onSignedIn, onSignedOut, onError }: { signedIn: boolean; email: string; onSignedIn: () => Promise<void>; onSignedOut: (revoked: boolean) => Promise<void>; onError: (e: unknown) => void }) {
  const [waiting, setWaiting] = useState(false);
  const [busy, setBusy] = useState(false);
  const [welcome, setWelcome] = useState(false);

  const signIn = async () => {
    setWaiting(true);
    try {
      const first = await api.chatgptLogin();
      if (first === null) return;
      setWelcome(first);
      await onSignedIn();
    } catch (e) {
      onError(e);
    } finally {
      setWaiting(false);
    }
  };
  const signOut = async () => {
    setBusy(true);
    try {
      await onSignedOut(await api.chatgptLogout());
    } catch (e) {
      onError(e);
    } finally {
      setBusy(false);
    }
  };
  const manage = () => void api.chatgptUsageOpen().catch(onError);

  return (
    <>
      <Row
        label={t("ChatGPT 계정")}
        hint={signedIn ? email || t("로그인됨") : waiting ? t("브라우저에서 ChatGPT 로그인을 마치세요.") : undefined}
        control={
          signedIn ? (
            <>
              <Button variant="outline" size="sm" onClick={manage}>
                {t("사용량 관리")}
              </Button>
              <Button variant="ghost" size="sm" disabled={busy} onClick={() => void signOut()}>
                {t("로그아웃")}
              </Button>
            </>
          ) : waiting ? (
            <Button variant="outline" size="sm" onClick={() => void api.signinCancel()}>
              {t("로그인 취소")}
            </Button>
          ) : (
            <Button size="sm" onClick={() => void signIn()}>
              <ProviderLogo provider="chatgpt" />
              {t("ChatGPT로 계속하기")}
            </Button>
          )
        }
      />
      {welcome && (
        <ConfirmDialog
          safe
          title={t("ChatGPT 요금제를 사용합니다")}
          body={t("Tractus의 요약과 질문이 ChatGPT 요금제의 사용량을 씁니다. 사용량과 한도는 ChatGPT 설정에서 관리할 수 있습니다.")}
          cancelLabel={t("사용량 관리")}
          confirmLabel={t("알겠습니다")}
          busy={false}
          onCancel={() => {
            setWelcome(false);
            manage();
          }}
          onConfirm={() => setWelcome(false)}
        />
      )}
    </>
  );
}
