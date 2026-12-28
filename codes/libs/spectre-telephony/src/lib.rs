//! `spectre-telephony`: SpectreOS pure-Rust telephony and SIP VoIP stack.
//!
//! Licensed under GPL-3.0-only. Architecture and protocol coverage inspired by
//! PJSIP / PJPROJECT (Copyright Teluu Inc. & Benny Prijono, GPL-2.0-or-later);
//! independently implemented in pure Rust with zero external dependencies.

pub mod auth;
pub mod cellular;
pub mod codec;
pub mod conference;
pub mod core;
pub mod dialog;
pub mod ice;
pub mod jbuf;
pub mod media_engine;
pub mod msg;
pub mod presence;
pub mod resolve;
pub mod rtp;
pub mod sdp;
pub mod srtp;
pub mod stun;
pub mod transaction;
pub mod transport;
pub mod ua;
pub mod uri;

pub use cellular::CellularModemState;
pub use codec::{AudioCodec, ToneGenerator, resample_linear};
pub use conference::{ConferenceBridge, PortId};
pub use core::{TelephonyError, TelephonyResult};
pub use dialog::{InviteState, RegState};
pub use ice::{IceCandidate, IceCandidateType, IceRole, IceSession};
pub use jbuf::{JitterBuffer, MediaQualityStats};
pub use presence::{PidfPresence, PresenceStatus};
pub use srtp::{SdesCrypto, SrtpContext};
pub use transport::{LoopbackTransport, SipTransport, TransportKind};
pub use ua::{AccountId, CallDirection, CallId, CallLine, SipAccountConfig, UaEvent, UserAgent};

#[cfg(test)]
mod integration_tests {
    use super::*;
    use crate::msg::{Method, SipMessage};
    use crate::sdp::{MediaDirection, SdpSession};

    fn demo_cfg() -> SipAccountConfig {
        SipAccountConfig {
            display_name: "Alice".into(),
            username: "alice".into(),
            domain: "sip.spectre.foo".into(),
            password: "secret-password".into(),
            proxy: Some("127.0.0.1".into()),
            port: 5060,
            transport: TransportKind::Loopback,
            stun_server: Some("stun.spectre.foo:3478".into()),
            enable_srtp: true,
            expires_secs: 3600,
            auto_register: true,
        }
    }

