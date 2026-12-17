import { AlertTriangle, CheckCircle2, FolderOpen } from "lucide-react";
import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import { OK_BADGE, OK_TEXT, WARN_TEXT } from "@/components/settings/tone";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { PageBody, PageHeader } from "@/components/ui/page";
import { Progress } from "@/components/ui/progress";
import { Row, Section } from "@/components/ui/section";
import { checkClass } from "@/components/ui/switch";
import { cn } from "@/components/ui/utils";
import { api, errDetail, errText } from "./api";
import { ConfirmDialog } from "./ConfirmDialog";
import { ErrorDetail } from "./ErrorDetail";
import { t } from "./i18n";
import { warningText } from "./lib";
import {
  capChip,
  engineLayout,
  diskShort,
  downloadErrorView,
  DOWNLOAD_DONE,
  DOWNLOAD_STOPPED,
  fmtBytes,
  installedSummary,
  installLabel,
  engineSummary,
  engineAdded,
  engineChosen,
  engineInUse,
  ENGINE_ADD,
  ENGINE_ADD_HINT,
  ENGINE_ADD_PLACEHOLDER,
  ENGINE_ADD_TITLE,
  ENGINE_AUTO_CHOSEN,
  ENGINE_AUTO_NOTE,
  ENGINE_AUTO_OPTION,
  ENGINE_IN_USE,
  ENGINE_NONE_INSTALLED,
  ENGINE_PICK_HINT,
  ENGINE_PICK_TITLE,
  engineAutoOption,
  engineDownloading,
  engineNowUsing,
  OTHER_MODELS_TITLE,
  validRepo,
  levelLabel,
  moveDialog,
  moveDone,
  movable,
  pruneDialog,
  pruneDone,
  pruneLabel,
  unregisteredSummary,
  modelDetailRows,
  modelSubtitle,
  MODEL_DETAIL_LABEL,
  MODEL_FULL_REVISION_LABEL,
  type DetailRow,
  overallFraction,
  planOf,
  planSize,
  memoryWarned,
  MEMORY_WARN_WINDOWS,
  presetIds,
  visiblePresets,
  progressLine,
  removeDialog,
  STATE_LABEL,
  toInstall,
  corruptIn,
  type DownloadState,
  type ModelRow,
  type ModelsList,
  type PlanItem,
} from "./models";
import { cancelDownload, startDownload, useDownload } from "./modelsJob";
import { patchSettings, pickPath } from "./pathFix";
import { MODELS_LABEL } from "./caps";
import { isWindows } from "./platform";
import { useCapabilities } from "./useCapabilities";

const LIST_FAILED = t("모델 목록을 읽지 못했습니다");
const EXTERNAL_POLL_MS = 4000;
const EXTERNAL_NOTICE = t("다른 곳(터미널 등)에서 모델을 받는 중입니다. 끝나면 이 화면이 새로 고쳐집니다.");

export function useModelsList() {
  const [list, setList] = useState<ModelsList | null>(null);
  const [error, setError] = useState<{ text: string; detail: string | null } | null>(null);
  const dl = useDownload();
  const load = useCallback(
    () =>
      api.modelsList().then(
        (l) => {
          setList(l);
          setError(null);
        },
        (e) => setError({ text: errText(e) || LIST_FAILED, detail: errDetail(e) }),
      ),
    [],
  );
  useEffect(() => void load(), [load]);
  const was = useRef(dl.running);
  useEffect(() => {
    if (was.current && !dl.running) void load();
    was.current = dl.running;
  }, [dl.running, load]);
  const external = !!list?.download_active && !dl.running;
  useEffect(() => {
    if (!external) return;
    const timer = setTimeout(() => void load(), EXTERNAL_POLL_MS);
    return () => clearTimeout(timer);
  }, [external, list, load]);
  return { list, error, load, dl, external };
}

async function startPreset(plan: PlanItem[], models: ModelRow[]): Promise<void> {
  try {
    for (const id of corruptIn(plan.map((p) => p.id), models)) await api.modelsRemove(id);
  } catch {
  }
  await startDownload(plan);
}

