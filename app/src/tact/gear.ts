// 택트의 귀와 헤드셋(2026-12-03, 소유자 참고 이미지: 큰 귀 + 헤드셋을 쓴 털 인형). 녹음 앱에서 "듣는" 동료라는 표지다.
// 귀: 머리 위 양쪽의 둥근 방울. 몸과 함께 털(goo·셰이더)로 그리므로 몸 모양(BotFrame.gear.ears)에 넣는다.
//   상태마다 기울기가 다르다: 찾을 때 쫑긋 서고, 생각할 때 한쪽이 기울고, 오류면 옆으로 처진다. 누르면 두 귀가 엇갈려 떨린다.
// 헤드셋: 머리띠(귀 앞을 지나는 굵은 호)와 양옆 귀덮개. 귀덮개의 작은 불빛이 상태를 보인다(찾을 때 숨 쉬고, 오류면 꺼진다).
// 꼬리(2026-12-03): 처음의 더듬이를 몸 아래 오른쪽의 털 꼬리로 옮겼다. 끝이 둥근 방울(폼폼)이고 상태마다 흔드는 빠르기·말린 정도가 다르다.
// 귀·꼬리는 원 사슬이라 몸과 함께 goo·셰이더 털로 이어진다. 볼(cheeks)도 여기서 만든다
import type { HeadGaze } from "./eyes";
import type { Point } from "./shapes";
import { clamp, lerp, smoothstep } from "./math";
import type { BotState, MetaballOrb } from "./types";

type Feel = { ang: number; tilt: number; sway: number; hz: number; glow: number; pulse: number; tail: number; curl: number; wag: number; wagHz: number };

// ang: 귀가 세로에서 바깥으로 벌어진 각(라디안). tilt: 오른귀만 더 기우는 양(갸웃). hz: 흔들림 빠르기(라디안/초)
// tail: 꼬리 뿌리 방향(수평 오른쪽에서 아래로 +, 라디안), curl: 끝으로 갈수록 위로 말리는 양, wag·wagHz: 흔드는 폭·빠르기
const FEEL: Record<BotState, Feel> = {
  idle: { ang: 0.04, tilt: 0, sway: 0.05, hz: 1.3, glow: 0.45, pulse: 0.1, tail: 0.25, curl: 1.4, wag: 0.12, wagHz: 1.6 },
  retrieve: { ang: 0, tilt: 0, sway: 0.04, hz: 8, glow: 1, pulse: 0.45, tail: 0.05, curl: 1.8, wag: 0.3, wagHz: 9 },
  thinking: { ang: 0.04, tilt: 0.35, sway: 0.06, hz: 0.9, glow: 0.8, pulse: 0.3, tail: 0.2, curl: 2.1, wag: 0.1, wagHz: 0.9 },
  writing: { ang: 0.04, tilt: 0, sway: 0.06, hz: 5, glow: 0.7, pulse: 0.15, tail: 0.2, curl: 1.5, wag: 0.16, wagHz: 5 },
  done: { ang: 0.02, tilt: 0, sway: 0.03, hz: 2, glow: 1, pulse: 0, tail: 0.05, curl: 1.8, wag: 0.4, wagHz: 11 },
  error: { ang: 1.15, tilt: 0, sway: 0, hz: 1, glow: 0, pulse: 0, tail: 1.1, curl: 0.15, wag: 0, wagHz: 1 },
};

export interface Gear {
  /** 귀 두 개(귀마다 뿌리·끝 원 둘, 뷰박스 단위): 몸과 함께 털로 그린다 */
  ears: MetaballOrb[];
  /** 귀 안쪽 음영 타원(24px 이상) */
  innerEars: { x: number; y: number; rx: number; ry: number; deg: number }[];
  /** 꼬리(뿌리 → 끝 원 사슬, 끝이 폼폼): 몸과 함께 털로 그린다 */
  tail: MetaballOrb[];
  /** 두 귀가 맞닿은 곳의 구분선(귀 사이 홈 → 머리 꼭대기, 곡선). 귀가 떨어져 있으면 null */
  seam: string | null;
  /** 머리띠 path(굵은 선) */
  band: string;
  /** 머리띠 두께 */
  bandW: number;
  /** 귀덮개 두 개 */
  cups: { x: number; y: number; rx: number; ry: number }[];
  /** 귀덮개 불빛 0..1 */
  glow: number;
}

