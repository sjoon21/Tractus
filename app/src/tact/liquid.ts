// 액체 택트의 몸: WebGL2 레이마칭(components/ui/tact-liquid.tsx가 쓴다).
// 리서치(2026-12-01): three.js 없이 전체 화면 삼각형 하나 + 조각 셰이더. 몸은 타원체 하나 + 방울 구들을 smooth-min(IQ 다항식)으로 잇는다.
// 정사영이라 실루엣은 z=0 평면의 거리장으로 바로 안티에일리어싱하고, 안쪽에서만 z를 레이마칭해 노멀을 얻는다.
// 재질(2026-12-03 컨셉 이미지 기반): 검은기 0% 코랄~캔디핑크 폼폼 인형. 각 귀·몸 중심에서 퍼지는 방사형 털 결, 골짜기 코랄 음영, 전방향 밀키핑크 벨벳 가장자리, 먹선 없음.
// 뷰박스 단위(−104..104, −116..92; 1.5배 캔버스는 SPAN 312, 중심 y = −12)로 계산한다. 눈은 그 위에 SVG로 얹는다.

export type Scene = { body: [cx: number, cy: number, rx: number, ry: number]; rot: number; orbs: [x: number, y: number, r: number, k?: number][]; cssSize: number };
export type Liquid = { draw: (s: Scene, error: boolean) => void; dispose: () => void };

const MAX_ORBS = 12; // 귀 4 + 꼬리 6
const VIEW = 208;
const SPAN = VIEW * 1.5;

const VS = `#version 300 es
void main(){ vec2 p = vec2(gl_VertexID == 1 ? 3. : -1., gl_VertexID == 2 ? 3. : -1.); gl_Position = vec4(p, 0., 1.); }`;

