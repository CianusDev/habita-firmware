use crate::device::{ap_password, device_name};
use crate::storage::WifiCredentials;
use anyhow::{anyhow, Result};
use esp_idf_svc::eventloop::EspSystemEventLoop;
use esp_idf_svc::hal::modem::Modem;
use esp_idf_svc::nvs::EspDefaultNvsPartition;
use esp_idf_svc::wifi::{
    AccessPointConfiguration, AuthMethod, BlockingWifi, ClientConfiguration, Configuration, EspWifi,
};
use serde::Serialize;

/// SSID du point d'accès, dérivé du MAC : unique par boîtier.
/// Même valeur que le nom d'hôte mDNS (`device_name`), volontairement :
/// ex. réseau « habita-a407ac » → http://habita-a407ac.local
fn ap_ssid() -> String {
    device_name()
}

/// Chemin réseau par lequel le boîtier est joignable, tel que rapporté à l'app.
///
/// Elle en a besoin pour **nommer la liaison en permanence** : le nom du réseau
/// domestique en mode box, « Direct » sur le point d'accès. Jamais un
/// « Connecté » générique — l'utilisateur doit pouvoir diagnostiquer une perte
/// de portée sans ouvrir les réglages.
#[derive(Serialize)]
pub struct NetworkStatus {
    /// `ap` ou `sta`.
    pub mode: &'static str,
    /// Réseau du boîtier en mode AP, réseau rejoint en mode STA.
    pub ssid: String,
    /// Nul en mode point d'accès : le boîtier n'a personne à mesurer.
    pub rssi: Option<i8>,
    pub ip: String,
}

/// Lit le SSID et le niveau de signal du réseau auquel la station est associée.
///
/// Passe par l'API C d'ESP-IDF : `esp-idf-svc` n'expose pas le RSSI de la
/// station. `zeroed()` plutôt qu'un `Default` — les structures générées par
/// bindgen n'en ont pas toutes, et un enregistrement de zéros est une entrée
/// valide que la fonction C remplira entièrement en cas de succès.
fn sta_ap_info() -> Option<(String, i8)> {
    let mut info: esp_idf_svc::sys::wifi_ap_record_t = unsafe { core::mem::zeroed() };

    let rc = unsafe { esp_idf_svc::sys::esp_wifi_sta_get_ap_info(&mut info) };
    if rc != 0 {
        return None;
    }

    // `ssid` est un tableau C de 33 octets terminé par un zéro : on s'arrête au
    // premier, sans quoi le nom traînerait des caractères nuls.
    let ssid = info
        .ssid
        .iter()
        .take_while(|&&octet| octet != 0)
        .map(|&octet| octet as char)
        .collect();

    Some((ssid, info.rssi))
}

/// État réseau courant du boîtier.
///
/// Le mode mixte est permanent : le point d'accès ne s'éteint jamais. Ce qui
/// distingue les deux modes n'est donc pas la configuration, mais le fait que la
/// station soit **effectivement associée** à la box.
pub fn status(wifi: &BlockingWifi<EspWifi<'static>>) -> Result<NetworkStatus> {
    if wifi.is_connected().unwrap_or(false) {
        let ip = wifi.wifi().sta_netif().get_ip_info()?.ip.to_string();
        let (ssid, rssi) = match sta_ap_info() {
            Some((ssid, rssi)) => (ssid, Some(rssi)),
            None => (String::new(), None),
        };
        return Ok(NetworkStatus {
            mode: "sta",
            ssid,
            rssi,
            ip,
        });
    }

    Ok(NetworkStatus {
        mode: "ap",
        ssid: ap_ssid(),
        rssi: None,
        ip: wifi.wifi().ap_netif().get_ip_info()?.ip.to_string(),
    })
}

/// Construit la configuration du point d'accès.
/// Cet AP reste actif en permanence : c'est le filet de sécurité
/// qui garantit que le boîtier est toujours joignable.
///
/// SSID et mot de passe sont tous deux dérivés du MAC : chaque boîtier
/// a donc ses propres identifiants, personne n'est partagé entre unités.
fn ap_config() -> Result<AccessPointConfiguration> {
    // `ssid`/`password` sont des heapless::String (taille fixe, sans
    // allocation heap). Elles ne se construisent qu'à partir d'un &str,
    // d'où le `.as_str()` avant `.try_into()`. L'erreur renvoyée par
    // heapless est `()`, sans contexte : on la remplace par un message.
    let ssid = ap_ssid();
    let password = ap_password()?;

    Ok(AccessPointConfiguration {
        ssid: ssid
            .as_str()
            .try_into()
            .map_err(|_| anyhow!("SSID du point d'acces trop long : {ssid}"))?,
        password: password
            .as_str()
            .try_into()
            .map_err(|_| anyhow!("mot de passe du point d'acces trop long"))?,
        auth_method: AuthMethod::WPA2Personal,
        max_connections: 4,
        ..Default::default()
    })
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

    wifi.set_configuration(&Configuration::Mixed(client_config, ap_config()?))?;

    match &credentials {
        Some(creds) => log::info!("Mode mixte : AP + Client ({})", creds.ssid),
        _ => log::info!("Mode AP + station inactive (scan disponible)"),
    }

    wifi.start()?;

    // Le point d'accès est opérationnel dès maintenant.
    let ap_ip = wifi.wifi().ap_netif().get_ip_info()?;
    log::info!("Point d'acces '{}' actif sur {:?}", ap_ssid(), ap_ip.ip);
    // Le mot de passe n'est nulle part ailleurs : il est recalculé à chaque
    // démarrage à partir du MAC. C'est cette ligne de log qui permet de le
    // relever pour l'imprimer sur l'etiquette du boitier en production.
    log::info!("Mot de passe du point d'acces : {}", ap_password()?);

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
