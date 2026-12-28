# Changelog

## 0.1.0 — Initial Release

- Native SpectreOS Phone application (`org.spectreos.Phone`) built on `libbhoo` and `spectre-telephony`.
- Dual-mode calling supporting both Cellular SIM (ModemManager / `mmcli`) and SpectreOS's pure-Rust SIP/VoIP stack (`SIP` / `SIPS` / `SDP` / `RTP` / `SRTP` / `STUN` / `TURN` / `ICE` / `DTMF`).
- Material You T9 dialpad, Recents call log with Missed/SIP filters, searchable Contacts with `tel:` and `sip:` addresses, SIP Account Manager with registration status and quick account creation, full-screen In-Call UI (Mute, DTMF keypad, Speaker, Hold, RTP quality telemetry), and Incoming Call sheet.
- Standalone Wayland binary (`spectre-phone`), Nix flake (`flake.nix`), and debug-only WASM workbench integration (`cargo test-web`).
