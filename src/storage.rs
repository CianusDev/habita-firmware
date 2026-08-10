use crate::circuits::Config;
use anyhow::{bail, Result};
use esp_idf_svc::nvs::{EspDefaultNvsPartition, EspNvs, NvsDefault};

/// Espace de noms dans la NVS : évite les collisions avec
/// les données stockées par d'autres composants (dont le driver Wi-Fi).
const NAMESPACE: &str = "habita";

const KEY_SSID: &str = "wifi_ssid";
const KEY_PASSWORD: &str = "wifi_pass";
const KEY_CIRCUITS: &str = "circuits";

/// Taille maximale du document de mise en service, en octets.
///
/// Deux circuits nommés, calibrés et signés par leur installateur tiennent dans
/// 500 octets environ ; 1 Ko laisse de quoi ajouter un champ sans y revenir.
/// Sans commune mesure avec la NVS disponible — la borne existe pour donner un
/// refus net plutôt qu'une écriture tronquée.
pub const MAX_CIRCUITS_OCTETS: usize = 1024;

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
    ///
    /// **N'efface pas la mise en service.** Changer de réseau Wi-Fi n'a rien à
    /// voir avec le câblage du tableau : perdre les noms et calibres posés par
    /// l'électricien parce que l'utilisateur a changé de box serait une
    /// destruction de travail, pas une remise à zéro.
    pub fn clear_wifi(&mut self) -> Result<()> {
        self.nvs.remove(KEY_SSID)?;
        self.nvs.remove(KEY_PASSWORD)?;
        log::info!("Identifiants Wi-Fi effaces");
        Ok(())
    }

    /// Lit la mise en service. Rend une configuration vide si rien n'est
    /// enregistré — un boîtier neuf n'est pas un boîtier en panne.
    ///
    /// Un document illisible est traité comme absent, avec un avertissement au
    /// journal : refuser de démarrer parce que la NVS contient du JSON abîmé
    /// rendrait le boîtier impilotable, alors que le relais, lui, fonctionne
    /// toujours. L'installateur n'aurait plus qu'à tout reprendre.
    pub fn load_circuits(&self) -> Config {
        // Tampon sur le tas : cette méthode est appelée depuis une tâche du
        // serveur HTTP, dont la pile est étroite.
        let mut buf = vec![0u8; MAX_CIRCUITS_OCTETS];

        let json = match self.nvs.get_str(KEY_CIRCUITS, &mut buf) {
            Ok(Some(json)) => json,
            Ok(_) => return Config::default(),
            Err(e) => {
                log::warn!("Lecture des circuits impossible ({e}) — configuration vide");
                return Config::default();
            }
        };

        match serde_json::from_str::<Config>(json) {
            Ok(mut config) => {
                // Les valeurs dérivées ne sont jamais crues sur parole, même
                // venant de notre propre NVS : un firmware plus ancien a pu y
                // écrire un `max_watts` calculé autrement.
                config.normaliser();
                config
            }
            Err(e) => {
                log::warn!("Circuits illisibles en NVS ({e}) — configuration vide");
                Config::default()
            }
        }
    }

    /// Enregistre la mise en service. Écriture en un seul bloc : une
    /// configuration partiellement écrite décrirait une installation qui
    /// n'existe pas.
    pub fn save_circuits(&mut self, config: &Config) -> Result<()> {
        let json = serde_json::to_string(config)?;

        if json.len() > MAX_CIRCUITS_OCTETS {
            bail!(
                "configuration de {} octets, maximum {MAX_CIRCUITS_OCTETS}",
                json.len()
            );
        }

        self.nvs.set_str(KEY_CIRCUITS, &json)?;
        log::info!(
            "Mise en service enregistree ({} circuit(s))",
            config.circuits.len()
        );
        Ok(())
    }
}