/**
 * 두 귀가 맞닿은 곳의 구분선(2026-12-03 소유자: 붙어 있어도 귀가 서로 구분되게). 윤곽선은 합친 모양의 바깥에만 생기므로 따로 긋는다.
 * 위 끝: 두 귀 끝 원 사이 홈 조금 아래. 아래 끝: 두 귀 뿌리 사이, 머리 꼭대기(y0) 조금 아래. 시선·귀 기울기에 맞춰 살짝 휘는 곡선(Q)이다
 */
function earSeam(ears: MetaballOrb[], cx: number, y0: number, hh: number, gx: number, asym: number, hw: number): string | null {
  const [lb, lt, rb, rt] = ears as [MetaballOrb, MetaballOrb, MetaballOrb, MetaballOrb];
  const d = Math.hypot(rt.x - lt.x, rt.y - lt.y);
  const r = Math.min(lt.r, rt.r);
  // 몸·goo가 틈을 부드럽게 메우는 거리(셰이더 smooth-min k 16 근처)까지는 붙은 것으로 본다
  if (d - lt.r - rt.r > 12) return null;
  // 위 끝: 두 끝 원 사이 홈(부드럽게 메워진 자리) 조금 아래
  const top = { x: (lt.x + rt.x) / 2, y: (lt.y + rt.y) / 2 - 0.35 * r };
  const bot = { x: ((lb.x + rb.x) / 2) * 0.5 + cx * 0.5, y: y0 + 0.06 * hh };
  const mid = { x: (top.x + bot.x) / 2 + (0.05 * gx + asym * 0.06) * hw, y: (top.y + bot.y) / 2 };
  return `M${n(top.x)} ${n(top.y)}Q${n(mid.x)} ${n(mid.y)} ${n(bot.x)} ${n(bot.y)}`;
}

/** 귀 안쪽 옅은 음영 SVG(24px 이상): 두 귀가 폭신한 인형 귀로 읽히게 한다 */
export const renderInnerEarsMarkup = (g: Gear, error: boolean): string =>
  g.innerEars
    .map(
      (e) =>
        `<ellipse cx="${n(e.x)}" cy="${n(e.y)}" rx="${n(e.rx)}" ry="${n(e.ry)}" transform="rotate(${n(e.deg)} ${n(e.x)} ${n(e.y)})" ${
          error ? 'fill="black" opacity="0.1"' : 'style="fill:var(--tact-cheek)" opacity="0.2"'
        }/>`,
    )
    .join("");

/** 귀 구분선 SVG: 윤곽선과 같은 색·굵기 */
export const renderSeamMarkup = (g: Gear, line: string, width: number): string => (g.seam ? `<path d="${g.seam}" style="stroke:${line}" stroke-width="${n(width)}" stroke-linecap="round" fill="none"/>` : "");

/** 누른 뒤 age초의 떨림(라디안): 용수철처럼 줄어든다 */
export const boing = (age: number | undefined): number => (age !== undefined && age >= 0 && age < 1.6 ? 0.4 * Math.exp(-age * 3.6) * Math.sin(age * 21) : 0);