const FS = `#version 300 es
precision highp float;
uniform vec2 uRes;
uniform vec4 uBody;
uniform float uRot;
uniform float uPx;
uniform vec4 uOrbs[${MAX_ORBS}];
uniform int uCount;
uniform float uK;
uniform vec3 uBase;
uniform vec3 uShade;
uniform vec3 uLit;
out vec4 o;

vec2 toLocal(vec2 v){ float c = cos(uRot), s = sin(uRot); return vec2(v.x * c + v.y * s, -v.x * s + v.y * c); }
float smin(float a, float b, float k){ float h = max(k - abs(a - b), 0.) / k; return min(a, b) - h * h * k * .25; }
float ellipsoid(vec3 p, vec3 r){ float k0 = length(p / r); float k1 = length(p / (r * r)); return k0 * (k0 - 1.) / k1; }
float bodyDist(vec3 p){
  vec2 lp = toLocal(p.xy - uBody.xy);
  // soft-drop plush silhouette: slightly narrower forehead, fuller lower cheeks/belly
  float taper = 1. + .085 * clamp(lp.y / max(uBody.w, 1.), -1., 1.);
  vec3 r = vec3(uBody.z * taper, uBody.w, min(uBody.z, uBody.w) * .92);
  return ellipsoid(vec3(lp, p.z), r);
}
float map(vec3 p){
  float d = bodyDist(p);
  for (int i = 0; i < ${MAX_ORBS}; i++) { if (i >= uCount) break; d = smin(d, length(p - vec3(uOrbs[i].xy, 0.)) - uOrbs[i].z, uOrbs[i].w > 0. ? uOrbs[i].w : uK); }
  return d;
}
vec3 normalAt(vec3 p){
  vec2 e = vec2(.4, 0.);
  return normalize(vec3(map(p + e.xyy) - map(p - e.xyy), map(p + e.yxy) - map(p - e.yxy), map(p + e.yyx) - map(p - e.yyx)));
}
float hash(vec2 p){ p = fract(p * vec2(123.34, 456.21)); p += dot(p, p + 45.32); return fract(p.x * p.y); }
float vnoise(vec2 p){ vec2 i = floor(p); vec2 f = fract(p); f = f * f * (3. - 2. * f);
  return mix(mix(hash(i), hash(i + vec2(1, 0)), f.x), mix(hash(i + vec2(0, 1)), hash(i + vec2(1, 1)), f.x), f.y); }
// short plush tufts flowing out from a local center (zero atan branch seam): the flow is cut into staggered rows,
// each row reshuffles its strands so tufts start and stop, darker at the root and lighter at the tip
float strandFrom(vec2 c){
  float r = length(c);
  vec2 dir = c / max(r, .001);
  float rr = r / 9. + vnoise(dir * 23. + 3.1) * 1.4 + vnoise(dir * 7. + 8.3) * .8;
  float row = floor(rr);
  float f = fract(rr);
  vec2 off = vec2(hash(vec2(row, 1.7)), hash(vec2(row, 9.1))) * 40.;
  float s = vnoise(dir * 22. + off + f * .4) * .5 + vnoise(dir * 46. + off * 1.3 + 5.7) * .5;
  return clamp(s * mix(.6, 1.2, smoothstep(0., .85, f)), 0., 1.);
}
void main(){
  float px = uPx;
  vec2 q = (gl_FragCoord.xy / uRes - .5) * ${SPAN}.;
  vec2 p = vec2(q.x, -q.y - 12.);
  vec2 bp = toLocal(p - uBody.xy);
  // evaluate smooth-min distance, valley crease AO, and the fur origin (crown for the body, own center for each pom-pom)
  float db = bodyDist(vec3(p, 0.));
  float bestD = db;
  // body fur flows down from a crown whorl at the top of the head (hidden under the ears), not from the face center
  vec2 furC = bp + vec2(0., uBody.w * 1.1);
  float dAcc = db;
  float crease = 0.;
  for (int i = 0; i < ${MAX_ORBS}; i++) {
    if (i >= uCount) break;
    float di = length(p - uOrbs[i].xy) - uOrbs[i].z;
    float ki = uOrbs[i].w > 0. ? uOrbs[i].w : uK;
    float h = max(ki - abs(dAcc - di), 0.) / ki;
    crease = max(crease, h * h);
    dAcc = min(dAcc, di) - h * h * ki * .25;
    if (di < bestD) { bestD = di; furC = p - uOrbs[i].xy; }
  }
  float d2 = dAcc;
  float strand = strandFrom(furC);
  // fluffy pom-pom silhouette edge with fine strands feathering outward (no dark cartoon outline)
  float hair = 2.8 * mix(strand, vnoise(bp * .45), .2);
  float cov = clamp(.5 - (d2 - hair) / max(px * 1.4, 2.2), 0., 1.) * smoothstep(7., 0., d2);
  float footY = uBody.y + uBody.w + 6.;
  vec2 sq = (p - vec2(uBody.x, footY)) / vec2(uBody.z * .75, 7.);
  float sh = .08 * exp(-dot(sq, sq) * 1.5);
  if (cov <= 0.) { o = vec4(0., 0., 0., sh); return; }
  float t = 0.;
  vec3 ro = vec3(p, 140.);
  for (int i = 0; i < 64; i++) { float d = map(ro - vec3(0., 0., t)); if (d < .05) break; t += max(d, .2); if (t > 280.) break; }
  vec3 pos = ro - vec3(0., 0., t);
  vec3 n = d2 > 0. ? normalize(vec3(normalAt(vec3(p, 0.)).xy, .05)) : normalAt(pos);
  n.y = -n.y;
  // subsurface candy-plush ramp: warm coral shade -> candy pink base -> milky pink rim (zero black)
  vec3 L = normalize(vec3(.32, .42, .85));
  float wrap = clamp((dot(n, L) + .85) / 1.85, 0., 1.);
  vec3 col = mix(mix(uShade, uBase, .42), uBase, wrap);
  // radial plush fur tufts across body and pom-pom ears
  float tuft = mix(strand, vnoise(bp * 1.15), .25);
  col = mix(mix(col, uShade, .28), mix(col, uLit, .36), tuft);
  // warm coral ambient occlusion in ear-to-ear and ear-to-head valleys
  col = mix(col, uShade, clamp(crease * .5, 0., .55));
  // bright fuzzy velvet rim wrapping all sides including the bottom edge
  float graze = 1. - clamp(n.z, 0., 1.);
  float tip = smoothstep(-1.5, hair, d2);
  col = mix(col, uLit, clamp(pow(graze, 1.6) * .52 + tip * .38, 0., .85));
  col = clamp(col, 0., 1.);
  float a = cov * (1. - .32 * tip);
  o = vec4(col * a, a) + vec4(0., 0., 0., sh) * (1. - a);
}`;

/** CSS 색(oklch 등 무엇이든)을 0..1 RGB로: 1px 캔버스에 칠해 읽는다 */
function rgb(css: string): [number, number, number] {
  const c = document.createElement("canvas").getContext("2d");
  if (!c) return [0.5, 0.3, 0.9];
  c.fillStyle = css;
  c.fillRect(0, 0, 1, 1);
  const d = c.getImageData(0, 0, 1, 1).data;
  return [d[0]! / 255, d[1]! / 255, d[2]! / 255];
}
const cssVar = (name: string) => getComputedStyle(document.documentElement).getPropertyValue(name).trim();

