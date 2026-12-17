import { useCallback, useEffect, useRef, useState } from "react";
import { errText } from "../api";
import { t } from "../i18n";
import { parseRate } from "../lib";
import { releaseVoiceBoost, setPlaybackVolume, setVoiceBoost, voiceBoostSupported } from "../voice";

const RATE_KEY = "tractus.playbackRate";
const VOLUME_KEY = "tractus.volume";
const readVolume = () => {
  try {
    const v = Number(localStorage.getItem(VOLUME_KEY) ?? "1");
    return Number.isFinite(v) ? Math.min(1, Math.max(0, v)) : 1;
  } catch {
    return 1;
  }
};
const readRate = () => {
  try {
    return parseRate(localStorage.getItem(RATE_KEY));
  } catch {
    return 1;
  }
};

export function usePlayback(audioPath: string | null | undefined) {
  const audio = useRef<HTMLAudioElement>(null);
  const [pos, setT] = useState(0);
  const [duration, setDuration] = useState(0);
  const [playing, setPlaying] = useState(false);
  const [follow, setFollow] = useState(true);
  const [audioError, setAudioError] = useState<string | null>(null);

  const stopAt = useRef<number | null>(null);
  const seekTo = useCallback((sec: number, play = true) => {
    stopAt.current = null;
    const a = audio.current;
    const to = Math.max(0, Math.min(sec, a && Number.isFinite(a.duration) ? a.duration : Infinity));
    setT(to);
    setFollow(true);
    if (!a) return;
    a.currentTime = to;
    if (play) void a.play().catch(() => {});
  }, []);
  const playClip = useCallback(
    (start: number, end: number) => {
      seekTo(start, true);
      stopAt.current = end;
      setFollow(false);
    },
    [seekTo],
  );

  const [rate, setRate] = useState(readRate);
  useEffect(() => {
    const a = audio.current;
    if (a) {
      a.defaultPlaybackRate = rate;
      a.playbackRate = rate;
      a.preservesPitch = true;
    }
    try {
      localStorage.setItem(RATE_KEY, String(rate));
    } catch {
    }
  }, [rate, audioPath]);

  const [volume, setVolume] = useState(readVolume);
  const [muted, setMuted] = useState(false);
  useEffect(() => {
    if (audio.current) setPlaybackVolume(audio.current, muted ? 0 : volume);
    try {
      localStorage.setItem(VOLUME_KEY, String(volume));
    } catch {
    }
  }, [volume, muted, audioPath]);

  const [skip, setSkip] = useState(false);
  const [saved, setSaved] = useState(0);

  const [voice, setVoice] = useState(false);
  const [voiceError, setVoiceError] = useState<string | null>(voiceBoostSupported() ? null : t("이 환경에서는 ‘목소리 선명하게’를 쓸 수 없습니다"));
  const toggleVoice = () => {
    const a = audio.current;
    if (!a || voiceError) return;
    try {
      setVoiceBoost(a, !voice);
      setVoice(!voice);
    } catch (e) {
      setVoiceError(t("‘목소리 선명하게’를 켜지 못했습니다: {error}", { error: errText(e) }));
    }
  };
  useEffect(() => {
    const a = audio.current;
    return () => void (a && releaseVoiceBoost(a));
  }, [audioPath]);

  return { audio, stopAt, playClip, pos, setT, duration, setDuration, playing, setPlaying, follow, setFollow, audioError, setAudioError, seekTo, rate, setRate, volume, setVolume, muted, setMuted, skip, setSkip, saved, setSaved, voice, voiceError, toggleVoice };
}

export type Playback = ReturnType<typeof usePlayback>;
