const JOSA = ["에서는", "에서", "으로", "이랑", "한테", "까지", "부터", "처럼", "보다", "에게", "로", "를", "을", "이", "가", "은", "는", "에", "와", "과", "도", "의", "랑", "만"]; // i18n-ok: 한국어 처리 데이터
const VERBISH = /(다|요|죠|고|며|니까|는데)$/; // 지·게·데·서로 끝나는 명사(온톨로지·문서)가 많아 넣지 않는다 (i18n-ok: 한국어 처리 데이터)
export const SIMILAR_MIN = 0.3;

export function stem(word: string): string {
  const w = word.replace(/[.,!?;:)"'”’」』\]]+$/u, "").replace(/^[("'“‘「『[]+/u, "");
  if (!/[가-힣]$/.test(w)) return w; // i18n-ok: 한국어 처리 데이터
  const j = JOSA.find((x) => w.endsWith(x) && [...w].length - [...x].length >= 2);
  return j ? w.slice(0, -j.length) : w;
}

function jamo(s: string): string {
  let out = "";
  for (const ch of s) {
    const c = ch.codePointAt(0)! - 0xac00;
    if (c < 0 || c > 11171) out += ch.toLowerCase();
    else out += String.fromCharCode(0x1100 + Math.floor(c / 588), 0x1161 + Math.floor((c % 588) / 28)) + (c % 28 ? String.fromCharCode(0x11a7 + (c % 28)) : "");
  }
  return out;
}

function similarity(a: string, b: string): number {
  const x = [...jamo(a)];
  const y = [...jamo(b)];
  if (!x.length || !y.length) return 0;
  let prev = Array.from({ length: y.length + 1 }, (_, j) => j);
  for (let i = 1; i <= x.length; i++) {
    const cur = [i];
    for (let j = 1; j <= y.length; j++) cur[j] = Math.min(prev[j] + 1, cur[j - 1] + 1, prev[j - 1] + (x[i - 1] === y[j - 1] ? 0 : 1));
    prev = cur;
  }
  return 1 - prev[y.length] / Math.max(x.length, y.length);
}

const termLike = (s: string) => {
  const n = [...s].length;
  return n >= 2 && n <= 30 && /[가-힣A-Za-z]/.test(s) && !/^\d+$/.test(s) && (/[A-Za-z0-9]/.test(s) || !VERBISH.test(s)); // i18n-ok: 한국어 처리 데이터
};

export function termFromEdit(before: string, after: string): string | null {
  const a = before.split(/\s+/).filter(Boolean);
  const b = after.split(/\s+/).filter(Boolean);
  let p = 0;
  while (p < a.length && p < b.length && a[p] === b[p]) p++;
  let s = 0;
  while (s < a.length - p && s < b.length - p && a[a.length - 1 - s] === b[b.length - 1 - s]) s++;
  const old = a.slice(p, a.length - s);
  const now = b.slice(p, b.length - s);
  if (now.length < 1 || now.length > 2 || old.length < 1 || old.length > 3) return null;
  const term = [...now.slice(0, -1), stem(now[now.length - 1])].join(" ");
  const was = [...old.slice(0, -1), stem(old[old.length - 1])].join(" ");
  if (term === was || !termLike(term) || term.replace(/\d/g, "") === was.replace(/\d/g, "") || similarity(was.replace(/\s/g, ""), term.replace(/\s/g, "")) < SIMILAR_MIN) return null;
  return term;
}

export function unaskedTerms(asked: ReadonlySet<string>, terms: readonly string[]): string[] {
  return [...new Set(terms)].filter((x) => !asked.has(x));
}