/** cssSize: 캔버스 CSS 크기(px). WebGL2가 없거나 셰이더가 실패하면 null, 나중에 컨텍스트를 잃으면 onLost(그때는 SVG로 그린다) */
export function createLiquid(canvas: HTMLCanvasElement, cssSize: number, onLost?: () => void): Liquid | null {
  const dpr = Math.min(2, window.devicePixelRatio || 1);
  canvas.width = canvas.height = Math.round(cssSize * dpr);
  const gl = canvas.getContext("webgl2", { premultipliedAlpha: true, alpha: true, antialias: false });
  if (!gl) return null;
  const lost = (e: Event) => {
    e.preventDefault();
    onLost?.();
  };
  canvas.addEventListener("webglcontextlost", lost);
  const sh = (type: number, src: string) => {
    const s = gl.createShader(type)!;
    gl.shaderSource(s, src);
    gl.compileShader(s);
    if (!gl.getShaderParameter(s, gl.COMPILE_STATUS)) throw new Error(gl.getShaderInfoLog(s) ?? "shader");
    return s;
  };
  let prog: WebGLProgram;
  try {
    prog = gl.createProgram()!;
    gl.attachShader(prog, sh(gl.VERTEX_SHADER, VS));
    gl.attachShader(prog, sh(gl.FRAGMENT_SHADER, FS));
    gl.linkProgram(prog);
    if (!gl.getProgramParameter(prog, gl.LINK_STATUS)) throw new Error(gl.getProgramInfoLog(prog) ?? "link");
  } catch (e) {
    console.error("[tact-gl]", e);
    return null;
  }
  gl.useProgram(prog);
  const u = (n: string) => gl.getUniformLocation(prog, n);
  const loc = { res: u("uRes"), body: u("uBody"), rot: u("uRot"), px: u("uPx"), orbs: u("uOrbs"), count: u("uCount"), k: u("uK"), base: u("uBase"), shade: u("uShade"), lit: u("uLit") };
  gl.uniform2f(loc.res, canvas.width, canvas.height);
  const orbBuf = new Float32Array(MAX_ORBS * 4);
  let theme = "";
  let colors = {
    tact: rgb("#fc7b9b"),
    shade: rgb("#f05273"),
    lit: rgb("#ffb6ce"),
    muted: rgb("#b0b0ba"),
    shadeMuted: rgb("#8a8a96"),
    litMuted: rgb("#dcdce4"),
  };

  return {
    draw(s, error) {
      // 라이트·다크를 바꾸면 색을 다시 읽는다
      const now = `${document.documentElement.dataset.theme ?? ""}${matchMedia("(prefers-color-scheme: dark)").matches}`;
      if (now !== theme) {
        theme = now;
        colors = {
          tact: rgb(cssVar("--tact")),
          shade: rgb(cssVar("--tact-shade")),
          lit: rgb(cssVar("--tact-lit")),
          muted: rgb(cssVar("--tact-muted")),
          shadeMuted: rgb(cssVar("--tact-shade-muted")),
          litMuted: rgb(cssVar("--tact-lit-muted")),
        };
      }
      const n = Math.min(MAX_ORBS, s.orbs.length);
      orbBuf.fill(0);
      s.orbs.slice(0, n).forEach((o, i) => orbBuf.set([o[0], o[1], o[2], o[3] ?? 0], i * 4));
      gl.viewport(0, 0, canvas.width, canvas.height);
      gl.clearColor(0, 0, 0, 0);
      gl.clear(gl.COLOR_BUFFER_BIT);
      gl.uniform4f(loc.body, ...s.body);
      gl.uniform1f(loc.rot, s.rot);
      gl.uniform1f(loc.px, VIEW / (Math.max(s.cssSize, 1) * dpr));
      gl.uniform4fv(loc.orbs, orbBuf);
      gl.uniform1i(loc.count, n);
      gl.uniform1f(loc.k, 16);
      gl.uniform3f(loc.base, ...(error ? colors.muted : colors.tact));
      gl.uniform3f(loc.shade, ...(error ? colors.shadeMuted : colors.shade));
      gl.uniform3f(loc.lit, ...(error ? colors.litMuted : colors.lit));
      gl.drawArrays(gl.TRIANGLES, 0, 3);
    },
    dispose() {
      canvas.removeEventListener("webglcontextlost", lost);
      gl.getExtension("WEBGL_lose_context")?.loseContext();
    },
  };
}
