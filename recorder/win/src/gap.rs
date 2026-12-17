// Quirk: Windows loopback은 아무것도 재생되지 않으면 표본을 보내지 않는다.
// Source: Yogurt (FrigadeHQ/yogurt, MIT, Copyright (c) 2026 Frigade) app/native/yogurt-audio-win/src/gap.rs

const AFTER: f64 = 100.0;
const MARGIN: f64 = 30.0;

pub struct GapFiller {
    end: f64,
    filled: bool,
}

impl GapFiller {
    pub fn new(start_ms: f64) -> GapFiller {
        GapFiller { end: start_ms, filled: false }
    }

    pub fn packet(&mut self, heard_ms: f64, frames: usize) -> usize {
        let skip = if self.filled { (((self.end - heard_ms) * 48.0).round().max(0.0) as usize).min(frames) } else { 0 };
        self.filled = false;
        self.end = self.end.max(heard_ms + frames as f64 / 48.0);
        skip
    }

    pub fn idle(&mut self, now_ms: f64) -> Option<(f64, usize)> {
        let upto = now_ms - MARGIN;
        if upto - self.end < AFTER {
            return None;
        }
        let frames = ((upto - self.end) * 48.0) as usize;
        let at = self.end;
        self.end += frames as f64 / 48.0;
        self.filled = true;
        Some((at, frames))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steady_audio_is_left_alone() {
        let mut g = GapFiller::new(0.0);
        for i in 0..100 {
            let jitter = if i % 2 == 0 { 0.4 } else { -0.4 };
            assert_eq!(g.packet(i as f64 * 10.0 + jitter, 480), 0);
            assert_eq!(g.idle(i as f64 * 10.0 + 20.0), None);
        }
    }

    #[test]
    fn quiet_time_becomes_silence_up_to_just_before_now() {
        let mut g = GapFiller::new(0.0);
        assert_eq!(g.idle(50.0), None);
        assert_eq!(g.idle(200.0), Some((0.0, 170 * 48)));
        assert_eq!(g.idle(250.0), None);
        assert_eq!(g.idle(400.0), Some((170.0, 200 * 48)));
    }

    #[test]
    fn audio_after_silence_skips_what_the_silence_covered() {
        let mut g = GapFiller::new(0.0);
        g.idle(1000.0).unwrap();
        assert_eq!(g.packet(960.0, 480), 480);
        assert_eq!(g.packet(970.0, 480), 0);
        let mut g = GapFiller::new(0.0);
        g.idle(1000.0).unwrap();
        assert_eq!(g.packet(985.0, 480), 0);
    }
}
