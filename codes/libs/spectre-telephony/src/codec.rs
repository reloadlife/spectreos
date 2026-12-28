//! Pure-Rust audio codecs (G.711 PCMU/PCMA, L16 8kHz/16kHz), linear resampler, and DTMF/progress tone generator.

use std::f32::consts::TAU;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AudioCodec {
    Pcmu,
    Pcma,
    L16,
}

impl AudioCodec {
    pub fn from_name(name: &str) -> Option<Self> {
        match name.to_ascii_uppercase().as_str() {
            "PCMU" => Some(Self::Pcmu),
            "PCMA" => Some(Self::Pcma),
            "L16" => Some(Self::L16),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Pcmu => "PCMU",
            Self::Pcma => "PCMA",
            Self::L16 => "L16",
        }
    }

    pub fn encode(self, pcm: &[i16]) -> Vec<u8> {
        match self {
            Self::Pcmu => pcm.iter().map(|&s| linear_to_ulaw(s)).collect(),
            Self::Pcma => pcm.iter().map(|&s| linear_to_alaw(s)).collect(),
            Self::L16 => {
                let mut out = Vec::with_capacity(pcm.len() * 2);
                for &s in pcm {
                    out.extend_from_slice(&s.to_be_bytes());
                }
                out
            }
        }
    }

    pub fn decode(self, encoded: &[u8]) -> Vec<i16> {
        match self {
            Self::Pcmu => encoded.iter().map(|&b| ulaw_to_linear(b)).collect(),
            Self::Pcma => encoded.iter().map(|&b| alaw_to_linear(b)).collect(),
            Self::L16 => encoded
                .chunks_exact(2)
                .map(|c| i16::from_be_bytes([c[0], c[1]]))
                .collect(),
        }
    }
}

pub fn linear_to_ulaw(sample: i16) -> u8 {
    const BIAS: i32 = 0x84;
    const CLIP: i32 = 32635;

    let mut s = sample as i32;
    let sign = if s < 0 {
        s = -s;
        0x80u8
    } else {
        0x00u8
    };
    if s > CLIP {
        s = CLIP;
    }
    s += BIAS;

    let mut exponent = 7u8;
    let mut mask = 0x4000;
    while (s & mask) == 0 && exponent > 0 {
        exponent -= 1;
        mask >>= 1;
    }
    let mantissa = ((s >> (exponent + 3)) & 0x0f) as u8;
    !(sign | (exponent << 4) | mantissa)
}

pub fn ulaw_to_linear(u_val: u8) -> i16 {
    let u = !u_val;
    let sign = u & 0x80;
    let exponent = (u >> 4) & 0x07;
    let mantissa = u & 0x0f;
    let mut t = (((mantissa as i32) << 3) + 0x84) << exponent;
    t -= 0x84;
    if sign != 0 { (-t) as i16 } else { t as i16 }
}

pub fn linear_to_alaw(sample: i16) -> u8 {
    let mut s = sample as i32;
    let sign = if s >= 0 {
        0x80u8
    } else {
        s = -s - 1;
        0x00u8
    };
    let s = s.min(32767);
    let comp = if s < 256 {
        (s >> 4) as u8
    } else {
        let mut exp = 1u8;
        let mut tmp = s >> 8;
        while tmp > 1 && exp < 7 {
            tmp >>= 1;
            exp += 1;
        }
        let mantissa = ((s >> (exp + 3)) & 0x0f) as u8;
        (exp << 4) | mantissa
    };
    (sign | comp) ^ 0x55
}

pub fn alaw_to_linear(a_val: u8) -> i16 {
    let a = a_val ^ 0x55;
    let sign = a & 0x80;
    let exp = (a >> 4) & 0x07;
    let mantissa = (a & 0x0f) as i32;
    let t = if exp == 0 {
        (mantissa << 4) + 8
    } else {
        ((mantissa << 4) + 0x108) << (exp - 1)
    };
    if sign != 0 { t as i16 } else { (-t) as i16 }
}

