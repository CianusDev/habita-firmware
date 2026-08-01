use anyhow::Result;
use esp_idf_svc::eventloop::EspSystemEventLoop;
use esp_idf_svc::hal::modem::Modem;
use esp_idf_svc::nvs::EspDefaultNvsPartition;
use esp_idf_svc::wifi::{
    AccessPointConfiguration, AuthMethod, BlockingWifi, ClientConfiguration, Configuration, EspWifi,
};

// ⚠️ À ne jamais committer avec de vraies valeurs — voir note plus bas.
const WIFI_SSID: &str = "WIFI_SSID";
const WIFI_PASSWORD: &str = "WIFI_PASSWORD";

pub fn connect(
    modem: Modem<'static>,
    sysloop: EspSystemEventLoop,
    nvs: EspDefaultNvsPartition,
) -> Result<BlockingWifi<EspWifi<'static>>> {
    let esp_wifi = EspWifi::new(modem, sysloop.clone(), Some(nvs))?;
    let mut wifi = BlockingWifi::wrap(esp_wifi, sysloop)?;

    wifi.set_configuration(&Configuration::Client(ClientConfiguration {
        ssid: WIFI_SSID.try_into().unwrap(),
        password: WIFI_PASSWORD.try_into().unwrap(),
        auth_method: AuthMethod::WPA2Personal,
        ..Default::default()
    }))?;

    wifi.start()?;
    log::info!("Wi-Fi: démarrage...");
    // --- Diagnostic temporaire : lister les réseaux visibles ---
    let scan_result = wifi.scan()?;
    for ap in scan_result.iter() {
        log::info!(
            "Réseau trouvé : {} | canal {} | signal {} dBm | auth {:?}",
            ap.ssid,
            ap.channel,
            ap.signal_strength,
            ap.auth_method
        );
    }
    // --- Fin du diagnostic ---
    wifi.connect()?;
    log::info!("Wi-Fi: connecté, attente de l'IP...");

    wifi.wait_netif_up()?;
    let ip_info = wifi.wifi().sta_netif().get_ip_info()?;
    log::info!("Wi-Fi: prêt — adresse IP = {:?}", ip_info.ip);

    Ok(wifi)
}

/// SSID du réseau créé par le boîtier lui-même.
const AP_SSID: &str = "Habita-Setup";

/// Mot de passe du réseau du boîtier.
/// ⚠️ Minimum 8 caractères pour du WPA2.
const AP_PASSWORD: &str = "habita1234";

/// Démarre le boîtier en mode Point d'Accès :
/// il crée son propre réseau Wi-Fi, sans dépendre d'une box.
pub fn start_access_point(
    modem: Modem<'static>,
    sysloop: EspSystemEventLoop,
    nvs: EspDefaultNvsPartition,
) -> Result<BlockingWifi<EspWifi<'static>>> {
    let esp_wifi = EspWifi::new(modem, sysloop.clone(), Some(nvs))?;
    let mut wifi = BlockingWifi::wrap(esp_wifi, sysloop)?;

    wifi.set_configuration(&Configuration::AccessPoint(AccessPointConfiguration {
        ssid: AP_SSID.try_into().unwrap(),
        password: AP_PASSWORD.try_into().unwrap(),
        auth_method: AuthMethod::WPA2Personal,
        channel: 1,
        max_connections: 4,
        ..Default::default()
    }))?;

    wifi.start()?;
    wifi.wait_netif_up()?;

    let ip_info = wifi.wifi().ap_netif().get_ip_info()?;
    log::info!("Mode AP actif — SSID: {AP_SSID}");
    log::info!("Adresse du boitier : {:?}", ip_info.ip);

    Ok(wifi)
}
