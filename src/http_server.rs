use crate::safety::SafetyGuard;
use crate::storage::Storage;
use anyhow::Result;
use esp_idf_svc::http::server::{Configuration, EspHttpServer};
use esp_idf_svc::http::Method;
use esp_idf_svc::io::Write;
use esp_idf_svc::wifi::{AuthMethod, BlockingWifi, EspWifi};
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex};

/// Alias pour alléger les signatures.
type SharedWifi = Arc<Mutex<BlockingWifi<EspWifi<'static>>>>;

#[derive(Serialize)]
struct NetworkInfo {
    ssid: String,
    rssi: i8,
    secure: bool,
}

#[derive(Deserialize)]
struct WifiConfigRequest {
    ssid: String,
    password: String,
}

#[derive(Serialize)]
struct StatusResponse {
    status: &'static str,
}

/// Démarre le serveur HTTP et enregistre les routes.
/// Retourne le serveur : il doit rester vivant, sinon il s'arrête.
pub fn start(
    guard: Arc<Mutex<SafetyGuard<'static>>>,
    storage: Arc<Mutex<Storage>>,
    wifi: SharedWifi,
) -> Result<EspHttpServer<'static>> {
    let mut server = EspHttpServer::new(&Configuration::default())?;

    // --- Route : activer le relais ---
    let guard_on = Arc::clone(&guard);
    server.fn_handler("/relay/on", Method::Get, move |request| {
        let result = guard_on
            .lock()
            .map_err(|_| anyhow::anyhow!("verrou empoisonné"))
            .and_then(|mut g| g.request_on());

        let mut response = request.into_ok_response()?;
        match result {
            Ok(()) => response.write_all(b"Relais active\n")?,
            Err(e) => {
                log::error!("Erreur activation relais: {e}");
                response.write_all(b"Erreur\n")?
            }
        }
        Ok::<(), anyhow::Error>(())
    })?;

    // --- Route : désactiver le relais ---
    let guard_off = Arc::clone(&guard);
    server.fn_handler("/relay/off", Method::Get, move |request| {
        let result = guard_off
            .lock()
            .map_err(|_| anyhow::anyhow!("verrou empoisonné"))
            .and_then(|mut g| g.request_off());

        let mut response = request.into_ok_response()?;
        match result {
            Ok(()) => response.write_all(b"Relais desactive\n")?,
            Err(e) => {
                log::error!("Erreur desactivation relais: {e}");
                response.write_all(b"Erreur\n")?
            }
        }
        Ok::<(), anyhow::Error>(())
    })?;

    // --- Route : scanner les réseaux Wi-Fi disponibles ---
    let wifi_scan = Arc::clone(&wifi);
    server.fn_handler("/wifi/scan", Method::Get, move |request| {
        let scan = wifi_scan
            .lock()
            .map_err(|_| anyhow::anyhow!("verrou empoisonné"))
            .and_then(|mut w| w.scan().map_err(anyhow::Error::from));

        let mut response = request.into_ok_response()?;
        match scan {
            Ok(aps) => {
                let networks: Vec<NetworkInfo> = aps
                    .iter()
                    .map(|ap| NetworkInfo {
                        ssid: ap.ssid.to_string(),
                        rssi: ap.signal_strength,
                        secure: !matches!(ap.auth_method, None | Some(AuthMethod::None)),
                    })
                    .collect();

                // serde_json gère l'échappement des caractères spéciaux
                let json = serde_json::to_string(&networks)?;
                response.write_all(json.as_bytes())?;
            }
            Err(e) => {
                log::error!("Erreur scan Wi-Fi: {e}");
                response.write_all(b"[]")?;
            }
        }
        Ok::<(), anyhow::Error>(())
    })?;

    // --- Route : enregistrer les identifiants Wi-Fi ---
    let storage_cfg = Arc::clone(&storage);
    server.fn_handler("/config/wifi", Method::Post, move |mut request| {
        let mut buf = [0u8; 256];
        let len = request.read(&mut buf)?;

        // Parsing typé : échoue proprement si le JSON est malformé
        // ou si un champ manque.
        let parsed: Result<WifiConfigRequest, _> = serde_json::from_slice(&buf[..len]);

        let mut response = request.into_ok_response()?;
        let status = match parsed {
            Ok(config) => {
                let result = storage_cfg
                    .lock()
                    .map_err(|_| anyhow::anyhow!("verrou empoisonné"))
                    .and_then(|mut st| st.save_wifi(&config.ssid, &config.password));

                match result {
                    Ok(()) => {
                        log::info!("Identifiants enregistres — redemarrage dans 2s");
                        std::thread::spawn(|| {
                            std::thread::sleep(std::time::Duration::from_secs(2));
                            unsafe {
                                esp_idf_svc::sys::esp_restart();
                            }
                        });
                        "ok"
                    }
                    Err(e) => {
                        log::error!("Erreur sauvegarde: {e}");
                        "error"
                    }
                }
            }
            Err(e) => {
                log::warn!("JSON invalide: {e}");
                "invalid"
            }
        };

        let json = serde_json::to_string(&StatusResponse { status })?;
        response.write_all(json.as_bytes())?;
        Ok::<(), anyhow::Error>(())
    })?;

    log::info!("Serveur HTTP demarre");
    Ok(server)
}

/// Extrait la valeur d'un champ JSON simple : {"cle":"valeur"}
/// ⚠️ Ne gère pas les caractères échappés (\" ou \\) — dette technique
/// assumée pour la V1, à remplacer par serde_json si le protocole grandit.
fn extract_json_field(json: &str, key: &str) -> Option<String> {
    let pattern = format!("\"{key}\"");
    let start = json.find(&pattern)? + pattern.len();
    let rest = &json[start..];
    let colon = rest.find(':')? + 1;
    let rest = &rest[colon..];
    let quote_start = rest.find('"')? + 1;
    let rest = &rest[quote_start..];
    let quote_end = rest.find('"')?;
    Some(rest[..quote_end].to_string())
}