    #[test]
    fn full_register_401_digest_and_invite_407_srtp_hold_transfer_bye() {
        let mut ua = UserAgent::new(LoopbackTransport::new("10.0.0.2:5060"), "10.0.0.2", 5060);
        let acc = ua.add_account(demo_cfg());

        // 1. REGISTER -> 401 -> Auth REGISTER -> 200 OK
        ua.register_account(acc, 0).unwrap();
        let reg1 = ua.transport.drain_outbound();
        let mut unauth = SipMessage::response_from_request(&reg1[0].message, 401, "Unauthorized");
        unauth.add_header("WWW-Authenticate", "Digest realm=\"sip.spectre.foo\", nonce=\"n1\", qop=\"auth\"");
        ua.transport.inject_inbound("127.0.0.1:5060", unauth);
        ua.poll(50);

        let reg2 = ua.transport.drain_outbound();
        assert!(reg2[0].message.header("Authorization").is_some());
        let mut reg_ok = SipMessage::response_from_request(&reg2[0].message, 200, "OK");
        reg_ok.add_header("Expires", "3600");
        ua.transport.inject_inbound("127.0.0.1:5060", reg_ok);
        ua.poll(100);
        assert_eq!(ua.account(acc).unwrap().reg.state, RegState::Registered);

        // 2. INVITE -> 407 Proxy Auth -> ACK + Auth INVITE -> 180 (RSeq -> PRACK) -> 200 OK (SRTP) -> ACK
        let call_id = ua.make_call(acc, "bob", 200).unwrap();
        let inv1 = ua.transport.drain_outbound();
        assert!(inv1[0].message.body_str().contains("a=crypto:1 AES_CM_128_HMAC_SHA1_80"));

        let mut proxy_auth = SipMessage::response_from_request(&inv1[0].message, 407, "Proxy Auth Required");
        proxy_auth.add_header("Proxy-Authenticate", "Digest realm=\"sip.spectre.foo\", nonce=\"n2\", qop=\"auth\"");
        ua.transport.inject_inbound("127.0.0.1:5060", proxy_auth);
        ua.poll(250);

        let inv2_pkts = ua.transport.drain_outbound();
        assert_eq!(inv2_pkts.len(), 2); // ACK for 407 + authenticated INVITE
        assert_eq!(inv2_pkts[0].message.method(), Some(&Method::Ack));
        assert!(inv2_pkts[1].message.header("Proxy-Authorization").is_some());

        // Reliable 180 Ringing (100rel RSeq) -> automatic PRACK
        let mut ring = SipMessage::response_from_request(&inv2_pkts[1].message, 180, "Ringing");
        ring.set_header("To", "<sip:bob@sip.spectre.foo>;tag=bob1");
        ring.add_header("RSeq", "1");
        ua.transport.inject_inbound("127.0.0.1:5060", ring);
        ua.poll(300);
        let prack_pkts = ua.transport.drain_outbound();
        assert_eq!(prack_pkts[0].message.method(), Some(&Method::Prack));
        assert_eq!(prack_pkts[0].message.header("RAck"), Some("1 2 INVITE"));

        // 200 OK with SRTP SDES crypto -> ACK + encrypted media ready
        let mut ok = SipMessage::response_from_request(&inv2_pkts[1].message, 200, "OK");
        ok.set_header("To", "<sip:bob@sip.spectre.foo>;tag=bob1");
        ok.add_header("Contact", "<sip:bob@10.0.0.9:5060>");
        let remote_sdp = SdpSession::default_audio_offer(
            "10.0.0.9",
            41000,
            888,
            1,
            MediaDirection::SendRecv,
            &[],
            Some(SdesCrypto::generate(1)),
        );
        ok.set_body("application/sdp", remote_sdp.to_string().into_bytes());
        ua.transport.inject_inbound("127.0.0.1:5060", ok);
        ua.poll(350);

        assert_eq!(ua.call(call_id).unwrap().session.state, InviteState::Confirmed);
        assert!(ua.call(call_id).unwrap().media.is_encrypted());
        let _ = ua.transport.drain_outbound();

        // 3. Blind transfer via REFER + Hangup via BYE
        ua.transfer_call(call_id, "sip:carol@sip.spectre.foo", 400).unwrap();
        let ref_pkts = ua.transport.drain_outbound();
        assert_eq!(ref_pkts[0].message.method(), Some(&Method::Refer));
        assert_eq!(ref_pkts[0].message.header("Refer-To"), Some("<sip:carol@sip.spectre.foo>"));

        ua.hangup_call(call_id, 500).unwrap();
        let bye_pkts = ua.transport.drain_outbound();
        assert_eq!(bye_pkts[0].message.method(), Some(&Method::Bye));
    }

    #[test]
    fn sip_instant_message_and_presence() {
        let mut ua = UserAgent::new(LoopbackTransport::new("10.0.0.2:5060"), "10.0.0.2", 5060);
        let acc = ua.add_account(demo_cfg());
        ua.send_instant_message(acc, "bob", "Hello from SpectreOS!", 10).unwrap();
        ua.subscribe_presence(acc, "bob", 20).unwrap();
        let out = ua.transport.drain_outbound();
        assert_eq!(out[0].message.method(), Some(&Method::Message));
        assert_eq!(out[0].message.body_str(), "Hello from SpectreOS!");
        assert_eq!(out[1].message.method(), Some(&Method::Subscribe));
        assert_eq!(out[1].message.header("Event"), Some("presence"));
    }
}
