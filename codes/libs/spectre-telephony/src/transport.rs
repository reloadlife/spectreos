//! SIP Transport Layer: UDP, TCP (with RFC 3261 Content-Length stream framing), TLS metadata, and Loopback.

#[cfg(not(target_arch = "wasm32"))]
use crate::core::TelephonyError;
use crate::core::TelephonyResult;
use crate::msg::SipMessage;
use std::collections::VecDeque;
use std::fmt;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TransportKind {
    #[default]
    Udp,
    Tcp,
    Tls,
    Loopback,
}

impl TransportKind {
    pub fn via_token(self) -> &'static str {
        match self {
            Self::Udp => "UDP",
            Self::Tcp => "TCP",
            Self::Tls => "TLS",
            Self::Loopback => "UDP",
        }
    }

    pub fn uri_param(self) -> &'static str {
        match self {
            Self::Udp => "udp",
            Self::Tcp => "tcp",
            Self::Tls => "tls",
            Self::Loopback => "udp",
        }
    }

    pub fn default_port(self) -> u16 {
        match self {
            Self::Tls => 5061,
            Self::Udp | Self::Tcp | Self::Loopback => 5060,
        }
    }

    pub fn is_reliable(self) -> bool {
        matches!(self, Self::Tcp | Self::Tls)
    }

    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_uppercase().as_str() {
            "TCP" => Self::Tcp,
            "TLS" => Self::Tls,
            "LOOPBACK" => Self::Loopback,
            _ => Self::Udp,
        }
    }
}

impl fmt::Display for TransportKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Udp => "UDP",
            Self::Tcp => "TCP",
            Self::Tls => "TLS",
            Self::Loopback => "LOOPBACK",
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TransportPacket {
    pub remote: String,
    pub transport: TransportKind,
    pub message: SipMessage,
}

pub trait SipTransport {
    fn kind(&self) -> TransportKind;
    fn local_addr(&self) -> String;
    fn send(&mut self, dest: &str, msg: &SipMessage) -> TelephonyResult<()>;
    fn poll_recv(&mut self) -> Vec<TransportPacket>;
}

/// Deterministic in-memory loopback transport for tests and WASM browser debugging.
#[derive(Clone, Debug, Default)]
pub struct LoopbackTransport {
    pub local: String,
    pub outbound: VecDeque<TransportPacket>,
    pub inbound: VecDeque<TransportPacket>,
}

impl LoopbackTransport {
    pub fn new(local: impl Into<String>) -> Self {
        Self {
            local: local.into(),
            outbound: VecDeque::new(),
            inbound: VecDeque::new(),
        }
    }

    pub fn inject_inbound(&mut self, from: impl Into<String>, message: SipMessage) {
        self.inbound.push_back(TransportPacket {
            remote: from.into(),
            transport: TransportKind::Loopback,
            message,
        });
    }

    pub fn drain_outbound(&mut self) -> Vec<TransportPacket> {
        self.outbound.drain(..).collect()
    }
}

impl SipTransport for LoopbackTransport {
    fn kind(&self) -> TransportKind {
        TransportKind::Loopback
    }

    fn local_addr(&self) -> String {
        self.local.clone()
    }

    fn send(&mut self, dest: &str, msg: &SipMessage) -> TelephonyResult<()> {
        let wire = msg.to_bytes();
        let parsed = SipMessage::parse(&wire)?;
        self.outbound.push_back(TransportPacket {
            remote: dest.to_owned(),
            transport: TransportKind::Loopback,
            message: parsed,
        });
        Ok(())
    }

    fn poll_recv(&mut self) -> Vec<TransportPacket> {
        self.inbound.drain(..).collect()
    }
}

/// Native non-blocking UDP SIP transport.
#[cfg(not(target_arch = "wasm32"))]
pub struct UdpSipTransport {
    socket: std::net::UdpSocket,
    local: String,
}

