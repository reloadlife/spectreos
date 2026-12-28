//! Complete RFC 3261 Chapter 17 SIP Client & Server Transaction Layer.

use crate::core::timers;
use crate::msg::{Method, SipMessage};
use crate::transport::TransportKind;
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransactionRole {
    InviteClient,
    NonInviteClient,
    InviteServer,
    NonInviteServer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransactionState {
    Calling,
    Trying,
    Proceeding,
    Completed,
    Confirmed,
    Terminated,
}

#[derive(Clone, Debug)]
pub struct SipTransaction {
    pub key: String,
    pub role: TransactionRole,
    pub state: TransactionState,
    pub method: Method,
    pub transport: TransportKind,
    pub dest: String,
    pub request: SipMessage,
    pub last_response: Option<SipMessage>,
    pub retransmit_interval_ms: u64,
    pub next_retransmit_at_ms: Option<u64>,
    pub timeout_at_ms: u64,
    pub retransmits: u32,
}

#[derive(Clone, Debug)]
pub enum TransactionEvent {
    Retransmit { dest: String, message: SipMessage },
    TimedOut { key: String, method: Method },
    Terminated { key: String },
}

#[derive(Clone, Debug, Default)]
pub struct TransactionManager {
    txs: HashMap<String, SipTransaction>,
}

impl TransactionManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn make_key(branch: &str, method: &Method) -> String {
        format!("{branch}:{}", method.as_str())
    }

    pub fn start_client(
        &mut self,
        request: SipMessage,
        dest: String,
        transport: TransportKind,
        now_ms: u64,
    ) -> String {
        let method = request.method().cloned().unwrap_or(Method::Options);
        let branch = request
            .top_via()
            .map(|v| v.branch)
            .unwrap_or_else(crate::core::generate_branch);
        let key = Self::make_key(&branch, &method);
        let is_invite = method == Method::Invite;
        let role = if is_invite {
            TransactionRole::InviteClient
        } else {
            TransactionRole::NonInviteClient
        };
        let state = if is_invite {
            TransactionState::Calling
        } else {
            TransactionState::Trying
        };
        let next_retransmit = if transport.is_reliable() {
            None
        } else {
            Some(now_ms + timers::T1_MS)
        };
        let timeout = now_ms + if is_invite { timers::TIMER_B_MS } else { timers::TIMER_F_MS };

        self.txs.insert(
            key.clone(),
            SipTransaction {
                key: key.clone(),
                role,
                state,
                method,
                transport,
                dest,
                request,
                last_response: None,
                retransmit_interval_ms: timers::T1_MS,
                next_retransmit_at_ms: next_retransmit,
                timeout_at_ms: timeout,
                retransmits: 0,
            },
        );
        key
    }

    pub fn start_server(
        &mut self,
        request: SipMessage,
        remote: String,
        transport: TransportKind,
        now_ms: u64,
    ) -> String {
        let method = request.method().cloned().unwrap_or(Method::Options);
        let branch = request
            .top_via()
            .map(|v| v.branch)
            .unwrap_or_else(crate::core::generate_branch);
        let key = Self::make_key(&branch, &method);
        let is_invite = method == Method::Invite;
        let role = if is_invite {
            TransactionRole::InviteServer
        } else {
            TransactionRole::NonInviteServer
        };
        let state = if is_invite {
            TransactionState::Proceeding
        } else {
            TransactionState::Trying
        };

        self.txs.insert(
            key.clone(),
            SipTransaction {
                key: key.clone(),
                role,
                state,
                method,
                transport,
                dest: remote,
                request,
                last_response: None,
                retransmit_interval_ms: timers::TIMER_G_MS,
                next_retransmit_at_ms: None,
                timeout_at_ms: now_ms + if is_invite { timers::TIMER_H_MS } else { timers::TIMER_J_MS },
                retransmits: 0,
            },
        );
        key
    }

    /// Record a response sent by a Server Transaction (drives Timer G/H/J per RFC 3261 17.2).
    pub fn on_server_response(&mut self, resp: &SipMessage, now_ms: u64) -> Option<TransactionState> {
        let branch = resp.top_via()?.branch;
        let cseq = resp.cseq()?;
        let key = Self::make_key(&branch, &cseq.method);
        let tx = self.txs.get_mut(&key)?;
        let code = resp.status_code()?;
        tx.last_response = Some(resp.clone());

        match tx.role {
            TransactionRole::InviteServer => match code {
                100..=199 => tx.state = TransactionState::Proceeding,
                200..=299 => {
                    tx.state = TransactionState::Terminated;
                    tx.next_retransmit_at_ms = None;
                }
                300..=699 => {
                    tx.state = TransactionState::Completed;
                    tx.retransmit_interval_ms = timers::TIMER_G_MS;
                    tx.next_retransmit_at_ms = if tx.transport.is_reliable() {
                        None
                    } else {
                        Some(now_ms + timers::TIMER_G_MS)
                    };
                    tx.timeout_at_ms = now_ms + timers::TIMER_H_MS;
                }
                _ => {}
            },
            TransactionRole::NonInviteServer => match code {
                100..=199 => tx.state = TransactionState::Proceeding,
                200..=699 => {
                    tx.state = TransactionState::Completed;
                    tx.next_retransmit_at_ms = None;
                    tx.timeout_at_ms = now_ms + if tx.transport.is_reliable() { 0 } else { timers::TIMER_J_MS };
                }
                _ => {}
            },
            _ => {}
        }
        Some(tx.state)
    }

    /// Transition an Invite Server Transaction from `Completed` to `Confirmed` on ACK receipt.
    pub fn on_ack(&mut self, ack: &SipMessage, now_ms: u64) -> Option<TransactionState> {
        let branch = ack.top_via()?.branch;
        let key = Self::make_key(&branch, &Method::Invite);
        let tx = self.txs.get_mut(&key)?;
        if tx.role == TransactionRole::InviteServer && tx.state == TransactionState::Completed {
            tx.state = TransactionState::Confirmed;
            tx.next_retransmit_at_ms = None;
            tx.timeout_at_ms = now_ms + if tx.transport.is_reliable() { 0 } else { timers::TIMER_I_MS };
        }
        Some(tx.state)
    }

    pub fn on_response(&mut self, resp: &SipMessage, now_ms: u64) -> Option<TransactionState> {
        let branch = resp.top_via()?.branch;
        let cseq = resp.cseq()?;
        let key = Self::make_key(&branch, &cseq.method);
        let tx = self.txs.get_mut(&key)?;
        let code = resp.status_code()?;
        tx.last_response = Some(resp.clone());

        match tx.role {
            TransactionRole::InviteClient => match code {
                100..=199 => {
                    tx.state = TransactionState::Proceeding;
                    tx.next_retransmit_at_ms = None;
                }
                200..=299 => {
                    tx.state = TransactionState::Terminated;
                    tx.next_retransmit_at_ms = None;
                }
                300..=699 => {
                    tx.state = TransactionState::Completed;
                    tx.next_retransmit_at_ms = None;
                    tx.timeout_at_ms = now_ms + if tx.transport.is_reliable() { 0 } else { timers::TIMER_D_MS };
                }
                _ => {}
            },
            TransactionRole::NonInviteClient => match code {
                100..=199 => tx.state = TransactionState::Proceeding,
                200..=699 => {
                    tx.state = TransactionState::Completed;
                    tx.next_retransmit_at_ms = None;
                    tx.timeout_at_ms = now_ms + if tx.transport.is_reliable() { 0 } else { timers::TIMER_K_MS };
                }
                _ => {}
            },
            _ => {}
        }

        Some(tx.state)
    }

    pub fn poll_timers(&mut self, now_ms: u64) -> Vec<TransactionEvent> {
        let mut events = Vec::new();
        let mut to_remove = Vec::new();

        for (key, tx) in &mut self.txs {
            if tx.state == TransactionState::Terminated {
                to_remove.push(key.clone());
                continue;
            }
            if now_ms >= tx.timeout_at_ms {
                let was_completed = matches!(tx.state, TransactionState::Completed | TransactionState::Confirmed);
                tx.state = TransactionState::Terminated;
                if was_completed {
                    events.push(TransactionEvent::Terminated { key: key.clone() });
                } else {
                    events.push(TransactionEvent::TimedOut {
                        key: key.clone(),
                        method: tx.method.clone(),
                    });
                }
                to_remove.push(key.clone());
                continue;
            }

            if let Some(next_rt) = tx.next_retransmit_at_ms
                && now_ms >= next_rt
            {
                tx.retransmits += 1;
                let msg = match tx.role {
                    TransactionRole::InviteClient | TransactionRole::NonInviteClient => tx.request.clone(),
                    _ => match &tx.last_response {
                        Some(r) => r.clone(),
                        None => continue,
                    },
                };
                events.push(TransactionEvent::Retransmit {
                    dest: tx.dest.clone(),
                    message: msg,
                });
                tx.retransmit_interval_ms = match tx.role {
                    TransactionRole::InviteClient => tx.retransmit_interval_ms * 2,
                    _ => (tx.retransmit_interval_ms * 2).min(timers::T2_MS),
                };
                tx.next_retransmit_at_ms = Some(now_ms + tx.retransmit_interval_ms);
            }
        }

        for k in to_remove {
            self.txs.remove(&k);
        }

        events
    }

    pub fn get(&self, key: &str) -> Option<&SipTransaction> {
        self.txs.get(key)
    }
}
