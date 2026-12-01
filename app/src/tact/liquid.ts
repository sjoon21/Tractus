// 액체 택트의 몸: WebGL2 레이마칭(components/ui/tact-liquid.tsx가 쓴다).
// 리서치(2026-12-01): three.js 없이 전체 화면 삼각형 하나 + 조각 셰이더. 몸은 타원체 하나 + 방울 구들을 smooth-min(IQ 다항식)으로 잇는다.
// 정사영이라 실루엣은 z=0 평면의 거리장으로 바로 안티에일리어싱하고, 안쪽에서만 z를 레이마칭해 노멀을 얻는다.
// 빛: 감싸는 확산광, 넓은·좁은 반사광, 프레넬 가장자리(glow 색), 위쪽 하늘 반사, 빛이 빠져나가는 아래쪽 투과광, 바닥 그림자.
// 뷰박스 단위(−150..150, y 아래)로 계산한다. 눈은 그 위에 SVG로 얹는다.

export type Scene = { body: [cx: number, cy: number, rx: number, ry: number]; orbs: [x: number, y: number, r: number][]; melt: number; error: boolean };
export type Liquid = { draw: (s: Scene, error: boolean) => void; dispose: () => void };

const MAX_ORBS = 12;
const SPAN = 300;

const VS = `#version 300 es
void main(){ vec2 p = vec2(gl_VertexID == 1 ? 3. : -1., gl_VertexID == 2 ? 3. : -1.); gl_Position = vec4(p, 0., 1.); }`;

const FS = `#version 300 es
precision highp float;
uniform vec2 uRes;
uniform vec4 uBody;
uniform vec3 uOrbs[${MAX_ORBS}];
uniform int uCount;
uniform float uK;
uniform vec3 uBase;
uniform vec3 uGlow1;
uniform vec3 uGlow2;
out vec4 o;

float smin(float a, float b, float k){ float h = max(k - abs(a - b), 0.) / k; return min(a, b) - h * h * k * .25; }
float ellipsoid(vec3 p, vec3 r){ float k0 = length(p / r); float k1 = length(p / (r * r)); return k0 * (k0 - 1.) / k1; }
float map(vec3 p){
  vec3 r = vec3(uBody.z, uBody.w, min(uBody.z, uBody.w) * .92);
  float d = ellipsoid(p - vec3(uBody.xy, 0.), r);
  for (int i = 0; i < ${MAX_ORBS}; i++) { if (i >= uCount) break; d = smin(d, length(p - vec3(uOrbs[i].xy, 0.)) - uOrbs[i].z, uK); }
  return d;
}
vec3 normalAt(vec3 p){
  vec2 e = vec2(.4, 0.);
  return normalize(vec3(map(p + e.xyy) - map(p - e.xyy), map(p + e.yxy) - map(p - e.yxy), map(p + e.yyx) - map(p - e.yyx)));
}
void main(){
  float px = ${SPAN}. / uRes.x;
  vec2 q = (gl_FragCoord.xy / uRes - .5) * ${SPAN}.;
  vec2 p = vec2(q.x, -q.y);
  float d2 = map(vec3(p, 0.));
  float cov = clamp(.5 - d2 / px, 0., 1.);
  // floor shadow: flat ellipse under the body
  float footY = uBody.y + uBody.w + 6.;
  vec2 sq = (p - vec2(uBody.x, footY)) / vec2(uBody.z * .7, 6.);
  float sh = .16 * exp(-dot(sq, sq) * 1.6);
  if (cov <= 0.) { o = vec4(0., 0., 0., sh); return; }
  float t = 0.;
  vec3 ro = vec3(p, 140.);
  for (int i = 0; i < 64; i++) { float d = map(ro - vec3(0., 0., t)); if (d < .05) break; t += max(d, .2); if (t > 280.) break; }
  vec3 pos = ro - vec3(0., 0., t);
  vec3 n = normalAt(pos);
  n.y = -n.y; // flip to screen-up for lighting (light from the upper left)
  vec3 L = normalize(vec3(-.55, .72, .42));
  vec3 V = vec3(0., 0., 1.);
  vec3 H = normalize(L + V);
  float wrap = clamp((dot(n, L) + .55) / 1.55, 0., 1.);
  vec3 col = uBase * (.5 + .62 * wrap);
  float fres = pow(1. - clamp(n.z, 0., 1.), 2.6);
  col += uGlow2 * fres * .28;
  vec3 R = reflect(-V, n);
  col += vec3(1.) * smoothstep(.1, .9, R.y) * fres * .35;
  // transmitted light leaving toward the lower right
  col += uGlow1 * pow(clamp(dot(n, -L) * .5 + .5, 0., 1.), 4.) * .22;
  col += vec3(1.) * pow(max(dot(n, H), 0.), 14.) * .14;
  col += vec3(1.) * pow(max(dot(n, H), 0.), 140.) * .8;
  col = clamp(col, 0., 1.);
  float a = cov;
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
  const loc = { res: u("uRes"), body: u("uBody"), orbs: u("uOrbs"), count: u("uCount"), k: u("uK"), base: u("uBase"), g1: u("uGlow1"), g2: u("uGlow2") };
  gl.uniform2f(loc.res, canvas.width, canvas.height);
  const orbBuf = new Float32Array(MAX_ORBS * 3);
  let theme = "";
  let colors = { tact: rgb("#7c3aed"), muted: rgb("#666"), g1: rgb("#a78bfa"), g2: rgb("#60a5fa") };

  return {
    draw(s, error) {
      // 라이트·다크를 바꾸면 색을 다시 읽는다
      const now = `${document.documentElement.dataset.theme ?? ""}${matchMedia("(prefers-color-scheme: dark)").matches}`;
      if (now !== theme) {
        theme = now;
        colors = { tact: rgb(cssVar("--tact")), muted: rgb(cssVar("--tact-muted")), g1: rgb(cssVar("--tact-glow-1")), g2: rgb(cssVar("--tact-glow-2")) };
      }
      const n = Math.min(MAX_ORBS, s.orbs.length);
      orbBuf.fill(0);
      s.orbs.slice(0, n).forEach((o, i) => orbBuf.set(o, i * 3));
      gl.viewport(0, 0, canvas.width, canvas.height);
      gl.clearColor(0, 0, 0, 0);
      gl.clear(gl.COLOR_BUFFER_BIT);
      gl.uniform4f(loc.body, ...s.body);
      gl.uniform3fv(loc.orbs, orbBuf);
      gl.uniform1i(loc.count, n);
      // 녹을수록 더 끈적하게 잇는다
      gl.uniform1f(loc.k, 16 + 14 * s.melt);
      gl.uniform3f(loc.base, ...(error ? colors.muted : colors.tact));
      gl.uniform3f(loc.g1, ...colors.g1);
      gl.uniform3f(loc.g2, ...colors.g2);
      gl.drawArrays(gl.TRIANGLES, 0, 3);
    },
    dispose() {
      canvas.removeEventListener("webglcontextlost", lost);
      gl.getExtension("WEBGL_lose_context")?.loseContext();
    },
  };
}