/** 몸 윤곽(bodyPts)과 시선(gaze)에서 귀·꼬리·헤드셋을 만든다. prev·blend로 상태를 섞는다. 동작 줄이기면 흔들림·떨림·빛 숨쉬기가 없다 */
export function sampleGear(o: { state: BotState; prevState?: BotState; blend?: number; time: number; pts: Point[]; gaze?: HeadGaze; reduced: boolean; quiet?: number; pokeAge?: number }): Gear {
  const b = o.prevState && o.prevState !== o.state ? smoothstep(0, 1, o.blend ?? 1) : 1;
  const a = FEEL[o.prevState ?? o.state];
  const z = FEEL[o.state];
  const f = (k: keyof Feel) => lerp(a[k], z[k], b);
  const t = o.reduced ? 0 : o.time;
  const calm = 1 - 0.8 * (o.quiet ?? 0);
  const xs = o.pts.map((p) => p.x);
  const ys = o.pts.map((p) => p.y);
  const [x0, x1, y0, y1] = [Math.min(...xs), Math.max(...xs), Math.min(...ys), Math.max(...ys)];
  const cx = (x0 + x1) / 2;
  const cy = (y0 + y1) / 2;
  const hw = (x1 - x0) / 2;
  const hh = (y1 - y0) / 2;
  // 2.5D 시선 패럴랙스(eyes.ts 부호: pitch > 0이 위쪽 -y, roll > 0이 시계 방향)
  const gaze = o.gaze ?? { yaw: 0, pitch: 0, roll: 0 };
  const gx = Math.sin((gaze.yaw * Math.PI) / 180);
  const frontY = -Math.sin((gaze.pitch * Math.PI) / 180);
  const rollRad = ((gaze.roll * Math.PI) / 180) * 0.45;
  // 귀: 통통한 뿌리 원 + 조금 작은 끝 원으로 길쭉하게(2026-12-03 소유자: 더 통통하고 길게)
  const angs: number[] = [];
  const innerEars: Gear["innerEars"] = [];
  const ears = [-1, 1].flatMap((side, i) => {
    const wob = o.reduced ? 0 : f("sway") * calm * Math.sin(t * f("hz") + i * 1.7) + boing(o.pokeAge === undefined ? undefined : o.pokeAge - i * 0.07);
    const ang = f("ang") + (side > 0 ? f("tilt") : 0) + wob;
    angs.push(ang);
    // 두 귀는 나란히 곧게 서서(1자) 가운데서 맞붙는다. 머리 뒤쪽이라 시선과 반대 방향으로 살짝 패럴랙스
    const ax = cx + side * 0.38 * hw - 0.07 * gx * hw;
    const ay = cy - 0.6 * hh + 0.05 * frontY * hh + side * Math.sin(rollRad * 0.6) * 0.22 * hh;
    const at = (d: number, r: number) => ({ x: ax + side * d * hh * Math.sin(ang), y: ay - d * hh * Math.cos(ang), r: r * hw });
    const mid = at(0.48, 0);
    innerEars.push({ x: mid.x, y: mid.y, rx: 0.14 * hw, ry: 0.24 * hh, deg: (side * ang * 180) / Math.PI });
    return [at(0.36, 0.42), at(0.62, 0.4)];
  });
  // 꼬리: 몸 아래 오른쪽 안에서 나와 바깥으로 뻗다가 위로 말린다. 흔들림은 뿌리에서 끝으로 늦게 전해진다(물결)
  const wag = o.reduced ? 0 : f("wag") * calm;
  const tail: MetaballOrb[] = [];
  let px = cx + (0.62 - 0.08 * gx) * hw;
  let py = cy + 0.58 * hh;
  const seg = 0.12 * hw;
  for (let k = 0; k < 6; k++) {
    const s = k / 5;
    const th = f("tail") - f("curl") * s * s + wag * Math.sin(t * f("wagHz") - s * 2) * s + boing(o.pokeAge === undefined ? undefined : o.pokeAge - 0.05 - s * 0.1) * s;
    if (k) {
      px += seg * Math.cos(th);
      py += seg * Math.sin(th);
    }
    tail.push({ x: px, y: py, r: (k === 5 ? 0.17 : 0.075) * hw, k: k === 5 ? 6 : 3 });
  }
  // 귀덮개와 머리띠: 시선 방향으로 살짝 따라가며 먼 쪽 귀덮개는 좁아진다(2.5D 원근)
  const cups = [-1, 1].map((side) => ({
    x: cx + side * 0.97 * hw + 0.08 * gx * hw,
    y: cy + 0.08 * hh + 0.1 * frontY * hh + side * Math.sin(rollRad) * 0.32 * hw,
    rx: 0.2 * hw * (1 - side * 0.14 * gx),
    ry: 0.33 * hh,
  }));
  const [lc, rc] = cups as [Gear["cups"][0], Gear["cups"][0]];
  const apexY = cy - 1.32 * hh + 0.1 * frontY * hh;
  const rollY = Math.sin(rollRad) * 0.25 * hw;
  const band = `M${n(lc.x - 0.02 * hw)} ${n(lc.y - 0.2 * hh)}C${n(cx - 1.06 * hw + 0.06 * gx * hw)} ${n(apexY - rollY)} ${n(cx + 1.06 * hw + 0.06 * gx * hw)} ${n(apexY + rollY)} ${n(rc.x + 0.02 * hw)} ${n(rc.y - 0.2 * hh)}`;
  const glow = clamp(f("glow") * (1 - f("pulse") + f("pulse") * (0.5 + 0.5 * Math.sin(t * 3.2))), 0, 1);
  return { ears, innerEars, tail, seam: earSeam(ears, cx, y0, hh, gx, angs[1]! - angs[0]!, hw), band, bandW: 0.13 * hw, cups, glow };
}

