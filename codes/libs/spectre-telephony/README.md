# `spectre-telephony`

Pure-Rust, zero-unsafe, zero-external-dependency telephony and SIP VoIP stack built for **SpectreOS**.

## Modules

- **`core`**: Error types (`TelephonyError`), RFC 3261 timers & `TimerWheel`, pure-Rust MD5, SHA-256, SHA-1/HMAC-SHA1, CRC-32, Base64, AES-128 / AES-CTR, and branch/tag/Call-ID generators.
- **`stun`** & **`ice`**: RFC 5389 STUN Binding, RFC 5766 TURN attributes, native UDP reflexive probe, and RFC 8445/5245 ICE candidate pair & connectivity-check session.
- **`uri`**, **`msg`**, **`auth`**, **`resolve`**: RFC 3261 `sip:`/`sips:` & RFC 3966 `tel:` URIs, SIP parser/serializer (compact headers, folding, TCP stream framing), RFC 2617/7616 HTTP Digest auth (`MD5`, `MD5-sess`, `SHA-256`), and RFC 3263 target resolution.
- **`transport`**, **`transaction`**, **`dialog`**, **`presence`**: Non-blocking UDP & TCP SIP transports + `LoopbackTransport`, full RFC 3261 Chapter 17 Client & Server transaction state machines, `SipDialog` (with `Route`/`Record-Route`), `RegClient`, `InviteSession` (INVITE auth retry, 100rel `PRACK`, re-INVITE hold/resume, `REFER` transfer), and RFC 3428/3856 `MESSAGE` & `SUBSCRIBE`/`NOTIFY` PIDF presence.
- **`sdp`**, **`srtp`**, **`rtp`**, **`codec`**, **`jbuf`**, **`conference`**, **`media_engine`**: RFC 4566/3264 SDP Offer/Answer + SDES `a=crypto:`, RFC 3711 AES-128-CTR + HMAC-SHA1-80 SRTP, RFC 3550/4733 RTP/RTCP/DTMF, G.711 PCMU/PCMA, L16 (8kHz/16kHz), linear resampler, DTMF/progress tone generator, Adaptive Jitter Buffer + PLC + MOS telemetry, multi-port PCM `ConferenceBridge` with VAD, and native UDP RTP media transport.
- **`cellular`**: Unified Cellular SIM / ModemManager (`mmcli`) abstraction.
- **`ua`**: High-level multi-account, multi-call `UserAgent` engine combining SIP and Cellular lines.

## License & Upstream Attribution

`spectre-telephony` is licensed under **GPL-3.0-only** (see the repository root [LICENSE](../../../LICENSE)).

Its layered telephony architecture and protocol coverage were designed after studying [PJSIP / PJPROJECT](https://www.pjsip.org/) (`https://github.com/pjsip/pjproject`, revision `85bd1f5c2e1227eb73ae6ffac65b52947e580f25`), Copyright © Teluu Inc. and Benny Prijono, licensed under **GNU GPL v2 or later** (and commercial license). No C/C++ source files from PJPROJECT are copied or linked into `spectre-telephony`; all protocols, codecs, cryptography, and state machines are independently implemented in Rust under `GPL-3.0-only` (compatible with GPL-2.0-or-later). No endorsement by Teluu Inc. is implied. See [THIRD_PARTY_NOTICES.md](../../../THIRD_PARTY_NOTICES.md).

## Running tests

```bash
cargo test --manifest-path codes/libs/spectre-telephony/Cargo.toml
```