export function PresetButtons({ list, dl }: { list: ModelsList; dl: DownloadState }) {
  const busy = dl.running || list.download_active;
  const { report } = useCapabilities();
  const track = report?.doctor?.recommended_track;
  const free = list.disk_free_bytes;
  const { presets, main: mainId } = visiblePresets(list.models, track);
  const memWarn = memoryWarned(report?.doctor?.system.standard_recommended, isWindows());
  return (
    <div className={cn("grid gap-2", presets.length > 1 && "sm:grid-cols-3")} role="group" aria-label={t("모델 구성")}>
      {presets.map((p) => {
        const plan = planOf(toInstall(presetIds(p.id, list.models, track), list.models), list.models);
        const short = diskShort(plan, free);
        const done = plan.length === 0;
        const main = p.id === mainId;
        return (
          <div key={p.id} className="flex flex-col items-start gap-2 rounded-lg border border-border bg-card p-3">
            <Button variant={main ? "default" : "outline"} size="sm" disabled={busy || done || !!short} onClick={() => void startPreset(plan, list.models)}>
              {p.label}
              <span className={cn("text-[11px] font-normal tabular-nums", main ? "opacity-70" : "text-muted-foreground")}>{done ? t("설치됨") : t("약 {size}", { size: fmtBytes(planSize(plan)) })}</span>
            </Button>
            <p className={cn("m-0 text-xs leading-relaxed", short ? WARN_TEXT : "text-muted-foreground")}>{short ?? p.note}</p>
            {memWarn && !short && <p className={cn("m-0 text-xs leading-relaxed", WARN_TEXT)}>{MEMORY_WARN_WINDOWS}</p>}
          </div>
        );
      })}
    </div>
  );
}

export function DownloadPanel({ dl }: { dl: DownloadState }) {
  const frac = overallFraction(dl);
  const err = dl.error ? downloadErrorView(dl.error) : null;
  const idle = !dl.running && !dl.completed && !dl.stopped && !err && dl.warnings.length === 0;
  if (idle) return null;
  return (
    <div className="flex flex-col gap-2 rounded-lg border border-border bg-card px-4 py-3 text-xs" aria-live="polite">
      {dl.running && (
        <div className="flex items-center gap-4">
          <div className="flex min-w-0 flex-1 flex-col gap-1.5">
            <p className="m-0 flex justify-between gap-3 text-[13px] tabular-nums">
              <span className="min-w-0 truncate">{progressLine(dl)}</span>
              {frac !== null && <span className="text-muted-foreground">{Math.round(frac * 100)}%</span>}
            </p>
            <div role="progressbar" aria-label={t("모델 받기 진행률")} aria-valuemin={0} aria-valuemax={100} aria-valuenow={frac === null ? undefined : Math.round(frac * 100)}>
              <Progress value={frac} />
            </div>
            {dl.file && <p className="m-0 truncate text-muted-foreground tabular-nums">{dl.file}</p>}
          </div>
          <Button variant="outline" size="sm" disabled={dl.cancelling} onClick={cancelDownload}>
            {t("멈추기")}
          </Button>
        </div>
      )}
      {!dl.running && dl.completed && (
        <p className={cn("m-0 flex items-center gap-1.5 text-[13px]", OK_TEXT)}>
          <CheckCircle2 className="size-4" aria-hidden />
          {DOWNLOAD_DONE}
        </p>
      )}
      {!dl.running && dl.stopped && <p className="m-0 text-muted-foreground">{DOWNLOAD_STOPPED}</p>}
      {dl.warnings.map((w, i) => (
        <p key={`${w.code}${i}`} className={cn("m-0", WARN_TEXT)} role="status">
          {warningText(w)}
        </p>
      ))}
      {err && (
        <div className="text-destructive" role="alert">
          {err.text}
          <ErrorDetail detail={err.detail} />
        </div>
      )}
    </div>
  );
}