const n = (v: number) => Math.round(v * 100) / 100;

/**
 * 헤드셋 SVG(몸·귀 위, 눈과 같은 층). 2026-12-03 소유자 "헤드셋 퀄리티가 떨어진다" → 부품으로 나눠 그린다:
 * 머리띠(아래 쿠션 + 위 껍데기 + 윗면 빛), 금속 슬라이더, 귀덮개(얼굴 쪽 쿠션 + 바깥 껍데기 + 테두리 빛 + 위쪽 광택 + 불빛).
 * 색은 헤드셋 토큰 하나에 흰색·검은색을 얇게 겹쳐 만든다. detail이 아니면(작은 크기) 머리띠와 귀덮개 모양만. id: 그라디언트 이름
 */
export function renderHeadsetMarkup(g: Gear, gear: string, ledFill: string, minStroke: number, detail: boolean, id: string): string {
  const w = Math.max(g.bandW, minStroke);
  const line = (extra: string, width: number, style: string) => `<path d="${g.band}"${extra} ${style} stroke-width="${n(width)}" stroke-linecap="round" fill="none"/>`;
  if (!detail) return line("", w, `style="stroke:${gear}"`) + g.cups.map((c) => `<ellipse cx="${n(c.x)}" cy="${n(c.y)}" rx="${n(c.rx)}" ry="${n(c.ry)}" style="fill:${gear}"/>`).join("");
  const defs =
    `<defs><radialGradient id="${id}-shell" cx="0.36" cy="0.28" r="0.85"><stop offset="0" stop-color="white" stop-opacity="0.26"/><stop offset="0.45" stop-color="white" stop-opacity="0.04"/><stop offset="1" stop-color="black" stop-opacity="0.35"/></radialGradient>` +
    `<linearGradient id="${id}-metal" x1="0" y1="0" x2="1" y2="0"><stop offset="0" stop-color="black" stop-opacity="0.2"/><stop offset="0.45" stop-color="white" stop-opacity="0.55"/><stop offset="1" stop-color="black" stop-opacity="0.3"/></linearGradient></defs>`;
  // 머리띠: 아래(안쪽)에 쿠션이 살짝 보이고, 위 껍데기 윗면에 빛
  const band =
    line(` transform="translate(0 ${n(w * 0.42)})"`, w * 0.8, `style="stroke:${gear}"`) +
    line(` transform="translate(0 ${n(w * 0.42)})"`, w * 0.8, `stroke="black" stroke-opacity="0.3"`) +
    line("", w, `style="stroke:${gear}"`) +
    line(` transform="translate(0 ${n(-w * 0.22)})"`, w * 0.3, `stroke="white" stroke-opacity="0.24"`);
  const cups = g.cups
    .map((c, i) => {
      const side = i ? 1 : -1;
      const sx = c.x + side * c.rx * 0.18; // 껍데기는 바깥으로, 쿠션은 얼굴 쪽으로
      const top = c.y - c.ry;
      const lx = sx + side * c.rx * 0.32;
      const ly = c.y + c.ry * 0.42;
      return (
        // 금속 슬라이더: 머리띠 각도에 맞춰 안쪽으로 살짝 기울여 귀덮개 위로 연결
        [`style="fill:var(--tact-muted)"`, `fill="url(#${id}-metal)"`]
          .map((f) => `<rect x="${n(sx - c.rx * 0.2)}" y="${n(top - c.ry * 0.42)}" width="${n(c.rx * 0.4)}" height="${n(c.ry * 0.6)}" rx="${n(c.rx * 0.12)}" transform="rotate(${n(side * -10)} ${n(sx)} ${n(top)})" ${f}/>`)
          .join("") +
        // 얼굴 쪽 쿠션(가죽): 껍데기보다 조금 작고 어둡다
        `<ellipse cx="${n(c.x - side * c.rx * 0.42)}" cy="${n(c.y)}" rx="${n(c.rx * 0.62)}" ry="${n(c.ry * 0.92)}" style="fill:${gear}"/>` +
        `<ellipse cx="${n(c.x - side * c.rx * 0.42)}" cy="${n(c.y)}" rx="${n(c.rx * 0.62)}" ry="${n(c.ry * 0.92)}" fill="black" opacity="0.28"/>` +
        // 바깥 껍데기 + 입체 그라디언트 + 테두리 빛(다크 배경에서도 윤곽이 살아난다)
        `<ellipse cx="${n(sx)}" cy="${n(c.y)}" rx="${n(c.rx)}" ry="${n(c.ry)}" style="fill:${gear}"/>` +
        `<ellipse cx="${n(sx)}" cy="${n(c.y)}" rx="${n(c.rx)}" ry="${n(c.ry)}" fill="url(#${id}-shell)"/>` +
        `<ellipse cx="${n(sx)}" cy="${n(c.y)}" rx="${n(c.rx * 0.82)}" ry="${n(c.ry * 0.86)}" fill="none" stroke="white" stroke-opacity="0.18" stroke-width="${n(c.rx * 0.09)}"/>` +
        // 귀덮개 상태 불빛: 36·56px에서도 읽히는 크기와 은은한 후광
        (g.glow > 0.02
          ? (g.glow > 0.25 ? `<circle cx="${n(lx)}" cy="${n(ly)}" r="${n(c.rx * 0.36)}" style="fill:${ledFill}" opacity="${n(0.28 * g.glow)}"/>` : "") +
            `<circle cx="${n(lx)}" cy="${n(ly)}" r="${n(c.rx * 0.19)}" style="fill:${ledFill}" opacity="${n(0.4 + 0.6 * g.glow)}"/>`
          : "")
      );
    })
    .join("");
  return defs + band + cups;
}

