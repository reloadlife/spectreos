//! NetworkManager lifecycle for the standalone Wayland client.
//! The Shiraz manager, headless previews and screenshot mode never start a worker.
use spectre_settings::{
    SettingsPage, SystemState,
    state::{WifiNetwork, WifiOperation, WifiPassword},
    wifi_nmcli::NmcliWifiBackend,
    wifi_service::WifiService,
};

pub(super) struct WifiHost {
    enabled: bool,
    service: Option<WifiService>,
    profile: bool,
}

impl WifiHost {
    pub(super) fn new(enabled: bool) -> Self {
        Self {
            enabled,
            service: None,
            profile: std::env::var("SPECTRE_SETTINGS_PROFILE_WIFI").as_deref() == Ok("1"),
        }
    }

    /// The worker only wakes nmcli on its scan interval or an explicit action.
    /// Use timed wakeups to collect results without driving a continuous render loop.
    pub(super) fn poll(&mut self, page: &SettingsPage, sys: &mut SystemState) -> Option<f64> {
        if !self.enabled
            || !matches!(
                page,
                SettingsPage::Home
                    | SettingsPage::Network
                    | SettingsPage::Internet
                    | SettingsPage::SavedWifiNetworks
                    | SettingsPage::WifiDetails(_)
                    | SettingsPage::WifiPreferences
                    | SettingsPage::WifiPassword(_)
            )
        {
            self.service = None;
            return None;
        }
        let starting = self.service.is_none();
        let radio = self
            .service
            .get_or_insert_with(|| WifiService::new(Box::new(NmcliWifiBackend::start()), sys));
        let changed = radio.poll(sys);
        if self.profile && (changed || (starting && sys.wifi_available)) {
            // Diagnostics must never include network names, addresses or credentials.
            let active = sys.wifi_networks.iter().find(|n| n.connected);
            eprintln!(
                "settings-wifi connected={} saved={} secured={} open={} address={} gateway={} dns={}",
                sys.wifi_connected,
                active.is_some_and(|n| n.profile.is_some()),
                sys.wifi_networks.iter().filter(|n| n.secured).count(),
                sys.wifi_networks.iter().filter(|n| !n.secured).count(),
                active.is_some_and(|n| !n.link.ipv4.is_empty() || !n.link.ipv6.is_empty()),
                active.is_some_and(|n| !n.link.gateway.is_empty()),
                active.is_some_and(|n| !n.link.dns.is_empty()),
            );
        }
        let pending = sys.wifi_connecting.is_some()
            || (sys.wifi_share_request.is_some() && sys.wifi_qr.is_none());
        Some(if starting || pending {
            0.1
        } else if sys.wifi_available {
            1.0
        } else {
            0.5
        })
    }

    pub(super) fn sync_radios(&mut self, sys: &SystemState) {
        if let Some(service) = &mut self.service {
            service.sync_from_state(sys);
        }
    }

    pub(super) fn join(&mut self, network: WifiNetwork, password: Option<WifiPassword>) {
        if let Some(service) = &mut self.service {
            service.join(network, password);
        }
    }

    pub(super) fn manage(&mut self, network: WifiNetwork, op: WifiOperation) {
        if let Some(service) = &mut self.service {
            service.manage(network, op);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use spectre_settings::wifi_service::{WifiBackend, WifiStatus};
    use std::sync::{Arc, Mutex};

    #[derive(Default)]
    struct Radio {
        actions: Arc<Mutex<Vec<bool>>>,
        polls: u32,
    }
    impl WifiBackend for Radio {
        fn poll(&mut self) -> Option<WifiStatus> {
            self.polls += 1;
            (self.polls == 2).then_some(WifiStatus {
                available: true,
                enabled: true,
                connected: true,
                ..Default::default()
            })
        }
        fn set_enabled(&mut self, on: bool) {
            self.actions.lock().unwrap().push(on)
        }
        fn set_airplane(&mut self, _: bool) {
            panic!("no airplane change requested")
        }
    }

    #[test]
    fn previews_and_manager_never_start_a_radio() {
        let mut host = WifiHost::new(false);
        let mut sys = SystemState::default();
        for page in [
            SettingsPage::Home,
            SettingsPage::Internet,
            SettingsPage::Shiraz,
        ] {
            assert_eq!(host.poll(&page, &mut sys), None);
            assert!(host.service.is_none());
        }
    }

    #[test]
    fn live_link_is_applied_before_user_changes_are_sent() {
        let mut sys = SystemState::default();
        let radio = Radio::default();
        let actions = radio.actions.clone();
        let mut host = WifiHost::new(true);
        host.service = Some(WifiService::new(Box::new(radio), &mut sys));
        assert_eq!(host.poll(&SettingsPage::Internet, &mut sys), Some(1.0));
        assert!(sys.wifi_enabled && sys.wifi_connected);
        host.sync_radios(&sys);
        assert!(actions.lock().unwrap().is_empty());
        sys.wifi_enabled = false;
        host.sync_radios(&sys);
        host.sync_radios(&sys);
        assert_eq!(actions.lock().unwrap().as_slice(), &[false]);
        assert_eq!(host.poll(&SettingsPage::Shiraz, &mut sys), None);
        assert!(host.service.is_none());
    }
}
