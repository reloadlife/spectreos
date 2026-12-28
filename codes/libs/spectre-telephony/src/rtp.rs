//! RFC 3550 RTP/RTCP & RFC 4733 DTMF telephone-event codec.

use crate::core::{TelephonyError, TelephonyResult, next_u64};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RtpPacket {
    pub version: u8,
    pub padding: bool,
    pub extension: bool,
    pub marker: bool,
    pub payload_type: u8,
    pub sequence_number: u16,
    pub timestamp: u32,
    pub ssrc: u32,
    pub csrcs: Vec<u32>,
    pub payload: Vec<u8>,
}

impl RtpPacket {
    pub fn new(payload_type: u8, sequence_number: u16, timestamp: u32, ssrc: u32, payload: Vec<u8>) -> Self {
        Self {
            version: 2,
            padding: false,
            extension: false,
            marker: false,
            payload_type: payload_type & 0x7f,
            sequence_number,
            timestamp,
            ssrc,
            csrcs: Vec::new(),
            payload,
        }
    }

    pub fn encode(&self) -> Vec<u8> {
        let cc = (self.csrcs.len().min(15)) as u8;
        let b0 = ((self.version & 0x03) << 6)
            | (u8::from(self.padding) << 5)
            | (u8::from(self.extension) << 4)
            | cc;
        let b1 = (u8::from(self.marker) << 7) | (self.payload_type & 0x7f);
        let mut out = Vec::with_capacity(12 + cc as usize * 4 + self.payload.len());
        out.push(b0);
        out.push(b1);
        out.extend_from_slice(&self.sequence_number.to_be_bytes());
        out.extend_from_slice(&self.timestamp.to_be_bytes());
        out.extend_from_slice(&self.ssrc.to_be_bytes());
        for &csrc in self.csrcs.iter().take(15) {
            out.extend_from_slice(&csrc.to_be_bytes());
        }
        out.extend_from_slice(&self.payload);
        out
    }

