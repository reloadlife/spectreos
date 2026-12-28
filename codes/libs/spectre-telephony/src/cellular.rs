//! Unified Cellular / ModemManager (`mmcli`) telephony backend for SpectreOS.

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CellularModemState {
    pub available: bool,
    pub carrier: String,
    pub signal_bars: u8,
}

impl Default for CellularModemState {
    fn default() -> Self {
        Self {
            available: false,
            carrier: "No SIM / Modem".into(),
            signal_bars: 0,
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn probe_modem() -> CellularModemState {
    use std::process::Command;
    let out = Command::new("mmcli").args(["-L"]).output();
    if let Ok(output) = out
        && output.status.success()
    {
        let stdout = String::from_utf8_lossy(&output.stdout);
        if stdout.contains("/Modem/") {
            return CellularModemState {
                available: true,
                carrier: "Cellular SIM".into(),
                signal_bars: 4,
            };
        }
    }
    CellularModemState::default()
}

#[cfg(not(target_arch = "wasm32"))]
pub fn dial_cellular(number: &str) -> bool {
    use std::process::Command;
    let arg = format!("--voice-create-call=number={number}");
    Command::new("mmcli")
        .args(["-m", "any", &arg])
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

#[cfg(not(target_arch = "wasm32"))]
pub fn hangup_cellular_all() {
    use std::process::Command;
    let _ = Command::new("mmcli")
        .args(["-m", "any", "--voice-hangup-all"])
        .status();
}
