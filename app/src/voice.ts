// Source: wavesurfer.js examples/webaudio.js (BSD-3-Clause)
// Quirk: CORS 헤더가 없는 media:// 응답에 crossOrigin을 붙이면 WKWebView가 재생하지 않는다.

const VOICE_GAIN = 1;

type Graph = { ctx: AudioContext; src: MediaElementAudioSourceNode; input: AudioNode; master: GainNode };
const graphs = new WeakMap<HTMLMediaElement, Graph>();

export const voiceBoostSupported = (): boolean => typeof AudioContext !== "undefined";

function graphFor(el: HTMLMediaElement): Graph {
  const had = graphs.get(el);
  if (had) return had;
  const ctx = new AudioContext();
  const src = ctx.createMediaElementSource(el);
  const master = new GainNode(ctx, { gain: el.muted ? 0 : el.volume });
  el.volume = 1;
  el.muted = false;
  master.connect(ctx.destination);
  const input = new BiquadFilterNode(ctx, { type: "highpass", frequency: 100 });
  input
    .connect(new BiquadFilterNode(ctx, { type: "peaking", frequency: 3000, Q: 1, gain: 4 }))
    .connect(new DynamicsCompressorNode(ctx, { threshold: -24, knee: 24, ratio: 4, attack: 0.003, release: 0.25 }))
    .connect(new GainNode(ctx, { gain: VOICE_GAIN }))
    .connect(master);
  const g = { ctx, src, input, master };
  graphs.set(el, g);
  return g;
}

export function setVoiceBoost(el: HTMLMediaElement, on: boolean): void {
  const g = graphFor(el);
  g.src.disconnect();
  g.src.connect(on ? g.input : g.master);
  void g.ctx.resume();
}

export function setPlaybackVolume(el: HTMLMediaElement, v: number): void {
  const g = graphs.get(el);
  if (g) g.master.gain.value = v;
  else el.volume = v;
}

export function resumeVoiceBoost(el: HTMLMediaElement): void {
  const g = graphs.get(el);
  if (g?.ctx.state === "suspended") void g.ctx.resume();
}

export function releaseVoiceBoost(el: HTMLMediaElement): void {
  const g = graphs.get(el);
  if (!g) return;
  graphs.delete(el);
  void g.ctx.close();
}
