// 액체 택트의 몸: WebGL2 레이마칭(components/ui/tact-liquid.tsx가 쓴다).
// 리서치(2026-12-01): three.js 없이 전체 화면 삼각형 하나 + 조각 셰이더. 몸은 타원체 하나 + 방울 구들을 smooth-min(IQ 다항식)으로 잇는다.
// 정사영이라 실루엣은 z=0 평면의 거리장으로 바로 안티에일리어싱하고, 안쪽에서만 z를 레이마칭해 노멀을 얻는다.
// 재질(2026-12-03, 소유자 요청 "털 인형 같은 2.5D"): 윤곽 밖으로 삐져나오는 털, 넓은 확산광·sheen·아래쪽 그늘·섬유 결, 바닥 그림자, 털 윤곽을 따라가는 만화풍 윤곽선(몸 색을 어둡게). 반사광은 없다.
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
uniform vec3 uLine;
out vec4 o;

vec2 toLocal(vec2 v){ float c = cos(uRot), s = sin(uRot); return vec2(v.x * c + v.y * s, -v.x * s + v.y * c); }
float smin(float a, float b, float k){ float h = max(k - abs(a - b), 0.) / k; return min(a, b) - h * h * k * .25; }
float ellipsoid(vec3 p, vec3 r){ float k0 = length(p / r); float k1 = length(p / (r * r)); return k0 * (k0 - 1.) / k1; }
float map(vec3 p){
  vec2 lp = toLocal(p.xy - uBody.xy);
  // soft-drop plush silhouette: slightly narrower forehead, fuller lower cheeks/belly
  float taper = 1. + .085 * clamp(lp.y / max(uBody.w, 1.), -1., 1.);
  vec3 r = vec3(uBody.z * taper, uBody.w, min(uBody.z, uBody.w) * .92);
  float d = ellipsoid(vec3(lp, p.z), r);
  for (int i = 0; i < ${MAX_ORBS}; i++) { if (i >= uCount) break; d = smin(d, length(p - vec3(uOrbs[i].xy, 0.)) - uOrbs[i].z, uOrbs[i].w > 0. ? uOrbs[i].w : uK); }
  return d;
}
vec3 normalAt(vec3 p){
  vec2 e = vec2(.4, 0.);
  return normalize(vec3(map(p + e.xyy) - map(p - e.xyy), map(p + e.yxy) - map(p - e.yxy), map(p + e.yyx) - map(p - e.yyx)));
}
// fur: noise over angle (strands) and radius (stretched along the strand), in body-local space so it moves with the body
float hash(vec2 p){ p = fract(p * vec2(123.34, 456.21)); p += dot(p, p + 45.32); return fract(p.x * p.y); }
float vnoise(vec2 p){ vec2 i = floor(p); vec2 f = fract(p); f = f * f * (3. - 2. * f);
  return mix(mix(hash(i), hash(i + vec2(1, 0)), f.x), mix(hash(i + vec2(0, 1)), hash(i + vec2(1, 1)), f.x), f.y); }
float fur(vec2 c){
  float ang = atan(c.y, c.x);
  float r = length(c);
  // ~160 strands around, long along the radius
  return vnoise(vec2(ang * 25.5, r * .18)) * .65 + vnoise(vec2(ang * 61., r * .45)) * .35;
}
void main(){
  float px = uPx;
  vec2 q = (gl_FragCoord.xy / uRes - .5) * ${SPAN}.;
  vec2 p = vec2(q.x, -q.y - 12.);
  vec2 bp = toLocal(p - uBody.xy);
  float d2 = map(vec3(p, 0.));
  // fuzzy rim: short strands so the toon outline reads as one line; softer noise on far ear/tail tips
  float hair = 1.8 * mix(fur(bp), vnoise(bp * .42), smoothstep(55., 95., length(bp)));
  float cov = clamp(.5 - (d2 - hair) / max(px, 2.4), 0., 1.) * smoothstep(7., 0., d2);
  float footY = uBody.y + uBody.w + 6.;
  vec2 sq = (p - vec2(uBody.x, footY)) / vec2(uBody.z * .75, 7.);
  float sh = .2 * exp(-dot(sq, sq) * 1.4);
  if (cov <= 0.) { o = vec4(0., 0., 0., sh); return; }
  float t = 0.;
  vec3 ro = vec3(p, 140.);
  for (int i = 0; i < 64; i++) { float d = map(ro - vec3(0., 0., t)); if (d < .05) break; t += max(d, .2); if (t > 280.) break; }
  vec3 pos = ro - vec3(0., 0., t);
  // pixels in the fur have no surface hit: use the nearest silhouette normal
  vec3 n = d2 > 0. ? normalize(vec3(normalAt(vec3(p, 0.)).xy, .05)) : normalAt(pos);
  n.y = -n.y;
  vec3 L = normalize(vec3(-.5, .7, .5));
  // plush (velvet): wide wrap diffuse, soft grazing sheen, darker underside, no specular
  float wrap = clamp((dot(n, L) + .8) / 1.8, 0., 1.);
  vec3 col = uBase * (.42 + .7 * wrap);
  float graze = 1. - clamp(n.z, 0., 1.);
  col += mix(uBase, vec3(1.), .55) * pow(graze, 2.) * .32 * (.4 + .6 * wrap);
  col *= mix(.72, 1., smoothstep(-.9, .2, n.y));
  // fiber grain in body-local space so fabric never slides across the body
  col *= .9 + .2 * vnoise(bp * 1.7) * vnoise(bp * .55 + 7.);
  float tip = smoothstep(-1., hair, d2);
  col = mix(col, mix(uBase, vec3(1.), .35), tip * .35);
  // thin toon outline along the fuzzy edge using --tact-line / --tact-line-muted (~0.7 CSS px on a 2x screen)
  float lw = 1.4 * px;
  float ink = smoothstep(-lw - px, -lw + px, d2 - hair);
  col = mix(col, uLine, ink);
  col = clamp(col, 0., 1.);
  float a = cov * mix(1. - .35 * tip, 1., ink);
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
  const loc = { res: u("uRes"), body: u("uBody"), rot: u("uRot"), px: u("uPx"), orbs: u("uOrbs"), count: u("uCount"), k: u("uK"), base: u("uBase"), line: u("uLine") };
  gl.uniform2f(loc.res, canvas.width, canvas.height);
  const orbBuf = new Float32Array(MAX_ORBS * 4);
  let theme = "";
  let colors = { tact: rgb("#f2709c"), muted: rgb("#8e8e96"), line: rgb("#5e1c3a"), lineMuted: rgb("#3f3f46") };

  return {
    draw(s, error) {
      // 라이트·다크를 바꾸면 색을 다시 읽는다
      const now = `${document.documentElement.dataset.theme ?? ""}${matchMedia("(prefers-color-scheme: dark)").matches}`;
      if (now !== theme) {
        theme = now;
        colors = { tact: rgb(cssVar("--tact")), muted: rgb(cssVar("--tact-muted")), line: rgb(cssVar("--tact-line")), lineMuted: rgb(cssVar("--tact-line-muted")) };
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
      gl.uniform3f(loc.line, ...(error ? colors.lineMuted : colors.line));
      gl.drawArrays(gl.TRIANGLES, 0, 3);
    },
    dispose() {
      canvas.removeEventListener("webglcontextlost", lost);
      gl.getExtension("WEBGL_lose_context")?.loseContext();
    },
  };
}
