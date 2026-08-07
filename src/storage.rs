use anyhow::Result;
use esp_idf_svc::nvs::{EspDefaultNvsPartition, EspNvs, NvsDefault};

/// Espace de noms dans la NVS : évite les collisions avec
/// les données stockées par d'autres composants (dont le driver Wi-Fi).
const NAMESPACE: &str = "habita";

const KEY_SSID: &str = "wifi_ssid";
const KEY_PASSWORD: &str = "wifi_pass";

/// Identifiants du réseau domestique de l'utilisateur.
pub struct WifiCredentials {
    pub ssid: String,
    pub password: String,
}

pub struct Storage {
    nvs: EspNvs<NvsDefault>,
}

impl Storage {
    pub fn new(partition: EspDefaultNvsPartition) -> Result<Self> {
        // `true` = ouvrir en lecture/écriture
        let nvs = EspNvs::new(partition, NAMESPACE, true)?;
        Ok(Self { nvs })
    }

    /// Lit les identifiants enregistrés, s'il y en a.
    pub fn load_wifi(&self) -> Option<WifiCredentials> {
        let mut ssid_buf = [0u8; 64];
        let mut pass_buf = [0u8; 128];

        let ssid = self.nvs.get_str(KEY_SSID, &mut ssid_buf).ok()??;
        let password = self.nvs.get_str(KEY_PASSWORD, &mut pass_buf).ok()??;

        if ssid.is_empty() {
            return None;
        }

        Some(WifiCredentials {
            ssid: ssid.to_string(),
            password: password.to_string(),
        })
    }

    /// Enregistre les identifiants de façon persistante.
    pub fn save_wifi(&mut self, ssid: &str, password: &str) -> Result<()> {
        self.nvs.set_str(KEY_SSID, ssid)?;
        self.nvs.set_str(KEY_PASSWORD, password)?;
        log::info!("Identifiants Wi-Fi enregistres (SSID: {ssid})");
        Ok(())
    }

    /// Efface les identifiants — le boîtier repassera en AP seul.
    pub fn clear_wifi(&mut self) -> Result<()> {
        self.nvs.remove(KEY_SSID)?;
        self.nvs.remove(KEY_PASSWORD)?;
        log::info!("Identifiants Wi-Fi effaces");
        Ok(())
    }
}