/// Linear PCM sample-rate converter (e.g., 8 kHz <-> 16 kHz <-> 48 kHz).
pub fn resample_linear(input: &[i16], from_rate: u32, to_rate: u32) -> Vec<i16> {
    if input.is_empty() || from_rate == 0 || to_rate == 0 {
        return Vec::new();
    }
    if from_rate == to_rate {
        return input.to_vec();
    }
    let out_len = ((input.len() as u64 * to_rate as u64) / from_rate as u64).max(1) as usize;
    let ratio = from_rate as f32 / to_rate as f32;
    let mut out = Vec::with_capacity(out_len);
    for i in 0..out_len {
        let src_pos = i as f32 * ratio;
        let idx = (src_pos.floor() as usize).min(input.len() - 1);
        let next = (idx + 1).min(input.len() - 1);
        let frac = src_pos - idx as f32;
        let v = input[idx] as f32 * (1.0 - frac) + input[next] as f32 * frac;
        out.push(v.clamp(i16::MIN as f32, i16::MAX as f32) as i16);
    }
    out
}

#[derive(Clone, Debug)]
pub struct ToneGenerator {
    pub sample_rate: u32,
}

impl ToneGenerator {
    pub fn new(sample_rate: u32) -> Self {
        Self { sample_rate }
    }

    pub fn dtmf_freqs(digit: char) -> Option<(f32, f32)> {
        let (low, high) = match digit {
            '1' => (697.0, 1209.0),
            '2' => (697.0, 1336.0),
            '3' => (697.0, 1477.0),
            'A' | 'a' => (697.0, 1633.0),
            '4' => (770.0, 1209.0),
            '5' => (770.0, 1336.0),
            '6' => (770.0, 1477.0),
            'B' | 'b' => (770.0, 1633.0),
            '7' => (852.0, 1209.0),
            '8' => (852.0, 1336.0),
            '9' => (852.0, 1477.0),
            'C' | 'c' => (852.0, 1633.0),
            '*' => (941.0, 1209.0),
            '0' => (941.0, 1336.0),
            '#' => (941.0, 1477.0),
            'D' | 'd' => (941.0, 1633.0),
            _ => return None,
        };
        Some((low, high))
    }

    pub fn synthesize_dual_tone(&self, f1: f32, f2: f32, duration_ms: u32, amplitude: f32) -> Vec<i16> {
        let count = ((self.sample_rate as u64 * duration_ms as u64) / 1000) as usize;
        let sr = self.sample_rate as f32;
        let amp = amplitude.clamp(0.0, 1.0) * 16000.0;
        (0..count)
            .map(|n| {
                let t = n as f32 / sr;
                let s = 0.5 * ((TAU * f1 * t).sin() + (TAU * f2 * t).sin());
                (s * amp) as i16
            })
            .collect()
    }

    pub fn synthesize_dtmf(&self, digit: char, duration_ms: u32) -> Vec<i16> {
        match Self::dtmf_freqs(digit) {
            Some((f1, f2)) => self.synthesize_dual_tone(f1, f2, duration_ms, 0.7),
            None => Vec::new(),
        }
    }

    pub fn synthesize_ringback(&self, duration_ms: u32) -> Vec<i16> {
        self.synthesize_dual_tone(440.0, 480.0, duration_ms, 0.45)
    }

    pub fn synthesize_busy(&self, duration_ms: u32) -> Vec<i16> {
        self.synthesize_dual_tone(480.0, 620.0, duration_ms, 0.45)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resampler_and_g711_codecs() {
        let tone = ToneGenerator::new(8000);
        let pcm_8k = tone.synthesize_dtmf('5', 20);
        assert_eq!(pcm_8k.len(), 160);
        let pcm_16k = resample_linear(&pcm_8k, 8000, 16000);
        assert_eq!(pcm_16k.len(), 320);

        let ulaw = AudioCodec::Pcmu.encode(&pcm_8k);
        let decoded = AudioCodec::Pcmu.decode(&ulaw);
        assert_eq!(decoded.len(), 160);
    }
}
