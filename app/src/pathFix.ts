import { open } from "@tauri-apps/plugin-dialog";
import { api, type Settings } from "./api";
import type { FixKind } from "./caps";
import { t } from "./i18n";
import { fixPatch, HOME_MOVED, needsFolder, needsPick } from "./paths";

export const pickPath = async (directory: boolean): Promise<string | null> => {
  const picked = await open({ multiple: false, directory });
  return typeof picked === "string" ? picked : null;
};

export async function patchSettings(patch: Partial<Settings>): Promise<void> {
  await api.saveSettings({ ...(await api.getSettings()), ...patch });
}

export async function runPathFix(kind: FixKind): Promise<string | null> {
  const picked = needsPick(kind) ? await pickPath(needsFolder(kind)) : null;
  const patch = fixPatch(kind, picked);
  if (!patch) return null;
  await patchSettings(patch);
  return kind === "pick-home" ? HOME_MOVED : t("저장했습니다.");
}
