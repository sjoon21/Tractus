// Tractus 소개 첫 페이지의 움직임과 GitHub 실시간 숫자. 없어도 페이지는 다 읽힌다(점진적 향상).
// 참고한 것: magicui FlickeringGrid·BorderBeam·NumberTicker, react-bits BlurText (모두 React라 바닐라로 다시 짰다).
(() => {
  const root = document.documentElement;
  const reduce = matchMedia("(prefers-reduced-motion: reduce)").matches;
  const REPO = "sjoon21/Tractus";

  // ── 떠 있는 메뉴: 내려가면 그림자 ──
  const nav = document.querySelector(".nav");
  const onScroll = () => nav && nav.classList.toggle("scrolled", scrollY > 24);
  addEventListener("scroll", onScroll, { passive: true });
  onScroll();

  // ── 제목 단어가 흐림에서 또렷해진다 (react-bits BlurText) ──
  const h1 = document.querySelector("h1[data-blur]");
  if (h1 && !reduce) {
    h1.querySelectorAll(".w").forEach((w, i) => {
      w.animate(
        [{ opacity: 0, filter: "blur(10px)", transform: "translateY(12px)" }, { opacity: 1, filter: "blur(0)", transform: "none" }],
        { duration: 900, delay: 80 + i * 70, easing: "cubic-bezier(.22,1,.36,1)", fill: "both" },
      );
    });
  }

  // ── 보일 때 나타나기 ──
  const io = new IntersectionObserver(
    (es) => es.forEach((e) => { if (e.isIntersecting) { e.target.classList.add("in"); io.unobserve(e.target); } }),
    { rootMargin: "0px 0px -10% 0px", threshold: 0.12 },
  );
  document.querySelectorAll(".reveal, .bars").forEach((el) => io.observe(el));

  // ── 반짝이는 격자 (magicui FlickeringGrid) ──
  const canvas = document.querySelector(".hero-bg canvas");
  if (canvas) {
    const ctx = canvas.getContext("2d");
    const SQ = 3, GAP = 6, P = 0.06, MAX = 0.28;
    let cols = 0, rows = 0, cells = new Float32Array(0), dpr = 1, rgb = "0,0,0", visible = true, last = 0;
    const tone = () => { rgb = matchMedia("(prefers-color-scheme: dark)").matches ? "255,255,255" : "29,29,31"; };
    const size = () => {
      dpr = Math.min(devicePixelRatio || 1, 2);
      const r = canvas.getBoundingClientRect();
      canvas.width = r.width * dpr; canvas.height = r.height * dpr;
      cols = Math.ceil(r.width / (SQ + GAP)); rows = Math.ceil(r.height / (SQ + GAP));
      cells = new Float32Array(cols * rows).map(() => Math.random() * MAX);
    };
    const draw = () => {
      ctx.clearRect(0, 0, canvas.width, canvas.height);
      for (let x = 0; x < cols; x++) for (let y = 0; y < rows; y++) {
        ctx.fillStyle = `rgba(${rgb},${cells[x * rows + y]})`;
        ctx.fillRect(x * (SQ + GAP) * dpr, y * (SQ + GAP) * dpr, SQ * dpr, SQ * dpr);
      }
    };
    const tick = (t) => {
      if (visible && t - last > 60) {
        last = t;
        for (let i = 0; i < cells.length; i++) if (Math.random() < P * 0.6) cells[i] = Math.random() * MAX;
        draw();
      }
      requestAnimationFrame(tick);
    };
    tone(); size(); draw();
    addEventListener("resize", () => { size(); draw(); });
    matchMedia("(prefers-color-scheme: dark)").addEventListener("change", () => { tone(); draw(); });
    new IntersectionObserver(([e]) => { visible = e.isIntersecting; }).observe(canvas);
    if (!reduce) requestAnimationFrame(tick);
  }

  // ── 3단계 둘러보기: 저절로 넘어가고, 누르면 그 단계 ──
  const tour = document.querySelector("[data-tour]");
  if (tour) {
    const steps = [...tour.querySelectorAll(".step")];
    const shots = [...tour.querySelectorAll(".shot")];
    const DUR = 6500;
    let cur = 0, start = 0, paused = false, inView = false, raf = 0;
    const show = (i, focus) => {
      cur = i; start = performance.now();
      steps.forEach((s, k) => { s.setAttribute("aria-selected", String(k === i)); s.tabIndex = k === i ? 0 : -1; s.querySelector(".bar i").style.transform = "scaleX(0)"; });
      shots.forEach((s, k) => s.classList.toggle("on", k === i));
      if (focus) steps[i].focus();
    };
    const loop = (t) => {
      if (!paused && inView && !reduce) {
        const p = Math.min(1, (t - start) / DUR);
        steps[cur].querySelector(".bar i").style.transform = `scaleX(${p})`;
        if (p >= 1) show((cur + 1) % steps.length);
      } else start = t - (parseFloat(steps[cur].querySelector(".bar i").style.transform.slice(7)) || 0) * DUR;
      raf = requestAnimationFrame(loop);
    };
    steps.forEach((s, i) => {
      s.addEventListener("click", () => show(i));
      s.addEventListener("keydown", (e) => {
        const d = { ArrowDown: 1, ArrowRight: 1, ArrowUp: -1, ArrowLeft: -1 }[e.key];
        if (d) { e.preventDefault(); show((cur + d + steps.length) % steps.length, true); }
      });
    });
    tour.addEventListener("pointerenter", () => { paused = true; });
    tour.addEventListener("pointerleave", () => { paused = false; });
    tour.addEventListener("focusin", () => { paused = true; });
    tour.addEventListener("focusout", () => { paused = false; });
    new IntersectionObserver(([e]) => { inView = e.isIntersecting; }, { threshold: 0.35 }).observe(tour);
    show(0);
    raf = requestAnimationFrame(loop);
  }

  // ── 상자 위 커서 빛 ──
  document.querySelectorAll(".card").forEach((c) => {
    c.addEventListener("pointermove", (e) => {
      const r = c.getBoundingClientRect();
      c.style.setProperty("--mx", `${e.clientX - r.left}px`);
      c.style.setProperty("--my", `${e.clientY - r.top}px`);
    });
  });

  // ── 검색 상자에 질의가 쳐진다 ──
  const typed = document.querySelector(".search .typed");
  if (typed && !reduce) {
    const qs = JSON.parse(typed.dataset.queries || "[]");
    let qi = 0, ci = typed.textContent.length, del = false;
    const step = () => {
      const q = qs[qi];
      if (!del) { ci++; if (ci > q.length) { del = true; return setTimeout(step, 2200); } }
      else { ci--; if (ci === 0) { del = false; qi = (qi + 1) % qs.length; } }
      typed.textContent = qs[qi].slice(0, ci);
      setTimeout(step, del ? 28 : 70);
    };
    if (qs.length) setTimeout(() => { del = true; step(); }, 2600);
  }

  // ── 숫자가 올라간다 (magicui NumberTicker) ──
  const tickTo = (el, to, digits = 0) => {
    const fmt = new Intl.NumberFormat(root.lang, { minimumFractionDigits: digits, maximumFractionDigits: digits });
    if (reduce) { el.textContent = fmt.format(to); return; }
    const t0 = performance.now(), D = 1400;
    const f = (t) => { const p = Math.min(1, (t - t0) / D); el.textContent = fmt.format(to * (1 - Math.pow(1 - p, 4))); if (p < 1) requestAnimationFrame(f); };
    requestAnimationFrame(f);
  };
  const countIO = new IntersectionObserver((es) => es.forEach((e) => {
    if (!e.isIntersecting) return;
    const el = e.target; countIO.unobserve(el);
    const to = parseFloat(el.dataset.count);
    if (!Number.isNaN(to)) tickTo(el, to, (el.dataset.count.split(".")[1] || "").length);
  }), { threshold: 0.5 });
  document.querySelectorAll("[data-count]").forEach((el) => countIO.observe(el));

  // ── GitHub 실시간 숫자 (실패하면 HTML에 적힌 값 그대로) ──
  // GitHub 통계는 처음 부르면 202(계산 중)와 빈 몸을 준다: 몇 번 더 묻고, 그래도 없으면 저장하지 않는다
  const cached = async (key, url, tries = 4) => {
    const k = `tractus:${key}`;
    try { const c = JSON.parse(sessionStorage.getItem(k) || "null"); if (c && Date.now() - c.t < 30 * 60e3) return c.d; } catch {}
    const r = await fetch(url, { headers: { Accept: "application/vnd.github+json" } });
    if (r.status === 202 && tries > 1) { await new Promise((ok) => setTimeout(ok, 2500)); return cached(key, url, tries - 1); }
    if (r.status !== 200) throw new Error(String(r.status));
    const d = await r.json();
    try { sessionStorage.setItem(k, JSON.stringify({ t: Date.now(), d })); } catch {}
    return d;
  };
  const set = (sel, v) => document.querySelectorAll(sel).forEach((el) => { el.textContent = v; });
  const rel = (iso) => {
    const days = Math.round((new Date(iso) - Date.now()) / 864e5);
    return new Intl.RelativeTimeFormat(root.lang, { numeric: "auto" }).format(days, "day");
  };

  cached("repo", `https://api.github.com/repos/${REPO}`).then((r) => {
    set(".nav .stars", new Intl.NumberFormat(root.lang, { notation: "compact" }).format(r.stargazers_count));
    document.querySelectorAll('[data-gh="stars"]').forEach((el) => { el.dataset.count = r.stargazers_count; tickTo(el, r.stargazers_count); });
    set('[data-gh="forks"]', r.forks_count);
  }).catch(() => {});

  cached("latest", `https://api.github.com/repos/${REPO}/releases/latest`).then((rel_) => {
    const v = rel_.tag_name;
    set('[data-gh="version"]', v);
    set('[data-gh="released"]', rel(rel_.published_at));
    document.querySelectorAll('[data-gh="notes"]').forEach((a) => { a.href = `${a.dataset.base || ""}releases/${v}/`; });
    const dmg = rel_.assets.find((a) => a.name.endsWith("-arm64.dmg"));
    if (dmg) document.querySelectorAll('[data-dl="mac"]').forEach((a) => { a.href = dmg.browser_download_url; });
  }).catch(() => {});

  // 최근 52주 커밋 → 작은 곡선 + 지난 4주 변경 수. 처음 부르면 202(계산 중)일 수 있어 그때는 그냥 둔다
  const spark = document.querySelector("svg.spark");
  cached("activity", `https://api.github.com/repos/${REPO}/stats/commit_activity`).then((weeks) => {
    if (!Array.isArray(weeks) || !weeks.length) return;
    const totals = weeks.map((w) => w.total);
    const month = totals.slice(-4).reduce((a, b) => a + b, 0);
    document.querySelectorAll('[data-gh="month"]').forEach((el) => tickTo(el, month));
    if (spark) {
      const recent = totals.slice(-26), max = Math.max(1, ...recent), W = 300, H = 100;
      const pts = recent.map((t, i) => [(i / (recent.length - 1)) * W, H - (t / max) * (H - 8) - 4]);
      const d = pts.map((p, i) => `${i ? "L" : "M"}${p[0].toFixed(1)},${p[1].toFixed(1)}`).join("");
      spark.innerHTML = `<defs><linearGradient id="sg" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="currentColor" stop-opacity=".28"/><stop offset="1" stop-color="currentColor" stop-opacity="0"/></linearGradient></defs><path d="${d}L${W},${H}L0,${H}Z" fill="url(#sg)"/><path d="${d}" fill="none" stroke="currentColor" stroke-width="2" vector-effect="non-scaling-stroke"/>`;
      spark.setAttribute("viewBox", `0 0 ${W} ${H}`);
      spark.setAttribute("preserveAspectRatio", "none");
    }
  }).catch(() => {});

})();
