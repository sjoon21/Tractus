import { chromium } from "playwright-core";
import { mkdirSync } from "node:fs";

const OUT = process.argv[2] ?? "e2e-shots";
const BASE = process.env.PREVIEW_URL ?? "http://localhost:1420/preview.html";
mkdirSync(OUT, { recursive: true });

const L = {
  ko: { note: "3분기 예산 계획 회의", memo: "하늘상사 인터뷰 메모", tabs: ["요약", "회의록", "메모"], tact: "택트", ask: "이 노트에 대해 물어보세요…", record: "녹음", stop: "녹음 종료", settings: "설정", checkup: "시작 점검", find: "노트 검색", noteMenu: "3분기 예산 계획 회의 노트 메뉴", del: "삭제…", warn: "함께 삭제됩니다", cancel: "취소" },
  en: { note: "Q3 budget planning", memo: "Skyline Trading interview notes", tabs: ["Summary", "Minutes", "Memo"], tact: "Tact", ask: "Ask about this note…", record: "Record", stop: "Stop recording", settings: "Settings", checkup: "Setup check", find: "Search notes", noteMenu: "Q3 budget planning note menu", del: "Delete…", warn: "deleted with it", cancel: "Cancel" },
};

const browser = await chromium.launch({ channel: "chrome", headless: true });
const failures = [];

for (const lang of ["ko", "en"]) {
  const t = L[lang];
  const page = await browser.newPage({ viewport: { width: 1280, height: 820 } });
  const errors = [];
  page.on("pageerror", (e) => errors.push(`pageerror: ${e.message}`));
  page.on("console", (m) => m.type() === "error" && !m.text().startsWith("Failed to load resource") && errors.push(`console: ${m.text()}`));
  page.on("response", (r) => r.status() >= 400 && !r.url().endsWith("/favicon.ico") && errors.push(`HTTP ${r.status()}: ${r.url()}`));
  await page.addInitScript(() => {
    localStorage.setItem("tractus.tips", JSON.stringify({ seen: [], off: true }));
    localStorage.setItem("tractus.onboarding", JSON.stringify({ dismissed: true, sampleOpened: true, enhancedSeen: true }));
  });

  const steps = [
    ["홈", async () => void (await page.goto(`${BASE}${lang === "en" ? "?lang=en" : ""}`), await page.waitForTimeout(1200))],
    ["녹음 노트 열기", async () => { await page.getByText(t.note).first().click(); await page.getByText("0:34").first().waitFor({ timeout: 5000 }); }],
    ...t.tabs.map((tab) => [`오른쪽 탭 ${tab}`, async () => { await page.getByRole("tab", { name: tab, exact: true }).first().click(); await page.waitForTimeout(400); }]),
    ["택트 메뉴", async () => {
      await page.getByRole("toolbar").getByRole("button", { name: t.tact, exact: true }).click();
      const input = page.getByPlaceholder(t.ask);
      await input.waitFor({ timeout: 5000 });
      await page.keyboard.press("Escape");
      await input.waitFor({ state: "detached", timeout: 5000 });
    }],
    ["줄 메뉴 삭제 확인 창", async () => {
      await page.getByRole("button", { name: t.noteMenu }).first().click({ force: true });
      await page.getByRole("menuitem", { name: t.del }).click();
      const dialog = page.getByRole("alertdialog");
      await dialog.getByText(t.warn).waitFor({ timeout: 5000 });
      await page.screenshot({ path: `${OUT}/${lang}-delete-dialog.png` });
      await dialog.getByRole("button", { name: t.cancel }).click();
      await dialog.waitFor({ state: "detached", timeout: 5000 });
      await page.getByText(t.note).first().waitFor({ timeout: 2000 });
    }],
    ["메모 노트 열기", async () => { await page.keyboard.press("Meta+k"); await page.waitForTimeout(400); await page.keyboard.type(t.memo); await page.waitForTimeout(500); await page.keyboard.press("Enter"); await page.getByRole("heading", { name: t.memo }).first().waitFor({ timeout: 5000 }); }],
    ["녹음 시작·종료", async () => {
      await page.getByRole("button", { name: t.record, exact: true }).first().click();
      await page.getByRole("button", { name: t.stop }).first().waitFor({ timeout: 5000 });
      await page.waitForTimeout(1500);
      await page.getByRole("button", { name: t.stop }).first().click();
      await page.waitForTimeout(800);
      await page.keyboard.press("Escape");
    }],
    ["빠른 실행 ⌘K", async () => { await page.keyboard.press("Meta+k"); await page.waitForTimeout(400); await page.keyboard.type(lang === "en" ? "budget" : "예산"); await page.waitForTimeout(500); await page.keyboard.press("Escape"); }],
    ["설정", async () => { await page.getByRole("button", { name: t.settings, exact: true }).first().click(); await page.waitForTimeout(600); }],
    ["시작 점검", async () => { await page.getByRole("button", { name: t.checkup }).first().click(); await page.getByRole("dialog").first().waitFor({ timeout: 5000 }); await page.keyboard.press("Escape"); }],
  ];

  for (const [i, [name, run]] of steps.entries()) {
    const before = errors.length;
    try {
      await run();
    } catch (e) {
      errors.push(`단계 실패: ${String(e).split("\n")[0]}`);
    }
    await page.screenshot({ path: `${OUT}/${lang}-${String(i).padStart(2, "0")}-${name.replace(/[^\p{L}\p{N}]+/gu, "_")}.png` });
    const fresh = errors.slice(before);
    console.log(`${fresh.length ? "✗" : "✓"} [${lang}] ${name}`);
    for (const f of fresh) failures.push(`[${lang}] ${name}: ${f}`);
  }
  await page.close();
}
await browser.close();

if (failures.length) {
  console.error(`\n실패 ${failures.length}개:\n${failures.join("\n")}`);
  process.exit(1);
}
console.log("\n모두 통과");