function ModelSubtitle({ m }: { m: ModelRow }) {
  const subtitle = modelSubtitle(m);
  return subtitle ? <span className="block text-xs text-subtle-foreground">{subtitle}</span> : null;
}

function ModelDetails({ m, rows }: { m: ModelRow; rows: DetailRow[] }) {
  return (
    <details className="mt-2">
      <summary aria-label={t("{name} 자세히", { name: m.name })} className="w-fit cursor-pointer text-xs text-muted-foreground hover:text-foreground">
        {MODEL_DETAIL_LABEL}
      </summary>
      <dl className="m-0 mt-2 grid grid-cols-[auto_1fr] gap-x-4 gap-y-1 rounded-md bg-secondary px-3 py-2 text-xs">
        {rows.map((r) => (
          <div key={r.label} className="contents">
            <dt className="text-muted-foreground">{r.label}</dt>
            <dd className="m-0 min-w-0 break-words" title={r.title}>
              {r.value}
              {r.title && <span className="sr-only">{` (${MODEL_FULL_REVISION_LABEL} ${r.title})`}</span>}
            </dd>
          </div>
        ))}
      </dl>
    </details>
  );
}

function EngineChoice({ id, checked, busy, title, note, meta, badge, label, actions, details, onPick }: { id: string; checked: boolean; busy: boolean; title: string; note: string; meta?: string | null; badge?: ReactNode; label?: string; actions?: ReactNode; details?: ReactNode; onPick: () => void }) {
  return (
    <div className={cn("px-4 py-3", checked && "bg-secondary/60")}>
      <div className="flex items-start gap-3">
        <input type="radio" id={id} name="asr-engine" className={cn(checkClass, "mt-[3px]")} checked={checked} disabled={busy} aria-label={label ?? title} onChange={onPick} />
        <label htmlFor={id} className="min-w-0 flex-1 cursor-pointer">
          <span className="flex flex-wrap items-center gap-1.5">
            <span className="text-[13px] font-medium">{title}</span>
            {meta && <span className="text-xs text-subtle-foreground">· {meta}</span>}
            {badge}
          </span>
          <span className="mt-0.5 block text-xs leading-relaxed text-muted-foreground">{note}</span>
        </label>
        {actions}
      </div>
      {details && <div className="ml-7">{details}</div>}
    </div>
  );
}

const STATE_TONE: Record<ModelRow["state"], string> = { installed: OK_BADGE, missing: "", partial: "bg-memo-wash text-memo", corrupt: "bg-rec-wash text-rec-ink" };

const engineName = (m: Pick<ModelRow, "model_name" | "name">) => m.model_name || m.name;

const needsHelperNote = (m: ModelRow, helperFound: boolean | undefined) => m.id === "fluid" && helperFound === false;

