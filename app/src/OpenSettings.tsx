import { Button } from "@/components/ui/button";
import { t } from "./i18n";
import { requestSettings } from "./llmKey";

export function OpenSettings() {
  return (
    <Button variant="outline" size="sm" className="ml-2 h-6 px-2 align-middle" onClick={requestSettings}>
      {t("설정 열기")}
    </Button>
  );
}