#[cfg(not(target_arch = "wasm32"))]
impl UdpSipTransport {
    pub fn bind(addr: &str) -> TelephonyResult<Self> {
        let socket = std::net::UdpSocket::bind(addr)
            .map_err(|e| TelephonyError::TransportError(format!("UDP bind {addr} failed: {e}")))?;
        socket
            .set_nonblocking(true)
            .map_err(|e| TelephonyError::TransportError(format!("UDP nonblocking failed: {e}")))?;
        let local = socket
            .local_addr()
            .map(|a| a.to_string())
            .unwrap_or_else(|_| addr.to_owned());
        Ok(Self { socket, local })
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl SipTransport for UdpSipTransport {
    fn kind(&self) -> TransportKind {
        TransportKind::Udp
    }

    fn local_addr(&self) -> String {
        self.local.clone()
    }

    fn send(&mut self, dest: &str, msg: &SipMessage) -> TelephonyResult<()> {
        let wire = msg.to_bytes();
        self.socket
            .send_to(&wire, dest)
            .map_err(|e| TelephonyError::TransportError(format!("UDP send to {dest} failed: {e}")))?;
        Ok(())
    }

    fn poll_recv(&mut self) -> Vec<TransportPacket> {
        let mut out = Vec::new();
        let mut buf = [0u8; 8192];
        loop {
            match self.socket.recv_from(&mut buf) {
                Ok((n, peer)) => {
                    if let Ok(message) = SipMessage::parse(&buf[..n]) {
                        out.push(TransportPacket {
                            remote: peer.to_string(),
                            transport: TransportKind::Udp,
                            message,
                        });
                    }
                }
                Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(_) => break,
            }
        }
        out
    }
}

/// Native non-blocking TCP SIP transport with persistent peer sockets and Content-Length stream framing.
#[cfg(not(target_arch = "wasm32"))]
pub struct TcpSipTransport {
    listener: std::net::TcpListener,
    local: String,
    peers: std::collections::HashMap<String, (std::net::TcpStream, Vec<u8>)>,
}

#[cfg(not(target_arch = "wasm32"))]
impl TcpSipTransport {
    pub fn bind(addr: &str) -> TelephonyResult<Self> {
        let listener = std::net::TcpListener::bind(addr)
            .map_err(|e| TelephonyError::TransportError(format!("TCP bind {addr} failed: {e}")))?;
        listener
            .set_nonblocking(true)
            .map_err(|e| TelephonyError::TransportError(format!("TCP nonblocking failed: {e}")))?;
        let local = listener
            .local_addr()
            .map(|a| a.to_string())
            .unwrap_or_else(|_| addr.to_owned());
        Ok(Self {
            listener,
            local,
            peers: std::collections::HashMap::new(),
        })
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl SipTransport for TcpSipTransport {
    fn kind(&self) -> TransportKind {
        TransportKind::Tcp
    }

    fn local_addr(&self) -> String {
        self.local.clone()
    }

    fn send(&mut self, dest: &str, msg: &SipMessage) -> TelephonyResult<()> {
        use std::io::Write;
        if !self.peers.contains_key(dest) {
            let stream = std::net::TcpStream::connect(dest)
                .map_err(|e| TelephonyError::TransportError(format!("TCP connect {dest} failed: {e}")))?;
            stream
                .set_nonblocking(true)
                .map_err(|e| TelephonyError::TransportError(format!("TCP nonblocking failed: {e}")))?;
            self.peers.insert(dest.to_owned(), (stream, Vec::new()));
        }
        let wire = msg.to_bytes();
        let res = if let Some((stream, _)) = self.peers.get_mut(dest) {
            stream.write_all(&wire)
        } else {
            return Err(TelephonyError::TransportError("TCP peer vanished".into()));
        };
        if let Err(e) = res {
            self.peers.remove(dest);
            return Err(TelephonyError::TransportError(format!("TCP write to {dest} failed: {e}")));
        }
        Ok(())
    }

    fn poll_recv(&mut self) -> Vec<TransportPacket> {
        use std::io::Read;
        while let Ok((stream, peer)) = self.listener.accept() {
            if stream.set_nonblocking(true).is_ok() {
                self.peers.insert(peer.to_string(), (stream, Vec::new()));
            }
        }
        let mut out = Vec::new();
        let mut closed = Vec::new();
        let mut tmp = [0u8; 4096];
        for (peer, (stream, rx_buf)) in &mut self.peers {
            loop {
                match stream.read(&mut tmp) {
                    Ok(0) => {
                        closed.push(peer.clone());
                        break;
                    }
                    Ok(n) => rx_buf.extend_from_slice(&tmp[..n]),
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                    Err(_) => {
                        closed.push(peer.clone());
                        break;
                    }
                }
            }
            loop {
                match SipMessage::parse_stream_frame(rx_buf) {
                    Ok(Some((message, consumed))) => {
                        rx_buf.drain(..consumed);
                        out.push(TransportPacket {
                            remote: peer.clone(),
                            transport: TransportKind::Tcp,
                            message,
                        });
                    }
                    Ok(None) => break,
                    Err(_) => {
                        rx_buf.clear();
                        break;
                    }
                }
            }
        }
        for peer in closed {
            self.peers.remove(&peer);
        }
        out
    }
}
