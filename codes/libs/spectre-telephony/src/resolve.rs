//! RFC 3263 SIP target resolution (host/port/transport selection & native socket lookup).

use crate::transport::TransportKind;
use crate::uri::{SipUri, UriScheme};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedTarget {
    pub host: String,
    pub port: u16,
    pub transport: TransportKind,
}

impl ResolvedTarget {
    pub fn socket_string(&self) -> String {
        format!("{}:{}", self.host, self.port)
    }
}

/// Resolve a SIP URI into its target host, port, and transport per RFC 3263 rules.
pub fn resolve_sip_uri(uri: &SipUri, fallback_transport: TransportKind) -> ResolvedTarget {
    let transport = if uri.scheme == UriScheme::Sips {
        TransportKind::Tls
    } else if let Some(Some(t)) = uri.param("transport") {
        TransportKind::parse(t)
    } else {
        fallback_transport
    };
    let port = uri.port.unwrap_or_else(|| transport.default_port());
    ResolvedTarget {
        host: uri.host.clone(),
        port,
        transport,
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn resolve_socket_addrs(target: &ResolvedTarget) -> Vec<std::net::SocketAddr> {
    use std::net::ToSocketAddrs;
    target
        .socket_string()
        .to_socket_addrs()
        .map(|it| it.collect())
        .unwrap_or_default()
}
