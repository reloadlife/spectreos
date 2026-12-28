//! RFC 4566 SDP, RFC 3264 Offer/Answer negotiator, RFC 4568 SDES `a=crypto:`, and ICE attributes.

use crate::core::{TelephonyError, TelephonyResult};
use crate::ice::IceCandidate;
use crate::srtp::SdesCrypto;
use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaDirection {
    SendRecv,
    SendOnly,
    RecvOnly,
    Inactive,
}

impl MediaDirection {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::SendRecv => "sendrecv",
            Self::SendOnly => "sendonly",
            Self::RecvOnly => "recvonly",
            Self::Inactive => "inactive",
        }
    }

    pub fn answer_for_offer(offer: Self) -> Self {
        match offer {
            Self::SendRecv => Self::SendRecv,
            Self::SendOnly => Self::RecvOnly,
            Self::RecvOnly => Self::SendOnly,
            Self::Inactive => Self::Inactive,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RtpMap {
    pub payload_type: u8,
    pub encoding_name: String,
    pub clock_rate: u32,
    pub channels: Option<u8>,
}

impl RtpMap {
    pub fn pcmu() -> Self {
        Self {
            payload_type: 0,
            encoding_name: "PCMU".into(),
            clock_rate: 8000,
            channels: None,
        }
    }

    pub fn pcma() -> Self {
        Self {
            payload_type: 8,
            encoding_name: "PCMA".into(),
            clock_rate: 8000,
            channels: None,
        }
    }

    pub fn l16_8k() -> Self {
        Self {
            payload_type: 97,
            encoding_name: "L16".into(),
            clock_rate: 8000,
            channels: Some(1),
        }
    }

    pub fn l16_16k() -> Self {
        Self {
            payload_type: 98,
            encoding_name: "L16".into(),
            clock_rate: 16000,
            channels: Some(1),
        }
    }

    pub fn telephone_event() -> Self {
        Self {
            payload_type: 101,
            encoding_name: "telephone-event".into(),
            clock_rate: 8000,
            channels: None,
        }
    }

    pub fn matches_codec(&self, other: &Self) -> bool {
        self.encoding_name.eq_ignore_ascii_case(&other.encoding_name)
            && self.clock_rate == other.clock_rate
            && self.channels.unwrap_or(1) == other.channels.unwrap_or(1)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MediaDescription {
    pub media_type: String,
    pub port: u16,
    pub proto: String,
    pub formats: Vec<u8>,
    pub connection_addr: Option<String>,
    pub rtpmaps: Vec<RtpMap>,
    pub fmtps: Vec<(u8, String)>,
    pub direction: MediaDirection,
    pub ptime: Option<u32>,
    pub ice_ufrag: Option<String>,
    pub ice_pwd: Option<String>,
    pub ice_candidates: Vec<String>,
    pub cryptos: Vec<SdesCrypto>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SdpSession {
    pub version: u8,
    pub origin_user: String,
    pub session_id: u64,
    pub session_version: u64,
    pub origin_addr: String,
    pub session_name: String,
    pub connection_addr: String,
    pub media: Vec<MediaDescription>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NegotiatedAudio {
    pub remote_addr: String,
    pub remote_port: u16,
    pub local_port: u16,
    pub codec: RtpMap,
    pub dtmf_payload_type: Option<u8>,
    pub direction: MediaDirection,
    pub ptime: u32,
    pub remote_crypto: Option<SdesCrypto>,
    pub local_crypto: Option<SdesCrypto>,
}

impl SdpSession {
    pub fn default_audio_offer(
        local_ip: &str,
        rtp_port: u16,
        session_id: u64,
        session_version: u64,
        direction: MediaDirection,
        candidates: &[IceCandidate],
        srtp_crypto: Option<SdesCrypto>,
    ) -> Self {
        let rtpmaps = vec![
            RtpMap::pcmu(),
            RtpMap::pcma(),
            RtpMap::l16_16k(),
            RtpMap::l16_8k(),
            RtpMap::telephone_event(),
        ];
        let formats = rtpmaps.iter().map(|r| r.payload_type).collect();
        let proto = if srtp_crypto.is_some() {
            "RTP/SAVP"
        } else {
            "RTP/AVP"
        };
        Self {
            version: 0,
            origin_user: "spectre".into(),
            session_id,
            session_version,
            origin_addr: local_ip.to_owned(),
            session_name: "SpectreOS Phone".into(),
            connection_addr: local_ip.to_owned(),
            media: vec![MediaDescription {
                media_type: "audio".into(),
                port: rtp_port,
                proto: proto.into(),
                formats,
                connection_addr: None,
                rtpmaps,
                fmtps: vec![(101, "0-16".into())],
                direction,
                ptime: Some(20),
                ice_ufrag: None,
                ice_pwd: None,
                ice_candidates: candidates.iter().map(IceCandidate::to_sdp_value).collect(),
                cryptos: srtp_crypto.into_iter().collect(),
            }],
        }
    }

    pub fn parse(input: &str) -> TelephonyResult<Self> {
        let mut version = 0u8;
        let mut origin_user = "-".to_owned();
        let mut session_id = 0u64;
        let mut session_version = 0u64;
        let mut origin_addr = "0.0.0.0".to_owned();
        let mut session_name = "-".to_owned();
        let mut connection_addr = "0.0.0.0".to_owned();
        let mut media: Vec<MediaDescription> = Vec::new();

        for raw_line in input.lines() {
            let line = raw_line.trim();
            if line.len() < 2 || !line.as_bytes().get(1).copied().eq(&Some(b'=')) {
                continue;
            }
            let key = line.as_bytes()[0] as char;
            let val = &line[2..];
            match key {
                'v' => {
                    version = val
                        .parse()
                        .map_err(|_| TelephonyError::ParseError(format!("invalid SDP v={val}")))?;
                }
                'o' => {
                    let parts: Vec<&str> = val.split_whitespace().collect();
                    if parts.len() >= 6 {
                        origin_user = parts[0].to_owned();
                        session_id = parts[1].parse().unwrap_or(0);
                        session_version = parts[2].parse().unwrap_or(0);
                        origin_addr = parts[5].to_owned();
                    }
                }
                's' => session_name = val.to_owned(),
                'c' => {
                    if let Some(addr) = val.split_whitespace().nth(2) {
                        let clean = addr.split('/').next().unwrap_or(addr).to_owned();
                        if let Some(m) = media.last_mut() {
                            m.connection_addr = Some(clean);
                        } else {
                            connection_addr = clean;
                        }
                    }
                }
                'm' => {
                    let parts: Vec<&str> = val.split_whitespace().collect();
                    if parts.len() < 4 {
                        return Err(TelephonyError::ParseError(format!("invalid SDP m={val}")));
                    }
                    let port = parts[1]
                        .split('/')
                        .next()
                        .unwrap_or("0")
                        .parse::<u16>()
                        .map_err(|_| TelephonyError::ParseError(format!("invalid SDP port in m={val}")))?;
                    let formats: Vec<u8> = parts[3..].iter().filter_map(|p| p.parse().ok()).collect();
                    let mut rtpmaps = Vec::new();
                    for &pt in &formats {
                        if pt == 0 {
                            rtpmaps.push(RtpMap::pcmu());
                        } else if pt == 8 {
                            rtpmaps.push(RtpMap::pcma());
                        }
                    }
                    media.push(MediaDescription {
                        media_type: parts[0].to_owned(),
                        port,
                        proto: parts[2].to_owned(),
                        formats,
                        connection_addr: None,
                        rtpmaps,
                        fmtps: Vec::new(),
                        direction: MediaDirection::SendRecv,
                        ptime: None,
                        ice_ufrag: None,
                        ice_pwd: None,
                        ice_candidates: Vec::new(),
                        cryptos: Vec::new(),
                    });
                }
                'a' => {
                    if let Some(m) = media.last_mut() {
                        match val {
                            "sendrecv" => m.direction = MediaDirection::SendRecv,
                            "sendonly" => m.direction = MediaDirection::SendOnly,
                            "recvonly" => m.direction = MediaDirection::RecvOnly,
                            "inactive" => m.direction = MediaDirection::Inactive,
                            _ if val.starts_with("rtpmap:") => {
                                if let Some(rm) = parse_rtpmap(&val[7..]) {
                                    if let Some(existing) =
                                        m.rtpmaps.iter_mut().find(|r| r.payload_type == rm.payload_type)
                                    {
                                        *existing = rm;
                                    } else {
                                        m.rtpmaps.push(rm);
                                    }
                                }
                            }
                            _ if val.starts_with("fmtp:") => {
                                if let Some((pt_s, params)) = val[5..].split_once(' ')
                                    && let Ok(pt) = pt_s.parse::<u8>()
                                {
                                    m.fmtps.push((pt, params.to_owned()));
                                }
                            }
                            _ if val.starts_with("ptime:") => {
                                m.ptime = val[6..].trim().parse().ok();
                            }
                            _ if val.starts_with("ice-ufrag:") => {
                                m.ice_ufrag = Some(val[10..].trim().to_owned());
                            }
                            _ if val.starts_with("ice-pwd:") => {
                                m.ice_pwd = Some(val[8..].trim().to_owned());
                            }
                            _ if val.starts_with("candidate:") => {
                                m.ice_candidates.push(val[10..].to_owned());
                            }
                            _ if val.starts_with("crypto:") => {
                                if let Ok(c) = SdesCrypto::parse_sdp_value(&val[7..]) {
                                    m.cryptos.push(c);
                                }
                            }
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }

        Ok(Self {
            version,
            origin_user,
            session_id,
            session_version,
            origin_addr,
            session_name,
            connection_addr,
            media,
        })
    }

    pub fn negotiate_answer(
        remote_offer: &SdpSession,
        local_ip: &str,
        local_rtp_port: u16,
        local_codecs: &[RtpMap],
    ) -> TelephonyResult<(SdpSession, NegotiatedAudio)> {
        let remote_audio = remote_offer
            .media
            .iter()
            .find(|m| m.media_type.eq_ignore_ascii_case("audio") && m.port > 0)
            .ok_or_else(|| TelephonyError::SdpNegotiationFailed("no active audio m= line".into()))?;

        let mut chosen: Option<RtpMap> = None;
        for offered in &remote_audio.rtpmaps {
            if offered.encoding_name.eq_ignore_ascii_case("telephone-event") {
                continue;
            }
            if local_codecs.iter().any(|lc| lc.matches_codec(offered)) {
                chosen = Some(offered.clone());
                break;
            }
        }

        let codec = chosen.ok_or_else(|| {
            TelephonyError::SdpNegotiationFailed("no common audio codec".into())
        })?;

        let dtmf = remote_audio
            .rtpmaps
            .iter()
            .find(|r| r.encoding_name.eq_ignore_ascii_case("telephone-event"))
            .cloned();

        let answer_dir = MediaDirection::answer_for_offer(remote_audio.direction);
        let mut answer_rtpmaps = vec![codec.clone()];
        let mut answer_formats = vec![codec.payload_type];
        let mut answer_fmtps = Vec::new();
        if let Some(ref d) = dtmf {
            answer_rtpmaps.push(d.clone());
            answer_formats.push(d.payload_type);
            answer_fmtps.push((d.payload_type, "0-16".into()));
        }

        let remote_crypto = remote_audio.cryptos.first().cloned();
        let local_crypto = remote_crypto
            .as_ref()
            .map(|rc| SdesCrypto::generate(rc.tag));

        let answer = SdpSession {
            version: 0,
            origin_user: "spectre".into(),
            session_id: remote_offer.session_id.wrapping_add(1),
            session_version: 1,
            origin_addr: local_ip.to_owned(),
            session_name: "SpectreOS Phone".into(),
            connection_addr: local_ip.to_owned(),
            media: vec![MediaDescription {
                media_type: "audio".into(),
                port: local_rtp_port,
                proto: remote_audio.proto.clone(),
                formats: answer_formats,
                connection_addr: None,
                rtpmaps: answer_rtpmaps,
                fmtps: answer_fmtps,
                direction: answer_dir,
                ptime: Some(remote_audio.ptime.unwrap_or(20)),
                ice_ufrag: None,
                ice_pwd: None,
                ice_candidates: Vec::new(),
                cryptos: local_crypto.clone().into_iter().collect(),
            }],
        };

        let remote_addr = remote_audio
            .connection_addr
            .clone()
            .unwrap_or_else(|| remote_offer.connection_addr.clone());
        let negotiated = NegotiatedAudio {
            remote_addr,
            remote_port: remote_audio.port,
            local_port: local_rtp_port,
            codec,
            dtmf_payload_type: dtmf.map(|d| d.payload_type),
            direction: answer_dir,
            ptime: remote_audio.ptime.unwrap_or(20),
            remote_crypto,
            local_crypto,
        };

        Ok((answer, negotiated))
    }
}

fn parse_rtpmap(val: &str) -> Option<RtpMap> {
    let (pt_s, rest) = val.trim().split_once(' ')?;
    let payload_type = pt_s.parse::<u8>().ok()?;
    let mut parts = rest.split('/');
    let encoding_name = parts.next()?.to_owned();
    let clock_rate = parts.next()?.parse::<u32>().ok()?;
    let channels = parts.next().and_then(|c| c.parse::<u8>().ok());
    Some(RtpMap {
        payload_type,
        encoding_name,
        clock_rate,
        channels,
    })
}

impl fmt::Display for SdpSession {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "v={}\r", self.version)?;
        writeln!(
            f,
            "o={} {} {} IN IP4 {}\r",
            self.origin_user, self.session_id, self.session_version, self.origin_addr
        )?;
        writeln!(f, "s={}\r", self.session_name)?;
        writeln!(f, "c=IN IP4 {}\r", self.connection_addr)?;
        writeln!(f, "t=0 0\r")?;
        for m in &self.media {
            let fmts: Vec<String> = m.formats.iter().map(ToString::to_string).collect();
            writeln!(f, "m={} {} {} {}\r", m.media_type, m.port, m.proto, fmts.join(" "))?;
            if let Some(c) = &m.connection_addr {
                writeln!(f, "c=IN IP4 {c}\r")?;
            }
            for r in &m.rtpmaps {
                match r.channels {
                    Some(ch) => writeln!(
                        f,
                        "a=rtpmap:{} {}/{}/{ch}\r",
                        r.payload_type, r.encoding_name, r.clock_rate
                    )?,
                    None => writeln!(
                        f,
                        "a=rtpmap:{} {}/{}\r",
                        r.payload_type, r.encoding_name, r.clock_rate
                    )?,
                }
            }
            for (pt, params) in &m.fmtps {
                writeln!(f, "a=fmtp:{pt} {params}\r")?;
            }
            if let Some(ptime) = m.ptime {
                writeln!(f, "a=ptime:{ptime}\r")?;
            }
            writeln!(f, "a={}\r", m.direction.as_str())?;
            if let Some(u) = &m.ice_ufrag {
                writeln!(f, "a=ice-ufrag:{u}\r")?;
            }
            if let Some(p) = &m.ice_pwd {
                writeln!(f, "a=ice-pwd:{p}\r")?;
            }
            for cand in &m.ice_candidates {
                writeln!(f, "a=candidate:{cand}\r")?;
            }
            for crypto in &m.cryptos {
                writeln!(f, "a=crypto:{}\r", crypto.to_sdp_value())?;
            }
        }
        Ok(())
    }
}
