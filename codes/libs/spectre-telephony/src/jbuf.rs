//! Adaptive Jitter Buffer, Packet Loss Concealment (PLC), and MOS telemetry.

use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MediaQualityStats {
    pub packets_received: u32,
    pub packets_lost: u32,
    pub packets_discarded: u32,
    pub jitter_ms: f32,
    pub rtt_ms: f32,
    pub mos: f32,
}

impl MediaQualityStats {
    pub fn recompute_mos(&mut self) {
        let total = self.packets_received + self.packets_lost;
        let loss_pct = if total > 0 {
            (self.packets_lost as f32 / total as f32) * 100.0
        } else {
            0.0
        };
        let eff_latency = self.rtt_ms * 0.5 + self.jitter_ms * 2.0 + 10.0;
        let mut r = 93.2 - (eff_latency / 40.0);
        if eff_latency > 160.0 {
            r -= (eff_latency - 160.0) / 10.0;
        }
        r -= loss_pct * 2.5;
        let r = r.clamp(0.0, 100.0);
        self.mos = (1.0 + 0.035 * r + r * (r - 60.0) * (100.0 - r) * 7e-6).clamp(1.0, 4.5);
    }
}

#[derive(Clone, Debug)]
pub struct JitterBuffer {
    frames: BTreeMap<u16, Vec<i16>>,
    next_play_seq: Option<u16>,
    last_frame: Vec<i16>,
    max_frames: usize,
    prefetch_frames: usize,
    primed: bool,
    last_arrival_ms: Option<u64>,
    last_rtp_ts: Option<u32>,
    clock_rate: u32,
    pub stats: MediaQualityStats,
}

impl JitterBuffer {
    pub fn new(clock_rate: u32, prefetch_frames: usize, max_frames: usize) -> Self {
        let mut stats = MediaQualityStats {
            rtt_ms: 28.0,
            ..MediaQualityStats::default()
        };
        stats.recompute_mos();
        Self {
            frames: BTreeMap::new(),
            next_play_seq: None,
            last_frame: vec![0; (clock_rate / 50) as usize],
            max_frames: max_frames.max(4),
            prefetch_frames: prefetch_frames.max(1),
            primed: false,
            last_arrival_ms: None,
            last_rtp_ts: None,
            clock_rate,
            stats,
        }
    }

    pub fn push(&mut self, seq: u16, rtp_ts: u32, arrival_ms: u64, pcm: Vec<i16>) {
        if let (Some(prev_arr), Some(prev_ts)) = (self.last_arrival_ms, self.last_rtp_ts) {
            let arr_diff_ms = arrival_ms.saturating_sub(prev_arr) as f32;
            let ts_diff_ms = (rtp_ts.wrapping_sub(prev_ts) as f32 / self.clock_rate as f32) * 1000.0;
            let d = (arr_diff_ms - ts_diff_ms).abs();
            self.stats.jitter_ms += (d - self.stats.jitter_ms) / 16.0;
        }
        self.last_arrival_ms = Some(arrival_ms);
        self.last_rtp_ts = Some(rtp_ts);

        if let Some(expected) = self.next_play_seq {
            let delta = seq.wrapping_sub(expected) as i16;
            if delta < 0 {
                self.stats.packets_discarded += 1;
                return;
            }
        } else {
            self.next_play_seq = Some(seq);
        }

        if self.frames.len() >= self.max_frames
            && let Some(&oldest) = self.frames.keys().next()
        {
            self.frames.remove(&oldest);
            self.stats.packets_discarded += 1;
        }

        self.frames.insert(seq, pcm);
        self.stats.packets_received += 1;
        if self.frames.len() >= self.prefetch_frames {
            self.primed = true;
        }
        self.stats.recompute_mos();
    }

    pub fn pop(&mut self) -> Option<Vec<i16>> {
        if !self.primed {
            return None;
        }
        let seq = self.next_play_seq?;
        self.next_play_seq = Some(seq.wrapping_add(1));

        if let Some(frame) = self.frames.remove(&seq) {
            self.last_frame = frame.clone();
            Some(frame)
        } else {
            self.stats.packets_lost += 1;
            self.stats.recompute_mos();
            for s in &mut self.last_frame {
                *s = (*s as i32 * 3 / 4) as i16;
            }
            Some(self.last_frame.clone())
        }
    }
}