    pub fn decode(data: &[u8]) -> TelephonyResult<Self> {
        if data.len() < 12 {
            return Err(TelephonyError::ParseError("RTP packet shorter than 12 bytes".into()));
        }
        let version = (data[0] >> 6) & 0x03;
        if version != 2 {
            return Err(TelephonyError::ParseError(format!("unsupported RTP version {version}")));
        }
        let padding = (data[0] & 0x20) != 0;
        let extension = (data[0] & 0x10) != 0;
        let cc = (data[0] & 0x0f) as usize;
        let marker = (data[1] & 0x80) != 0;
        let payload_type = data[1] & 0x7f;
        let sequence_number = u16::from_be_bytes([data[2], data[3]]);
        let timestamp = u32::from_be_bytes([data[4], data[5], data[6], data[7]]);
        let ssrc = u32::from_be_bytes([data[8], data[9], data[10], data[11]]);

        let mut offset = 12;
        if data.len() < offset + cc * 4 {
            return Err(TelephonyError::ParseError("truncated RTP CSRC list".into()));
        }
        let mut csrcs = Vec::with_capacity(cc);
        for _ in 0..cc {
            csrcs.push(u32::from_be_bytes([
                data[offset],
                data[offset + 1],
                data[offset + 2],
                data[offset + 3],
            ]));
            offset += 4;
        }
        if extension {
            if data.len() < offset + 4 {
                return Err(TelephonyError::ParseError("truncated RTP header extension".into()));
            }
            let ext_words = u16::from_be_bytes([data[offset + 2], data[offset + 3]]) as usize;
            offset += 4 + ext_words * 4;
            if offset > data.len() {
                return Err(TelephonyError::ParseError("truncated RTP extension payload".into()));
            }
        }
        let mut end = data.len();
        if padding && end > offset {
            let pad_len = data[end - 1] as usize;
            if pad_len <= end - offset {
                end -= pad_len;
            }
        }
        Ok(Self {
            version,
            padding,
            extension,
            marker,
            payload_type,
            sequence_number,
            timestamp,
            ssrc,
            csrcs,
            payload: data[offset..end].to_vec(),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DtmfEvent {
    pub event: u8,
    pub end: bool,
    pub volume: u8,
    pub duration: u16,
}

impl DtmfEvent {
    pub fn from_char(digit: char, end: bool, duration: u16) -> Option<Self> {
        let code = match digit {
            '0'..='9' => digit as u8 - b'0',
            '*' => 10,
            '#' => 11,
            'A' | 'a' => 12,
            'B' | 'b' => 13,
            'C' | 'c' => 14,
            'D' | 'd' => 15,
            _ => return None,
        };
        Some(Self {
            event: code,
            end,
            volume: 10,
            duration,
        })
    }

    pub fn to_char(self) -> Option<char> {
        match self.event {
            0..=9 => Some((b'0' + self.event) as char),
            10 => Some('*'),
            11 => Some('#'),
            12 => Some('A'),
            13 => Some('B'),
            14 => Some('C'),
            15 => Some('D'),
            _ => None,
        }
    }

    pub fn encode(self) -> [u8; 4] {
        let b1 = (u8::from(self.end) << 7) | (self.volume & 0x3f);
        let dur = self.duration.to_be_bytes();
        [self.event, b1, dur[0], dur[1]]
    }

    pub fn decode(data: &[u8]) -> TelephonyResult<Self> {
        if data.len() < 4 {
            return Err(TelephonyError::ParseError("RFC 4733 DTMF payload must be 4 bytes".into()));
        }
        Ok(Self {
            event: data[0],
            end: (data[1] & 0x80) != 0,
            volume: data[1] & 0x3f,
            duration: u16::from_be_bytes([data[2], data[3]]),
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RtcpSenderReport {
    pub ssrc: u32,
    pub ntp_sec: u32,
    pub ntp_frac: u32,
    pub rtp_timestamp: u32,
    pub packet_count: u32,
    pub octet_count: u32,
}

impl RtcpSenderReport {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(28);
        out.push(0x80);
        out.push(200);
        out.extend_from_slice(&6u16.to_be_bytes());
        out.extend_from_slice(&self.ssrc.to_be_bytes());
        out.extend_from_slice(&self.ntp_sec.to_be_bytes());
        out.extend_from_slice(&self.ntp_frac.to_be_bytes());
        out.extend_from_slice(&self.rtp_timestamp.to_be_bytes());
        out.extend_from_slice(&self.packet_count.to_be_bytes());
        out.extend_from_slice(&self.octet_count.to_be_bytes());
        out
    }

    pub fn decode(data: &[u8]) -> TelephonyResult<Self> {
        if data.len() < 28 || data[1] != 200 {
            return Err(TelephonyError::ParseError("invalid RTCP SR packet".into()));
        }
        Ok(Self {
            ssrc: u32::from_be_bytes([data[4], data[5], data[6], data[7]]),
            ntp_sec: u32::from_be_bytes([data[8], data[9], data[10], data[11]]),
            ntp_frac: u32::from_be_bytes([data[12], data[13], data[14], data[15]]),
            rtp_timestamp: u32::from_be_bytes([data[16], data[17], data[18], data[19]]),
            packet_count: u32::from_be_bytes([data[20], data[21], data[22], data[23]]),
            octet_count: u32::from_be_bytes([data[24], data[25], data[26], data[27]]),
        })
    }
}

#[derive(Clone, Debug)]
pub struct RtpSession {
    pub ssrc: u32,
    pub payload_type: u8,
    pub next_seq: u16,
    pub next_ts: u32,
    pub packets_sent: u32,
    pub octets_sent: u32,
    pub packets_received: u32,
    pub octets_received: u32,
}

impl RtpSession {
    pub fn new(payload_type: u8) -> Self {
        let r = next_u64();
        Self {
            ssrc: (r >> 32) as u32,
            payload_type,
            next_seq: r as u16,
            next_ts: (r >> 16) as u32,
            packets_sent: 0,
            octets_sent: 0,
            packets_received: 0,
            octets_received: 0,
        }
    }

    pub fn build_packet(&mut self, payload: Vec<u8>, samples: u32, marker: bool) -> RtpPacket {
        let mut pkt = RtpPacket::new(
            self.payload_type,
            self.next_seq,
            self.next_ts,
            self.ssrc,
            payload,
        );
        pkt.marker = marker;
        self.next_seq = self.next_seq.wrapping_add(1);
        self.next_ts = self.next_ts.wrapping_add(samples);
        self.packets_sent = self.packets_sent.wrapping_add(1);
        self.octets_sent = self.octets_sent.wrapping_add(pkt.payload.len() as u32);
        pkt
    }

    pub fn build_dtmf_packets(&mut self, dtmf_pt: u8, digit: char) -> Vec<RtpPacket> {
        let Some(ev_start) = DtmfEvent::from_char(digit, false, 320) else {
            return Vec::new();
        };
        let Some(ev_end) = DtmfEvent::from_char(digit, true, 960) else {
            return Vec::new();
        };
        let ts = self.next_ts;
        let mut p1 = RtpPacket::new(dtmf_pt, self.next_seq, ts, self.ssrc, ev_start.encode().to_vec());
        p1.marker = true;
        self.next_seq = self.next_seq.wrapping_add(1);
        let p2 = RtpPacket::new(dtmf_pt, self.next_seq, ts, self.ssrc, ev_end.encode().to_vec());
        self.next_seq = self.next_seq.wrapping_add(1);
        self.next_ts = self.next_ts.wrapping_add(960);
        vec![p1, p2]
    }

    pub fn record_received(&mut self, pkt: &RtpPacket) {
        self.packets_received = self.packets_received.wrapping_add(1);
        self.octets_received = self.octets_received.wrapping_add(pkt.payload.len() as u32);
    }

    pub fn build_sender_report(&self, ntp_sec: u32) -> RtcpSenderReport {
        RtcpSenderReport {
            ssrc: self.ssrc,
            ntp_sec,
            ntp_frac: 0,
            rtp_timestamp: self.next_ts,
            packet_count: self.packets_sent,
            octet_count: self.octets_sent,
        }
    }
}
