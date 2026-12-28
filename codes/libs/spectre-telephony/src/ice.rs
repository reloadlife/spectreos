//! RFC 8445 / RFC 5245 Interactive Connectivity Establishment (ICE) session & candidate pairs.

use crate::core::{TelephonyError, TelephonyResult, next_u64};
use std::net::SocketAddr;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IceCandidateType {
    Host,
    ServerReflexive,
    PeerReflexive,
    Relay,
}

impl IceCandidateType {
    pub fn as_sdp(self) -> &'static str {
        match self {
            Self::Host => "host",
            Self::ServerReflexive => "srflx",
            Self::PeerReflexive => "prflx",
            Self::Relay => "relay",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "host" => Some(Self::Host),
            "srflx" => Some(Self::ServerReflexive),
            "prflx" => Some(Self::PeerReflexive),
            "relay" => Some(Self::Relay),
            _ => None,
        }
    }

    pub fn type_preference(self) -> u32 {
        match self {
            Self::Host => 126,
            Self::PeerReflexive => 110,
            Self::ServerReflexive => 100,
            Self::Relay => 0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IceCandidate {
    pub foundation: String,
    pub component_id: u8,
    pub transport: String,
    pub priority: u32,
    pub address: SocketAddr,
    pub cand_type: IceCandidateType,
    pub related_address: Option<SocketAddr>,
}

impl IceCandidate {
    pub fn compute_priority(cand_type: IceCandidateType, local_pref: u16, component_id: u8) -> u32 {
        (cand_type.type_preference() << 24)
            | ((local_pref as u32) << 8)
            | (256u32.saturating_sub(component_id as u32))
    }

    pub fn host(component_id: u8, address: SocketAddr) -> Self {
        Self {
            foundation: format!("H{:x}", address.port()),
            component_id,
            transport: "UDP".into(),
            priority: Self::compute_priority(IceCandidateType::Host, 65535, component_id),
            address,
            cand_type: IceCandidateType::Host,
            related_address: None,
        }
    }

    pub fn server_reflexive(component_id: u8, address: SocketAddr, base: SocketAddr) -> Self {
        Self {
            foundation: format!("S{:x}", address.port()),
            component_id,
            transport: "UDP".into(),
            priority: Self::compute_priority(IceCandidateType::ServerReflexive, 65535, component_id),
            address,
            cand_type: IceCandidateType::ServerReflexive,
            related_address: Some(base),
        }
    }

    pub fn relay(component_id: u8, address: SocketAddr, base: SocketAddr) -> Self {
        Self {
            foundation: format!("R{:x}", address.port()),
            component_id,
            transport: "UDP".into(),
            priority: Self::compute_priority(IceCandidateType::Relay, 65535, component_id),
            address,
            cand_type: IceCandidateType::Relay,
            related_address: Some(base),
        }
    }

    pub fn to_sdp_value(&self) -> String {
        let mut out = format!(
            "{} {} {} {} {} {} typ {}",
            self.foundation,
            self.component_id,
            self.transport,
            self.priority,
            self.address.ip(),
            self.address.port(),
            self.cand_type.as_sdp()
        );
        if let Some(rel) = self.related_address {
            out.push_str(&format!(" raddr {} rport {}", rel.ip(), rel.port()));
        }
        out
    }

    pub fn parse_sdp_value(val: &str) -> TelephonyResult<Self> {
        let parts: Vec<&str> = val.split_whitespace().collect();
        if parts.len() < 8 || parts[6] != "typ" {
            return Err(TelephonyError::ParseError(format!("invalid ICE candidate '{val}'")));
        }
        let foundation = parts[0].to_owned();
        let component_id = parts[1]
            .parse::<u8>()
            .map_err(|_| TelephonyError::ParseError("invalid ICE component".into()))?;
        let transport = parts[2].to_owned();
        let priority = parts[3]
            .parse::<u32>()
            .map_err(|_| TelephonyError::ParseError("invalid ICE priority".into()))?;
        let ip = parts[4]
            .parse()
            .map_err(|_| TelephonyError::ParseError("invalid ICE ip".into()))?;
        let port = parts[5]
            .parse::<u16>()
            .map_err(|_| TelephonyError::ParseError("invalid ICE port".into()))?;
        let cand_type = IceCandidateType::parse(parts[7])
            .ok_or_else(|| TelephonyError::ParseError(format!("unknown ICE type '{}'", parts[7])))?;
        let mut related_address = None;
        if let Some(ridx) = parts.iter().position(|&p| p == "raddr")
            && ridx + 3 < parts.len()
            && parts[ridx + 2] == "rport"
            && let (Ok(rip), Ok(rport)) = (parts[ridx + 1].parse(), parts[ridx + 3].parse::<u16>())
        {
            related_address = Some(SocketAddr::new(rip, rport));
        }
        Ok(Self {
            foundation,
            component_id,
            transport,
            priority,
            address: SocketAddr::new(ip, port),
            cand_type,
            related_address,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IceRole {
    Controlling,
    Controlled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IcePairState {
    Waiting,
    InProgress,
    Succeeded,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IceCandidatePair {
    pub local: IceCandidate,
    pub remote: IceCandidate,
    pub priority: u64,
    pub state: IcePairState,
    pub nominated: bool,
}

impl IceCandidatePair {
    /// RFC 5245 Section 5.7.2 pair priority formula.
    pub fn compute_priority(role: IceRole, local_prio: u32, remote_prio: u32) -> u64 {
        let (g, d) = match role {
            IceRole::Controlling => (local_prio as u64, remote_prio as u64),
            IceRole::Controlled => (remote_prio as u64, local_prio as u64),
        };
        (g.min(d) << 32) + 2 * g.max(d) + u64::from(g > d)
    }
}

/// Complete ICE connectivity-check & nomination state machine.
#[derive(Clone, Debug)]
pub struct IceSession {
    pub role: IceRole,
    pub local_ufrag: String,
    pub local_pwd: String,
    pub remote_ufrag: Option<String>,
    pub remote_pwd: Option<String>,
    pub local_candidates: Vec<IceCandidate>,
    pub remote_candidates: Vec<IceCandidate>,
    pub checklist: Vec<IceCandidatePair>,
}

impl IceSession {
    pub fn new(role: IceRole) -> Self {
        Self {
            role,
            local_ufrag: format!("{:08x}", next_u64() as u32),
            local_pwd: format!("{:016x}{:08x}", next_u64(), next_u64() as u32),
            remote_ufrag: None,
            remote_pwd: None,
            local_candidates: Vec::new(),
            remote_candidates: Vec::new(),
            checklist: Vec::new(),
        }
    }

    pub fn add_local_candidate(&mut self, cand: IceCandidate) {
        self.local_candidates.push(cand);
    }

    pub fn set_remote_credentials(&mut self, ufrag: String, pwd: String) {
        self.remote_ufrag = Some(ufrag);
        self.remote_pwd = Some(pwd);
    }

    pub fn add_remote_candidate(&mut self, cand: IceCandidate) {
        self.remote_candidates.push(cand);
    }

    /// Form and sort candidate pairs by descending RFC 5245 priority.
    pub fn form_checklist(&mut self) {
        self.checklist.clear();
        for l in &self.local_candidates {
            for r in &self.remote_candidates {
                if l.component_id == r.component_id
                    && l.address.is_ipv4() == r.address.is_ipv4()
                    && l.transport.eq_ignore_ascii_case(&r.transport)
                {
                    let priority = IceCandidatePair::compute_priority(self.role, l.priority, r.priority);
                    self.checklist.push(IceCandidatePair {
                        local: l.clone(),
                        remote: r.clone(),
                        priority,
                        state: IcePairState::Waiting,
                        nominated: false,
                    });
                }
            }
        }
        self.checklist.sort_by(|a, b| b.priority.cmp(&a.priority));
    }

    pub fn mark_check_result(&mut self, idx: usize, succeeded: bool, nominate: bool) {
        if let Some(pair) = self.checklist.get_mut(idx) {
            pair.state = if succeeded {
                IcePairState::Succeeded
            } else {
                IcePairState::Failed
            };
            if succeeded && nominate {
                pair.nominated = true;
            }
        }
    }

    pub fn selected_pair(&self) -> Option<&IceCandidatePair> {
        self.checklist
            .iter()
            .find(|p| p.nominated && p.state == IcePairState::Succeeded)
            .or_else(|| self.checklist.iter().find(|p| p.state == IcePairState::Succeeded))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ice_candidate_sdp_and_checklist_nomination() {
        let mut ice = IceSession::new(IceRole::Controlling);
        let base: SocketAddr = "192.168.1.20:40000".parse().unwrap();
        let srflx: SocketAddr = "198.51.100.7:40000".parse().unwrap();
        let c = IceCandidate::server_reflexive(1, srflx, base);
        let reparsed = IceCandidate::parse_sdp_value(&c.to_sdp_value()).unwrap();
        assert_eq!(reparsed.address, srflx);
        assert_eq!(reparsed.related_address, Some(base));

        ice.add_local_candidate(IceCandidate::host(1, base));
        ice.add_local_candidate(c);
        ice.add_remote_candidate(IceCandidate::host(1, "198.51.100.99:41000".parse().unwrap()));
        ice.form_checklist();
        assert_eq!(ice.checklist.len(), 2);
        ice.mark_check_result(0, true, true);
        assert_eq!(ice.selected_pair().unwrap().local.address, base);
    }
}