export function ModelsView({ onBack }: { onBack: () => void }) {
  const { list, error, load, dl, external } = useModelsList();
  const busy = dl.running || external;
  const caps = useCapabilities();
  const [asking, setAsking] = useState<ModelRow | null>(null);
  const [removing, setRemoving] = useState(false);
  const [folderAsk, setFolderAsk] = useState<{ kind: "move"; dest: string } | { kind: "prune" } | null>(null);
  const [folderBusy, setFolderBusy] = useState(false);
  const [msg, setMsg] = useState<{ text: string; detail: string | null; error?: boolean } | null>(null);
  const helperFound = caps.report?.doctor?.tools.diar_helper.found;
  const [asrEngine, setAsrEngine] = useState<string | null>(null);
  useEffect(() => void api.getSettings().then((st) => setAsrEngine(st.asr_engine || null), () => setAsrEngine(null)), []);
  const [repo, setRepo] = useState("");
  const [adding, setAdding] = useState(false);
  const inUse = list ? engineInUse(list.models, asrEngine, caps.report?.doctor?.recommended_track) : null;
  const { engines, picker, tableRows } = engineLayout(list?.models ?? []);
  const autoEngine = list ? list.models.find((m) => m.id === engineInUse(list.models, null, caps.report?.doctor?.recommended_track)) : undefined;
  const pickValue = asrEngine && engines.some((m) => m.id === asrEngine) ? asrEngine : "";
  const choose = async (m: ModelRow | null) => {
    try {
      await api.setAsrEngine(m?.id ?? null);
      setAsrEngine(m?.id ?? null);
      setMsg({ text: m ? engineChosen(engineName(m)) : ENGINE_AUTO_CHOSEN, detail: null });
    } catch (e) {
      setMsg({ text: errText(e), detail: errDetail(e), error: true });
    }
  };
  const addEngine = async () => {
    const r = repo.trim();
    if (!validRepo(r)) return;
    setAdding(true);
    setMsg(null);
    try {
      await api.modelsAdd(r);
      setRepo("");
      setMsg({ text: engineAdded(r), detail: null });
      await changed();
    } catch (e) {
      setMsg({ text: errText(e), detail: errDetail(e), error: true });
    } finally {
      setAdding(false);
    }
  };

  const changed = async () => {
    await load();
    await caps.refresh();
  };

  const install = (m: ModelRow) => {
    if (!list) return;
    setMsg(null);
    void startDownload(planOf([m.id], list.models));
  };
  const reinstall = async (m: ModelRow) => {
    if (!list) return;
    setMsg(null);
    try {
      await api.modelsRemove(m.id);
      await changed();
      void startDownload(planOf([m.id], list.models));
    } catch (e) {
      setMsg({ text: errText(e), detail: errDetail(e), error: true });
    }
  };
  const pickEngine = async (m: ModelRow | null) => {
    if (!m || m.installed) return void (await choose(m));
    try {
      await api.setAsrEngine(m.id);
      setAsrEngine(m.id);
    } catch (e) {
      return void setMsg({ text: errText(e), detail: errDetail(e), error: true });
    }
    if (m.state === "corrupt") await reinstall(m);
    else install(m);
    setMsg({ text: engineDownloading(engineName(m)), detail: null });
  };
  const renderActions = (m: ModelRow) => (
    <div className="flex shrink-0 items-center justify-end gap-2">
      <span className="text-xs tabular-nums text-muted-foreground">
        {m.state === "partial" && m.installed_bytes > 0 ? t("{size} 받음", { size: fmtBytes(m.installed_bytes) }) + " / " : ""}
        {fmtBytes(m.size_bytes)}
      </span>
      {m.state !== "missing" && (
        <Badge variant="default" className={STATE_TONE[m.state]}>
          {STATE_LABEL[m.state]}
        </Badge>
      )}
      {m.state !== "missing" && (
        <Button variant="ghost" size="sm" className="text-muted-foreground hover:text-destructive" disabled={busy || removing} onClick={() => setAsking(m)} aria-label={t("{name} 삭제", { name: m.name })}>
          {t("삭제")}
        </Button>
      )}
      {m.state !== "installed" && (
        <Button variant="outline" size="sm" disabled={busy} onClick={() => (m.state === "corrupt" ? void reinstall(m) : install(m))}>
          {installLabel(m.state)}
        </Button>
      )}
    </div>
  );
  const remove = async (m: ModelRow) => {
    setRemoving(true);
    try {
      await api.modelsRemove(m.id);
      setMsg({ text: t("‘{name}’을(를) 삭제했습니다.", { name: m.name }), detail: null });
      await changed();
    } catch (e) {
      setMsg({ text: errText(e), detail: errDetail(e), error: true });
    } finally {
      setAsking(null);
      setRemoving(false);
    }
  };

  const runFolder = async (ask: NonNullable<typeof folderAsk>) => {
    setFolderBusy(true);
    try {
      if (ask.kind === "move") {
        const r = await api.modelsMove(ask.dest);
        await patchSettings({ models_dir: ask.dest });
        setMsg({ text: moveDone(r.moved.length), detail: null });
      } else {
        const r = await api.modelsPrune();
        setMsg({ text: pruneDone(r.removed.length, r.freed_bytes), detail: null });
      }
      await changed();
    } catch (e) {
      setMsg({ text: errText(e), detail: errDetail(e), error: true });
    } finally {
      setFolderAsk(null);
      setFolderBusy(false);
    }
  };
  const chooseFolder = async () => {
    const dest = await pickPath(true);
    if (!dest || !list) return;
    setMsg(null);
    if (movable(list.models).count === 0) void runFolder({ kind: "move", dest });
    else setFolderAsk({ kind: "move", dest });
  };
  const unused = unregisteredSummary(list);
  const folderDialog = folderAsk && list ? (folderAsk.kind === "move" ? moveDialog(folderAsk.dest, movable(list.models)) : unused && pruneDialog(unused)) : null;

  const sum = list ? installedSummary(list.models) : null;
  const engine = list ? engineSummary(list.models) : null;
  const dialog = asking && removeDialog(asking);
  return (
    <section className="h-full overflow-y-auto" aria-label={t("모델")}>
      <PageHeader title={t("모델")} onBack={onBack} />
      <PageBody wide>
        {error && (
          <div className="text-xs text-destructive" role="alert">
            {error.text}
            <ErrorDetail detail={error.detail} />
          </div>
        )}

        <Section title={t("모델 폴더")}>
          <Row
            label={list ? <code className="block truncate font-mono text-xs" title={list.models_dir}>{list.models_dir}</code> : !error && <span className="text-muted-foreground">{t("불러오는 중…")}</span>}
            hint={
              list && (
                <span className="tabular-nums">
                  {t("디스크 여유 {size}", { size: fmtBytes(list.disk_free_bytes) })}
                  {sum && " · " + t("설치됨 {installed}/{total}개 ({size})", { installed: sum.installed, total: sum.total, size: fmtBytes(sum.bytes) })}
                </span>
              )
            }
            control={
              list && (
                <>
                  {unused && (
                    <Button variant="ghost" size="sm" disabled={busy || folderBusy} onClick={() => setFolderAsk({ kind: "prune" })}>
                      {pruneLabel(unused)}
                    </Button>
                  )}
                  <Button variant="outline" size="sm" disabled={busy || folderBusy} onClick={() => void chooseFolder()}>
                    <FolderOpen aria-hidden />
                    {t("위치 바꾸기…")}
                  </Button>
                </>
              )
            }
          />
          {engine && (
            <p className={cn("m-0 flex items-center gap-2 px-4 py-2.5 text-[13px]", engine.ok ? "text-foreground" : WARN_TEXT)} role="status">
              {engine.ok ? <CheckCircle2 className={cn("size-4 shrink-0", OK_TEXT)} aria-hidden /> : <AlertTriangle className="size-4 shrink-0" aria-hidden />}
              {engine.text}
            </p>
          )}
        </Section>

        {external && (
          <p className="m-0 px-1 text-xs text-muted-foreground" role="status">
            {EXTERNAL_NOTICE}
          </p>
        )}

        {list && (
          <section className="flex flex-col gap-2" aria-label={t("모델 구성")}>
            <h2 className="m-0 px-1 text-[13px] font-semibold">{t("모델 구성")}</h2>
            <PresetButtons list={list} dl={dl} />
            <DownloadPanel dl={dl} />
          </section>
        )}
        {msg && (
          <div className={cn("px-1 text-xs", msg.error ? "text-destructive" : "text-muted-foreground")} role={msg.error ? "alert" : "status"}>
            {msg.text}
            <ErrorDetail detail={msg.detail} />
          </div>
        )}

        {list && picker && (
          <Section title={ENGINE_PICK_TITLE} description={inUse ? engineNowUsing(engineName(list.models.find((m) => m.id === inUse) ?? { name: inUse, model_name: null })) + " " + ENGINE_PICK_HINT : ENGINE_NONE_INSTALLED}>
            <div role="radiogroup" aria-label={ENGINE_PICK_TITLE} className="divide-y divide-border">
              <EngineChoice id="asr-engine-auto" checked={pickValue === ""} busy={busy} title={autoEngine ? engineAutoOption(engineName(autoEngine)) : ENGINE_AUTO_OPTION} note={ENGINE_AUTO_NOTE} onPick={() => void pickEngine(null)} />
              {engines.map((m) => (
                <EngineChoice
                  key={m.id}
                  id={`asr-engine-${m.id}`}
                  checked={pickValue === m.id}
                  busy={busy}
                  label={m.name}
                  title={engineName(m)}
                  note={m.purpose}
                  meta={m.publisher}
                  badge={m.id === inUse ? <Badge className={OK_BADGE}>{ENGINE_IN_USE}</Badge> : null}
                  actions={renderActions(m)}
                  details={<ModelDetails m={m} rows={modelDetailRows(m)} />}
                  onPick={() => void pickEngine(m)}
                />
              ))}
            </div>
            <form
              className="flex flex-col gap-2 px-4 py-3"
              onSubmit={(e) => {
                e.preventDefault();
                void addEngine();
              }}
            >
              <p className="m-0 text-xs leading-relaxed text-muted-foreground">{ENGINE_ADD_HINT}</p>
              <div className="flex items-center gap-2">
                <Input className="max-w-md font-mono text-xs" value={repo} placeholder={ENGINE_ADD_PLACEHOLDER} aria-label={ENGINE_ADD_TITLE} spellCheck={false} autoCapitalize="off" autoCorrect="off" onChange={(e) => setRepo(e.target.value)} disabled={adding || busy} />
                <Button type="submit" variant="outline" size="sm" disabled={adding || busy || !validRepo(repo)}>
                  {ENGINE_ADD}
                </Button>
              </div>
            </form>
          </Section>
        )}

        {list && (
          <Section title={picker ? OTHER_MODELS_TITLE : MODELS_LABEL}>
            {tableRows
              .map((m) => {
                const detailRows = modelDetailRows(m);
                return (
                  <article key={m.id} className="px-4 py-3" aria-label={m.name}>
                    <div className="flex items-start gap-4">
                      <div className="min-w-0 flex-1">
                        <div className="flex flex-wrap items-center gap-1.5">
                          <span className="text-[13px] font-medium">{m.name}</span>
                          <Badge variant="outline" className={cn(m.level === "required" && "border-border-strong text-foreground")}>
                            {levelLabel(m)}
                          </Badge>
                        </div>
                        <ModelSubtitle m={m} />
                        <p className="m-0 mt-1 text-xs leading-relaxed text-muted-foreground">{m.purpose}</p>
                        {needsHelperNote(m, helperFound) && <p className={cn("m-0 mt-1 text-xs leading-relaxed", WARN_TEXT)}>{t("먼저 recorder/diar 폴더에서 swift build -c release로 tractus-diar를 만들어야 합니다.")}</p>}
                        <ul className="m-0 mt-2 flex list-none flex-wrap gap-1 p-0" aria-label={t("{name}이(가) 필요한 기능", { name: m.name })}>
                          {m.needed_by.length === 0 && <li className="text-xs text-subtle-foreground">—</li>}
                          {m.needed_by.map((c) => (
                            <li key={c}>
                              <Badge>{capChip(c)}</Badge>
                            </li>
                          ))}
                        </ul>
                      </div>
                      {renderActions(m)}
                    </div>
                    {detailRows.length > 0 && <ModelDetails m={m} rows={detailRows} />}
                  </article>
                );
              })}
          </Section>
        )}
      </PageBody>
      {folderAsk && folderDialog && (
        <ConfirmDialog title={folderDialog.title} body={folderDialog.body} cancelLabel={folderDialog.cancel} confirmLabel={folderDialog.confirm} busy={folderBusy} onCancel={() => setFolderAsk(null)} onConfirm={() => void runFolder(folderAsk)} />
      )}
      {asking && dialog && (
        <ConfirmDialog title={dialog.title} body={dialog.body} cancelLabel={dialog.cancel} confirmLabel={dialog.confirm} busy={removing} onCancel={() => setAsking(null)} onConfirm={() => void remove(asking)} />
      )}
    </section>
  );
}
