// Source: Yogurt (FrigadeHQ/yogurt, MIT, Copyright (c) 2026 Frigade) app/native/yogurt-audio-win/src/mix.rs

pub fn outputs(console: Option<String>, comms: Option<String>) -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    for id in [console, comms].into_iter().flatten() {
        if !v.contains(&id) {
            v.push(id);
        }
    }
    v
}

const GAP_FRAMES: i64 = 250 * 48;
const LAG_FRAMES: i64 = 1000 * 48;

#[derive(Default)]
struct Lane {
    start: i64,
    buf: Vec<f32>,
    started: bool,
}

impl Lane {
    fn end(&self) -> i64 {
        self.start + self.buf.len() as i64
    }
}

pub struct Mix {
    lanes: Vec<Lane>,
    out: Option<i64>,
}

impl Mix {
    pub fn new(n: usize) -> Mix {
        Mix { lanes: (0..n).map(|_| Lane::default()).collect(), out: None }
    }

    pub fn push(&mut self, lane: usize, samples: &[f32], heard_ms: f64) -> Option<(Vec<f32>, f64)> {
        let at = (heard_ms * 48.0).round() as i64;
        let out = *self.out.get_or_insert(at);
        let l = self.lanes.get_mut(lane)?;
        if !l.started {
            l.started = true;
            l.start = at.max(out);
            let skip = (out - at).clamp(0, samples.len() as i64) as usize;
            l.buf.extend_from_slice(&samples[skip..]);
        } else {
            if at - l.end() > GAP_FRAMES {
                l.buf.resize((at - l.start) as usize, 0.0);
            }
            l.buf.extend_from_slice(samples);
        }
        self.take()
    }

    fn take(&mut self) -> Option<(Vec<f32>, f64)> {
        let out = self.out?;
        let ends: Vec<i64> = self.lanes.iter().map(|l| if l.started { l.end() } else { out }).collect();
        let most = *ends.iter().max()?;
        let least = *ends.iter().min()?;
        let upto = least.max(most - LAG_FRAMES);
        if upto <= out {
            return None;
        }
        let n = (upto - out) as usize;
        let mut mixed = vec![0f32; n];
        for l in &mut self.lanes {
            if !l.started {
                continue;
            }
            let from = (out - l.start).max(0) as usize;
            let offset = (l.start - out).max(0) as usize;
            let avail = l.buf.len().saturating_sub(from);
            for i in 0..avail.min(n.saturating_sub(offset)) {
                mixed[offset + i] += l.buf[from + i];
            }
            let used = (upto - l.start).clamp(0, l.buf.len() as i64) as usize;
            l.buf.drain(..used);
            l.start += used as i64;
            if l.start < upto {
                *l = Lane::default();
            }
        }
        for x in &mut mixed {
            *x = x.clamp(-1.0, 1.0);
        }
        self.out = Some(upto);
        Some((mixed, out as f64 / 48.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_communication_device_is_recorded_when_it_differs() {
        assert_eq!(outputs(Some("speakers".into()), Some("headset".into())), vec!["speakers", "headset"]);
        assert_eq!(outputs(Some("headset".into()), Some("headset".into())), vec!["headset"]);
        assert_eq!(outputs(None, Some("headset".into())), vec!["headset"]);
        assert_eq!(outputs(Some("speakers".into()), None), vec!["speakers"]);
        assert!(outputs(None, None).is_empty());
    }

    #[test]
    fn two_outputs_are_added_together_on_meeting_time() {
        let mut m = Mix::new(2);
        assert_eq!(m.push(0, &[0.1; 480], 0.0), None);
        let (s, at) = m.push(1, &[0.2; 480], 0.0).unwrap();
        assert_eq!(at, 0.0);
        assert_eq!(s.len(), 480);
        assert!(s.iter().all(|x| (x - 0.3).abs() < 1e-6));
        assert_eq!(m.push(1, &[0.5; 480], 10.0), None);
        let (s, at) = m.push(0, &[0.0; 480], 10.0).unwrap();
        assert_eq!(at, 10.0);
        assert!(s.iter().all(|x| (x - 0.5).abs() < 1e-6));
    }

    #[test]
    fn the_call_on_one_output_comes_through_whole() {
        let mut m = Mix::new(2);
        let mut got = Vec::new();
        for i in 0..100 {
            let t = i as f64 * 10.0;
            got.extend(m.push(0, &[0.0; 480], t).map(|x| x.0).unwrap_or_default());
            let tone: Vec<f32> = (0..480).map(|k| ((i * 480 + k) as f32 * 0.01).sin() * 0.5).collect();
            got.extend(m.push(1, &tone, t).map(|x| x.0).unwrap_or_default());
        }
        assert_eq!(got.len(), 48_000);
        let want: Vec<f32> = (0..48_000).map(|k| (k as f32 * 0.01).sin() * 0.5).collect();
        assert!(got.iter().zip(&want).all(|(a, b)| (a - b).abs() < 1e-6));
    }

    #[test]
    fn a_late_starting_output_joins_at_its_time() {
        let mut m = Mix::new(2);
        assert_eq!(m.push(0, &[0.1; 480], 0.0), None);
        let (s, at) = m.push(1, &[0.2; 480], 5.0).unwrap();
        assert_eq!(at, 0.0);
        assert_eq!(s.len(), 480);
        assert!(s[..240].iter().all(|x| (x - 0.1).abs() < 1e-6));
        assert!(s[240..].iter().all(|x| (x - 0.3).abs() < 1e-6));
        let mut m = Mix::new(2);
        m.push(0, &[0.1; 480], 100.0);
        let (s, at) = m.push(1, &[0.2; 960], 90.0).unwrap();
        assert_eq!((at, s.len()), (100.0, 480));
        assert!(s.iter().all(|x| (x - 0.3).abs() < 1e-6));
    }

    #[test]
    fn a_stalled_output_does_not_hold_the_call_back() {
        let mut m = Mix::new(2);
        let mut total = 0;
        m.push(1, &[0.0; 480], 0.0);
        for i in 0..200 {
            if let Some((s, _)) = m.push(0, &[0.4; 480], i as f64 * 10.0) {
                assert!(s.iter().all(|x| x.abs() <= 0.4 + 1e-6));
                total += s.len();
            }
        }
        assert_eq!(total, 48_000);
        let (s, at) = m.push(1, &[0.2; 480], 1500.0).unwrap_or((vec![], 0.0));
        assert!(s.is_empty() || at >= 1000.0);
    }

    #[test]
    fn a_pause_inside_one_output_stays_silence() {
        let mut m = Mix::new(1);
        m.push(0, &[0.1; 480], 0.0).unwrap();
        let (s, at) = m.push(0, &[0.2; 480], 510.0).unwrap();
        assert_eq!(at, 10.0);
        assert_eq!(s.len(), 500 * 48 + 480);
        assert!(s[..500 * 48].iter().all(|&x| x == 0.0));
        assert!(s[500 * 48..].iter().all(|x| (x - 0.2).abs() < 1e-6));
    }

    #[test]
    fn loud_sound_on_both_stays_in_range() {
        let mut m = Mix::new(2);
        m.push(0, &[0.9; 48], 0.0);
        let (s, _) = m.push(1, &[0.9; 48], 0.0).unwrap();
        assert!(s.iter().all(|&x| x == 1.0));
    }
}