/** 볼: 두 눈 아래 바깥쪽의 옅은 빛깔. 좌우는 눈 인덱스(또는 side)로 고정해 시선이 크게 돌아도 뒤집히지 않는다. error에는 없다 */
export function renderCheeksMarkup(eyes: { x: number; y: number; alpha: number; side?: -1 | 1 }[], scale: number): string {
  return eyes
    .map((e, i) => {
      if (e.alpha <= 0.02) return "";
      const out = e.side ?? (i === 0 ? -1 : 1);
      return `<ellipse cx="${n(e.x + out * 0.19 * scale)}" cy="${n(e.y + 0.34 * scale)}" rx="${n(0.115 * scale)}" ry="${n(0.062 * scale)}" style="fill:var(--tact-cheek)" opacity="${n(0.55 * e.alpha)}"/>`;
    })
    .join("");
}

/** 엔진 눈의 중심(matrix의 이동 값)과 투명도 */
export const eyeCenters = (eyes: { matrix: string; alpha: number }[]) =>
  eyes.map((e) => {
    const m = (e.matrix.match(/-?\d+(\.\d+)?/g) ?? []).map(Number);
    return { x: m[4] ?? 0, y: m[5] ?? 0, alpha: e.alpha };
  });

/**
 * 눈(평평한 검은 알약). 눈꺼풀은 몸 색으로 덮지 않고 마스크로 눈을 깎는다(털로 칠한 몸과 평면 색이 어긋나 떠 보였다).
 * 2026-12-03: 3D 구슬 눈을 해 봤으나 소유자가 되돌렸다(평평한 알약 + 크게)
 */
export function renderEye(d: string, transform: string, opacity: number, eyeFill: string, lidPaths: string, id: string): string {
  const eye = `<path d="${d}" style="fill:${eyeFill}"/>`;
  if (!lidPaths) return `<g transform="${transform}" opacity="${n(opacity)}">${eye}</g>`;
  return (
    `<defs><mask id="${id}-m" maskUnits="userSpaceOnUse" x="-300" y="-300" width="600" height="600"><path d="${d}" fill="white"/><g fill="black">${lidPaths}</g></mask></defs>` +
    `<g transform="${transform}" opacity="${n(opacity)}"><g mask="url(#${id}-m)">${eye}</g></g>`
  );
}
