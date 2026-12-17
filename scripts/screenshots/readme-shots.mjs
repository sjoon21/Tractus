import { chromium } from "playwright-core";
const OUT = process.argv[2];
const EN = process.argv[3] === "en";
const W = 1360, H = 850, DPR = 1.5;
const L = EN
  ? { note: "Q3 budget planning", ask: "Tact", question: "What did we decide about the GPU servers?", record: "Record", memo: "Skyline Trading interview notes", settings: "Settings" }
  : { note: "3분기 예산 계획 회의", ask: "택트", question: "GPU 서버는 어떻게 하기로 했나요?", record: "녹음", memo: "하늘상사 인터뷰 메모", settings: "설정" };
const scenes = [
  { name: "note", steps: [["text", L.note], ["wait", 700], ["text", "0:34"], ["wait", 300]] },
  { name: "home", steps: [["wait", 900]] },
  { name: "ask", steps: [["text", L.note], ["wait", 600], ["dock", L.ask], ["wait", 300], ["type", L.question], ["key", "Enter"], ["wait", 1500]] },
  { name: "record", steps: [["role", "button", L.record], ["wait", 9000]] },
  { name: "memo", steps: [["text", L.memo], ["wait", 700]] },
  { name: "settings", steps: [["text", L.settings], ["wait", 700]] },
];
const browser = await chromium.launch({ channel: "chrome", headless: true });
for (const scheme of ["light", "dark"]) {
  for (const sc of scenes) {
    const page = await browser.newPage({ viewport: { width: W, height: H }, colorScheme: scheme, deviceScaleFactor: DPR });
    await page.addInitScript(() => {
      localStorage.setItem("tractus.tips", JSON.stringify({ seen: [], off: true }));
      localStorage.setItem("tractus.onboarding", JSON.stringify({ dismissed: true, sampleOpened: true, enhancedSeen: true, tactIntro: true }));
    });
    await page.goto(`http://localhost:1420/preview.html${EN ? "?lang=en" : ""}`);
    await page.waitForTimeout(1000);
    for (const [k, a, b] of sc.steps) {
      if (k === "wait") await page.waitForTimeout(a);
      else if (k === "text") await page.getByText(a, { exact: false }).first().click();
      else if (k === "role") await page.getByRole(a, { name: b, exact: true }).first().click();
      else if (k === "dock") await page.getByRole("toolbar").getByRole("button", { name: a, exact: true }).click();
      else if (k === "type") await page.keyboard.type(a);
      else if (k === "key") await page.keyboard.press(a);
    }
    await page.mouse.move(W - 5, H - 5);
    await page.waitForTimeout(300);
    const shot = (await page.screenshot()).toString("base64");
    await page.close();
    const frame = await browser.newPage({ viewport: { width: W + 120, height: H + 120 }, deviceScaleFactor: DPR });
    const border = scheme === "dark" ? "rgba(255,255,255,.14)" : "rgba(0,0,0,.14)";
    await frame.setContent(`<html><body style="margin:0;background:transparent">
      <div id="w" style="position:relative;margin:50px 60px 70px;width:${W}px;height:${H}px;border-radius:12px;overflow:hidden;
        box-shadow:0 0 0 1px ${border},0 24px 60px -12px rgba(0,0,0,.35),0 8px 20px -8px rgba(0,0,0,.2)">
        <img src="data:image/png;base64,${shot}" style="display:block;width:${W}px;height:${H}px">
        <div style="position:absolute;left:18px;top:18px;display:flex;gap:8px">
          ${["#ff5f57", "#febc2e", "#28c840"].map((c) => `<span style="width:12px;height:12px;border-radius:50%;background:${c};box-shadow:inset 0 0 0 .5px rgba(0,0,0,.2)"></span>`).join("")}
        </div></div></body></html>`);
    await frame.waitForTimeout(150);
    await frame.screenshot({ path: `${OUT}/${sc.name}-${scheme}.png`, omitBackground: true, fullPage: true });
    await frame.close();
    console.log(sc.name, scheme);
  }
}
await browser.close();
