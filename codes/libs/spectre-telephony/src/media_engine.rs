//! Native non-blocking UDP RTP/RTCP Media Engine with optional RFC 3711 SRTP protection.

#[cfg(not(target_arch = "wasm32"))]
use crate::codec::AudioCodec;
#[cfg(not(target_arch = "wasm32"))]
use crate::core::{TelephonyError, TelephonyResult};
#[cfg(not(target_arch = "wasm32"))]
use crate::jbuf::{JitterBuffer, MediaQualityStats};
#[cfg(not(target_arch = "wasm32"))]
use crate::rtp::{DtmfEvent, RtpPacket, RtpSession};
#[cfg(not(target_arch = "wasm32"))]
use crate::srtp::SrtpContext;

/// Native UDP RTP media socket + codec + optional SRTP + jitter buffer pipeline.
#[cfg(not(target_arch = "wasm32"))]
pub struct RtpMediaTransport {
    socket: std::net::UdpSocket,
    pub local_port: u16,
    pub remote_addr: Option<String>,
    pub codec: AudioCodec,
    pub dtmf_pt: u8,
    pub rtp: RtpSession,
    pub jbuf: JitterBuffer,
    pub tx_srtp: Option<SrtpContext>,
    pub rx_srtp: Option<SrtpContext>,
    pub muted: bool,
}

#[cfg(not(target_arch = "wasm32"))]
impl RtpMediaTransport {
    pub fn bind(local_ip: &str, port: u16, codec: AudioCodec, payload_type: u8, dtmf_pt: u8) -> TelephonyResult<Self> {
        let addr = format!("{local_ip}:{port}");
        let socket = std::net::UdpSocket::bind(&addr)
            .map_err(|e| TelephonyError::TransportError(format!("RTP bind {addr} failed: {e}")))?;
        socket
            .set_nonblocking(true)
            .map_err(|e| TelephonyError::TransportError(format!("RTP nonblocking failed: {e}")))?;
        let local_port = socket.local_addr().map(|a| a.port()).unwrap_or(port);
        Ok(Self {
            socket,
            local_port,
            remote_addr: None,
            codec,
            dtmf_pt,
            rtp: RtpSession::new(payload_type),
            jbuf: JitterBuffer::new(8000, 2, 24),
            tx_srtp: None,
            rx_srtp: None,
            muted: false,
        })
    }

    pub fn send_pcm_frame(&mut self, pcm: &[i16]) -> TelephonyResult<()> {
        let Some(ref remote) = self.remote_addr else {
            return Ok(());
        };
        let payload = if self.muted {
            self.codec.encode(&vec![0i16; pcm.len()])
        } else {
            self.codec.encode(pcm)
        };
        let pkt = self.rtp.build_packet(payload, pcm.len() as u32, false);
        let wire = pkt.encode();
        let out_bytes = match &self.tx_srtp {
            Some(ctx) => ctx.protect(&wire)?,
            None => wire,
        };
        self.socket
            .send_to(&out_bytes, remote)
            .map_err(|e| TelephonyError::TransportError(format!("RTP send failed: {e}")))?;
        Ok(())
    }

    pub fn send_dtmf(&mut self, digit: char) -> TelephonyResult<()> {
        let Some(ref remote) = self.remote_addr else {
            return Ok(());
        };
        for pkt in self.rtp.build_dtmf_packets(self.dtmf_pt, digit) {
            let wire = pkt.encode();
            let out_bytes = match &self.tx_srtp {
                Some(ctx) => ctx.protect(&wire)?,
                None => wire,
            };
            self.socket
                .send_to(&out_bytes, remote)
                .map_err(|e| TelephonyError::TransportError(format!("RTP DTMF send failed: {e}")))?;
        }
        Ok(())
    }

    /// Poll inbound RTP packets, decrypting SRTP if active, decoding audio into JitterBuffer,
    /// and returning any received RFC 4733 DTMF digits.
    pub fn poll_recv(&mut self, now_ms: u64) -> Vec<char> {
        let mut dtmf_digits = Vec::new();
        let mut buf = [0u8; 2048];
        loop {
            match self.socket.recv_from(&mut buf) {
                Ok((n, _)) => {
                    let raw = &buf[..n];
                    let plain = match &self.rx_srtp {
                        Some(ctx) => match ctx.unprotect(raw) {
                            Ok(p) => p,
                            Err(_) => continue,
                        },
                        None => raw.to_vec(),
                    };
                    if let Ok(pkt) = RtpPacket::decode(&plain) {
                        self.rtp.record_received(&pkt);
                        if pkt.payload_type == self.dtmf_pt {
                            if let Ok(ev) = DtmfEvent::decode(&pkt.payload)
                                && ev.end
                                && let Some(ch) = ev.to_char()
                            {
                                dtmf_digits.push(ch);
                            }
                        } else {
                            let pcm = self.codec.decode(&pkt.payload);
                            self.jbuf.push(pkt.sequence_number, pkt.timestamp, now_ms, pcm);
                        }
                    }
                }
                Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(_) => break,
            }
        }
        dtmf_digits
    }

    pub fn stats(&self) -> MediaQualityStats {
        self.jbuf.stats
    }
}
