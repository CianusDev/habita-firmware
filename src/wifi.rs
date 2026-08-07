use crate::storage::WifiCredentials;
use anyhow::Result;
use esp_idf_svc::eventloop::EspSystemEventLoop;
use esp_idf_svc::hal::modem::Modem;
use esp_idf_svc::nvs::EspDefaultNvsPartition;
use esp_idf_svc::wifi::{
    AccessPointConfiguration, AuthMethod, BlockingWifi, ClientConfiguration, Configuration, EspWifi,
};

const AP_SSID: &str = "Habita-Setup";
const AP_PASSWORD: &str = "habita2027";

/// Construit la configuration du point d'accès.
/// Cet AP reste actif en permanence : c'est le filet de sécurité
/// qui garantit que le boîtier est toujours joignable.
fn ap_config() -> AccessPointConfiguration {
    AccessPointConfiguration {
        ssid: AP_SSID.try_into().unwrap(),
        password: AP_PASSWORD.try_into().unwrap(),
        auth_method: AuthMethod::WPA2Personal,
        max_connections: 4,
        ..Default::default()
    }
}

/// Démarre le Wi-Fi.
/// - Sans identifiants : mode AP seul.
/// - Avec identifiants : mode mixte (AP + Client simultanés).
pub fn start(
    modem: Modem<'static>,
    sysloop: EspSystemEventLoop,
    nvs: EspDefaultNvsPartition,
    credentials: Option<WifiCredentials>,
) -> Result<BlockingWifi<EspWifi<'static>>> {
    let esp_wifi = EspWifi::new(modem, sysloop.clone(), Some(nvs))?;
    let mut wifi = BlockingWifi::wrap(esp_wifi, sysloop)?;

    // On configure TOUJOURS le mode mixte : l'interface station doit
    // exister même sans identifiants, sinon le scan Wi-Fi échoue
    // (ESP_FAIL — rien à scanner sans interface STA).
    let client_config = match &credentials {
        Some(creds) => ClientConfiguration {
            ssid: creds.ssid.as_str().try_into().unwrap(),
            password: creds.password.as_str().try_into().unwrap(),
            auth_method: AuthMethod::None,
            ..Default::default()
        },
        _ => ClientConfiguration::default(), // SSID vide : STA active mais inutilisée
    };

    wifi.set_configuration(&Configuration::Mixed(client_config, ap_config()))?;

    match &credentials {
        Some(creds) => log::info!("Mode mixte : AP + Client ({})", creds.ssid),
        _ => log::info!("Mode AP + station inactive (scan disponible)"),
    }

    wifi.start()?;

    // Le point d'accès est opérationnel dès maintenant.
    let ap_ip = wifi.wifi().ap_netif().get_ip_info()?;
    log::info!("Point d'acces '{AP_SSID}' actif sur {:?}", ap_ip.ip);

    // Tentative de connexion à la box — l'échec n'est PAS bloquant :
    // le boîtier reste pilotable via son propre AP.
    if credentials.is_some() {
        match wifi.connect() {
            Ok(()) => {
                if let Err(e) = wifi.wait_netif_up() {
                    log::warn!("Box injoignable ({e}) — AP toujours actif");
                } else {
                    let sta_ip = wifi.wifi().sta_netif().get_ip_info()?;
                    log::info!("Connecte a la box, IP = {:?}", sta_ip.ip);
                }
            }
            Err(e) => log::warn!("Echec connexion box ({e}) — AP toujours actif"),
        }
    }

    Ok(wifi)
}
