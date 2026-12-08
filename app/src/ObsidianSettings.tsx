// 설정의 Obsidian 섹션: 볼트, 오디오 함께 보내기, 자동으로 보내기. 저장 단추 없이 바로 저장한다 (set_obsidian)
import { useState } from "react";
import { api, errText, type Settings } from "./api";
import { Button } from "@/components/ui/button";
import { Row, Section } from "@/components/ui/section";
import { Switch } from "@/components/ui/switch";
import { ObsidianLogo } from "@/components/ui/obsidian-logo";
import { AUDIO_HINT, AUDIO_LABEL, AUTO_HINT, AUTO_LABEL, OBSIDIAN_SECTION, pickVault, VAULT_HINT, VAULT_LABEL, VAULT_NONE, VAULT_PICK } from "./obsidian";

export function ObsidianSection({ initial }: { initial: Settings }) {
  const [vault, setVault] = useState(initial.obsidian_vault ?? "");
  const [audio, setAudio] = useState(!!initial.obsidian_audio);
  const [auto, setAuto] = useState(!!initial.obsidian_auto);
  const [err, setErr] = useState<string | null>(null);
  const run = async (f: () => Promise<void>) => {
    try {
      await f();
      setErr(null);
    } catch (e) {
      setErr(errText(e));
    }
  };
  // 값은 이벤트 때 읽어 둔다: await 뒤에는 React가 제어 입력의 checked를 이전 값으로 되돌려 놓았다
  const save = (nextAudio: boolean, nextAuto: boolean) =>
    void run(async () => {
      await api.setObsidian(vault, nextAudio, nextAuto);
      setAudio(nextAudio);
      setAuto(nextAuto);
    });
  return (
    <Section title={OBSIDIAN_SECTION} icon={<ObsidianLogo />}>
      <Row
        label={VAULT_LABEL}
        hint={VAULT_HINT}
        control={
          <Button variant="outline" size="sm" onClick={() => void run(async () => setVault((await pickVault(audio, auto)) ?? vault))}>
            {VAULT_PICK}
          </Button>
        }
        below={
          <>
            <p className="m-0 truncate font-mono text-xs text-muted-foreground" title={vault || undefined}>
              {vault || VAULT_NONE}
            </p>
            {err && (
              <p className="m-0 mt-1 text-xs text-destructive" role="alert">
                {err}
              </p>
            )}
          </>
        }
      />
      <Row
        label={AUDIO_LABEL}
        hint={AUDIO_HINT}
        htmlFor="obsidian-audio"
        control={<Switch id="obsidian-audio" checked={audio} onChange={(e) => save(e.target.checked, auto)} />}
      />
      <Row
        label={AUTO_LABEL}
        hint={AUTO_HINT}
        htmlFor="obsidian-auto"
        control={<Switch id="obsidian-auto" checked={auto} disabled={!vault} onChange={(e) => save(audio, e.target.checked)} />}
      />
    </Section>
  );
}
