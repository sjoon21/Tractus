import { useId, useState, type ReactNode } from "react";
import { Row, Section } from "@/components/ui/section";
import { Select } from "@/components/ui/select";
import { api, errDetail, errText, type LlmSettings } from "./api";
import { ConfirmDialog } from "./ConfirmDialog";
import { ErrorDetail } from "./ErrorDetail";
import { t } from "./i18n";
import { indexer } from "./indexer";
import {
  EMBED_CONFIRM,
  EMBED_LABEL,
  EMBED_NONE_INSTALLED,
  EMBED_NOT_INSTALLED,
  EMBED_NOTE,
  EMBED_OPTIONS,
  EMBED_SAVED,
  EMBED_SINGLE_NOTE,
  type EmbeddingChoice,
} from "./llmKey";

export function EmbeddingSection({ cfg, onChanged, actions, status }: { cfg: LlmSettings; onChanged: () => Promise<void>; actions?: ReactNode; status?: ReactNode }) {
  const id = useId();
  const [pending, setPending] = useState<EmbeddingChoice | null>(null);
  const [busy, setBusy] = useState(false);
  const [msg, setMsg] = useState<{ text: string; detail: string | null; ok?: boolean } | null>(null);

  const available = cfg.embedding_available.length > 0 ? cfg.embedding_available : (["kure"] as EmbeddingChoice[]);
  const installed = new Set(cfg.embedding_installed);
  const current: EmbeddingChoice = cfg.embedding_active ?? cfg.embedding_model;
  const canPick = available.length > 1;
  const noneInstalled = installed.size === 0;

  const apply = async (choice: EmbeddingChoice) => {
    setBusy(true);
    try {
      await api.embeddingModelSave(choice);
      indexer.touch();
      await onChanged();
      setMsg({ text: EMBED_SAVED[choice], detail: null, ok: true });
    } catch (e) {
      setMsg({ text: errText(e), detail: errDetail(e) });
    } finally {
      setPending(null);
      setBusy(false);
    }
  };

  const onSelect = (next: EmbeddingChoice) => {
    if (next === current) return;
    if (cfg.embedding_active && installed.has(next)) {
      setPending(next);
    } else {
      void apply(next);
    }
  };

  const hint = noneInstalled ? EMBED_NONE_INSTALLED : canPick ? EMBED_NOTE : EMBED_SINGLE_NOTE;

  return (
    <>
      <Section title={t("스마트 검색")} actions={actions}>
        <Row
          label={EMBED_LABEL}
          htmlFor={canPick ? id : undefined}
          hint={hint}
          control={
            canPick ? (
              <Select id={id} value={current} disabled={busy} onChange={(e) => onSelect(e.target.value as EmbeddingChoice)}>
                {available.map((choice) => {
                  const has = installed.has(choice);
                  return (
                    <option key={choice} value={choice} disabled={!has && choice !== current}>
                      {has ? EMBED_OPTIONS[choice] : `${EMBED_OPTIONS[choice]} (${EMBED_NOT_INSTALLED})`}
                    </option>
                  );
                })}
              </Select>
            ) : (
              <span className="text-xs text-muted-foreground">{EMBED_OPTIONS[available[0]]}</span>
            )
          }
        />
        {msg && (
          <div className="px-4 py-2.5 text-xs leading-relaxed text-muted-foreground" role="status">
            {msg.text}
            <ErrorDetail detail={msg.detail} />
          </div>
        )}
        {status}
      </Section>
      {pending && (
        <ConfirmDialog
          title={EMBED_CONFIRM.title}
          body={EMBED_CONFIRM.body}
          cancelLabel={EMBED_CONFIRM.cancel}
          confirmLabel={EMBED_CONFIRM.confirm}
          busy={busy}
          onCancel={() => setPending(null)}
          onConfirm={() => void apply(pending)}
        />
      )}
    </>
  );
}
