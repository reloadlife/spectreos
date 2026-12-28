# SpectreOS Phone (`spectre-phone`, `org.spectreos.Phone`)

Native SpectreOS Phone & SIP VoIP application built on **libbhoo** and **spectre-telephony** (SpectreOS's pure-Rust telephony and SIP stack).

## Features

- **Dual-line calling**: Switch seamlessly between Cellular SIM (`ModemManager`) and one or more SIP VoIP accounts (`spectre-telephony`).
- **Keypad**: Material You T9/DTMF dialpad with quick contact matching and one-tap line selection.
- **Recents**: Call history with All / Missed / SIP filters and one-tap redial.
- **Contacts**: Contacts supporting both phone numbers (`tel:`) and SIP URIs (`sip:user@domain`).
- **SIP Accounts**: Multi-account SIP manager with live registration status, UDP/TCP/TLS transport selection, STUN/TURN/ICE & SRTP support, codec info (`PCMU / PCMA / L16`), and Register/Unregister controls.
- **In-Call & Incoming UI**: Mute, Speaker, Hold (SIP re-INVITE `sendonly`), in-call RFC 4733 DTMF keypad, live RTP jitter/MOS telemetry, and Incoming Call answer/decline overlay.

## Development

```bash
cd codes/apps/phone
cargo app-test
cargo dev
cargo test-web
cargo test-web-check
```
