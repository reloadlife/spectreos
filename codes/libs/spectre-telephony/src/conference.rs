//! Multi-port PCM Audio Conference Bridge & Voice Activity Detector (VAD).

use std::collections::HashMap;

pub type PortId = u32;

#[derive(Clone, Debug)]
pub struct ConferencePort {
    pub id: PortId,
    pub name: String,
    pub gain: f32,
    pub muted: bool,
    pub last_rms: f32,
    pub speaking: bool,
}

/// Multi-party PCM audio mixer with per-port gain, mute, saturation clamping, and VAD.
#[derive(Clone, Debug)]
pub struct ConferenceBridge {
    pub sample_rate: u32,
    pub frame_samples: usize,
    pub vad_threshold: f32,
    next_port: PortId,
    ports: HashMap<PortId, ConferencePort>,
    /// Directed routing matrix: `(src, dst)` pairs.
    routes: Vec<(PortId, PortId)>,
}

impl ConferenceBridge {
    pub fn new(sample_rate: u32, frame_ms: u32) -> Self {
        Self {
            sample_rate,
            frame_samples: ((sample_rate * frame_ms) / 1000) as usize,
            vad_threshold: 250.0,
            next_port: 1,
            ports: HashMap::new(),
            routes: Vec::new(),
        }
    }

    pub fn add_port(&mut self, name: impl Into<String>) -> PortId {
        let id = self.next_port;
        self.next_port += 1;
        self.ports.insert(
            id,
            ConferencePort {
                id,
                name: name.into(),
                gain: 1.0,
                muted: false,
                last_rms: 0.0,
                speaking: false,
            },
        );
        id
    }

    pub fn remove_port(&mut self, port: PortId) {
        self.ports.remove(&port);
        self.routes.retain(|&(s, d)| s != port && d != port);
    }

    pub fn connect(&mut self, src: PortId, dst: PortId) {
        if src != dst && !self.routes.contains(&(src, dst)) {
            self.routes.push((src, dst));
        }
    }

    pub fn set_muted(&mut self, port: PortId, muted: bool) {
        if let Some(p) = self.ports.get_mut(&port) {
            p.muted = muted;
        }
    }

    pub fn port(&self, port: PortId) -> Option<&ConferencePort> {
        self.ports.get(&port)
    }

    /// Mix one audio frame across all connected conference ports, updating VAD energy levels.
    pub fn mix_frame(&mut self, inputs: &HashMap<PortId, Vec<i16>>) -> HashMap<PortId, Vec<i16>> {
        for (&pid, pcm) in inputs {
            if let Some(p) = self.ports.get_mut(&pid) {
                let rms = energy_rms(pcm);
                p.last_rms = rms;
                p.speaking = !p.muted && rms >= self.vad_threshold;
            }
        }

        let mut outputs: HashMap<PortId, Vec<i32>> = HashMap::new();
        for &(src, dst) in &self.routes {
            let Some(src_port) = self.ports.get(&src) else {
                continue;
            };
            if src_port.muted {
                continue;
            }
            let Some(pcm) = inputs.get(&src) else {
                continue;
            };
            let acc = outputs
                .entry(dst)
                .or_insert_with(|| vec![0i32; self.frame_samples]);
            let gain = src_port.gain;
            for (dst_s, &src_s) in acc.iter_mut().zip(pcm.iter()) {
                *dst_s += (src_s as f32 * gain) as i32;
            }
        }

        outputs
            .into_iter()
            .map(|(dst, acc)| {
                let clamped = acc
                    .into_iter()
                    .map(|s| s.clamp(i16::MIN as i32, i16::MAX as i32) as i16)
                    .collect();
                (dst, clamped)
            })
            .collect()
    }
}

pub fn energy_rms(pcm: &[i16]) -> f32 {
    if pcm.is_empty() {
        return 0.0;
    }
    let sum_sq: f64 = pcm.iter().map(|&s| (s as f64) * (s as f64)).sum();
    (sum_sq / pcm.len() as f64).sqrt() as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conference_bridge_mixes_and_detects_speech() {
        let mut bridge = ConferenceBridge::new(8000, 20);
        let p1 = bridge.add_port("Alice");
        let p2 = bridge.add_port("Bob");
        let p3 = bridge.add_port("Speaker");
        bridge.connect(p1, p3);
        bridge.connect(p2, p3);

        let mut inputs = HashMap::new();
        inputs.insert(p1, vec![1000i16; 160]);
        inputs.insert(p2, vec![500i16; 160]);

        let out = bridge.mix_frame(&inputs);
        assert_eq!(out[&p3][0], 1500);
        assert!(bridge.port(p1).unwrap().speaking);

        bridge.set_muted(p1, true);
        let out2 = bridge.mix_frame(&inputs);
        assert_eq!(out2[&p3][0], 500);
    }
}
