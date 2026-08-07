use crate::channels::Channels;
use crate::device::{device_id, uptime_secs, API_VERSION};
use crate::storage::Storage;
use crate::wifi::{self, NetworkStatus};
use anyhow::Result;
use esp_idf_svc::http::server::{Configuration, EspHttpConnection, EspHttpServer, Request};
use esp_idf_svc::http::Method;
use esp_idf_svc::io::Write;
use esp_idf_svc::wifi::{AuthMethod, BlockingWifi, EspWifi};
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex};

/// Alias pour alléger les signatures.
type SharedWifi = Arc<Mutex<BlockingWifi<EspWifi<'static>>>>;
type SharedChannels = Arc<Mutex<Channels>>;

// --- Contrat V1 -------------------------------------------------------------
//
// Trois règles, qui corrigent les défauts de la V0 :
//
// 1. Le **code HTTP** porte le verdict. Plus jamais 200 sur un échec : l'app ne
//    peut pas deviner qu'un « Erreur » se cache dans le corps.
// 2. Toutes les réponses sont en **JSON**, y compris les erreurs.
// 3. Les verbes ont un sens : GET ne modifie rien, toute commande est un POST.
//
// Voir `habita_app/specs/conception-v1.md`, qui fait autorité pour les deux
// dépôts.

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

/// Un canal dans la réponse `/status`.
#[derive(Serialize)]
struct RelayState {
    channel: u8,
    on: bool,
    on_duration_secs: Option<u64>,
    /// Secondes avant la coupure automatique de sécurité.
    /// L'app s'en sert pour prévenir l'utilisateur ; le boîtier, lui,
    /// coupe de toute façon sans attendre de confirmation.
    remaining_secs: Option<u64>,
}

#[derive(Serialize)]
struct DeviceStatus {
    api: u8,
    id: String,
    device: &'static str,
    firmware: &'static str,
    uptime_secs: u64,
    network: NetworkStatus,
    /// Uniquement les canaux réellement câblés — un canal annoncé mais inerte
    /// donnerait à l'app un interrupteur qui ment.
    relays: Vec<RelayState>,
}

/// Réponse d'erreur. `error` est un code stable, destiné au programme ;
/// `message` est du texte, destiné au journal de développement — l'app ne doit
/// ni l'analyser, ni l'afficher tel quel à l'utilisateur.
#[derive(Serialize)]
struct ApiError {
    error: &'static str,
    message: String,
}

/// Réponse d'une commande de relais.
#[derive(Serialize)]
struct RelayCommandResponse {
    channel: u8,
    on: bool,
}

/// Envoie une réponse JSON avec le code HTTP voulu.
fn send_json<S: Serialize>(
    request: Request<&mut EspHttpConnection>,
    status: u16,
    value: &S,
) -> Result<()> {
    let json = serde_json::to_string(value)?;
    let mut response =
        request.into_response(status, None, &[("Content-Type", "application/json")])?;
    response.write_all(json.as_bytes())?;
    Ok(())
}

fn send_error(
    request: Request<&mut EspHttpConnection>,
    status: u16,
    error: &'static str,
    message: impl Into<String>,
) -> Result<()> {
    let body = ApiError {
        error,
        message: message.into(),
    };
    log::warn!("HTTP {status} {error}: {}", body.message);
    send_json(request, status, &body)
}

/// Démarre le serveur HTTP et enregistre les routes.
/// Retourne le serveur : il doit rester vivant, sinon il s'arrête.
pub fn start(
    channels: SharedChannels,
    storage: Arc<Mutex<Storage>>,
    wifi: SharedWifi,
) -> Result<EspHttpServer<'static>> {
    let mut server = EspHttpServer::new(&Configuration::default())?;

    let nombre_canaux = channels
        .lock()
        .map_err(|_| anyhow::anyhow!("verrou empoisonné"))?
        .count();

    // --- Routes : commande des relais ---
    //
    // Une paire de routes par canal câblé, enregistrée explicitement plutôt
    // qu'avec un joker : `uri_match_wildcard` est désactivé par défaut, et deux
    // canaux ne justifient pas d'analyser l'URI à la main.
    for channel in 1..=nombre_canaux as u8 {
        for (suffixe, allumer) in [("on", true), ("off", false)] {
            let canaux = Arc::clone(&channels);
            // `fn_handler` veut un chemin de durée de vie 'static : on fuite
            // volontairement ces quelques octets, une fois au démarrage. Ils
            // vivent aussi longtemps que le serveur, donc que le firmware.
            let chemin: &'static str =
                Box::leak(format!("/relay/{channel}/{suffixe}").into_boxed_str());

            server.fn_handler(chemin, Method::Post, move |request| {
                let resultat = canaux
                    .lock()
                    .map_err(|_| anyhow::anyhow!("verrou empoisonné"))
                    .map(|mut c| {
                        c.guard_mut(channel).map(|g| {
                            if allumer {
                                g.request_on()
                            } else {
                                g.request_off()
                            }
                        })
                    });

                match resultat {
                    // Le canal existe et la commande a abouti.
                    Ok(Some(Ok(()))) => send_json(
                        request,
                        200,
                        &RelayCommandResponse {
                            channel,
                            on: allumer,
                        },
                    ),
                    // Le canal existe mais le GPIO a refusé.
                    Ok(Some(Err(e))) => {
                        send_error(request, 503, "relay_unavailable", e.to_string())
                    }
                    // Route enregistrée pour un canal disparu : ne peut arriver
                    // que si le câblage change sans que les routes suivent.
                    Ok(None) => send_error(
                        request,
                        404,
                        "unknown_channel",
                        format!("canal {channel} inconnu"),
                    ),
                    Err(e) => send_error(request, 503, "internal", e.to_string()),
                }
            })?;
        }
    }

    // --- Route : scanner les réseaux Wi-Fi disponibles ---
    let wifi_scan = Arc::clone(&wifi);
    server.fn_handler("/wifi/scan", Method::Get, move |request| {
        let scan = wifi_scan
            .lock()
            .map_err(|_| anyhow::anyhow!("verrou empoisonné"))
            .and_then(|mut w| w.scan().map_err(anyhow::Error::from));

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

                send_json(request, 200, &networks)
            }
            // Un scan raté n'est plus une liste vide : l'app ne pouvait pas
            // distinguer « aucun réseau » de « la radio n'a pas répondu ».
            Err(e) => send_error(request, 503, "scan_failed", e.to_string()),
        }
    })?;

    // --- Route : enregistrer les identifiants Wi-Fi ---
    let storage_cfg = Arc::clone(&storage);
    server.fn_handler("/config/wifi", Method::Post, move |mut request| {
        // 512 octets : un SSID de 32 et une clé WPA2 de 63 tiennent large, avec
        // de la marge pour l'échappement JSON des caractères spéciaux.
        let mut buf = [0u8; 512];
        let len = request.read(&mut buf)?;

        let parsed: Result<WifiConfigRequest, _> = serde_json::from_slice(&buf[..len]);

        let config = match parsed {
            Ok(config) => config,
            Err(e) => {
                return send_error(request, 400, "invalid_json", e.to_string());
            }
        };

        let ecriture = storage_cfg
            .lock()
            .map_err(|_| anyhow::anyhow!("verrou empoisonné"))
            .and_then(|mut st| st.save_wifi(&config.ssid, &config.password));

        match ecriture {
            Ok(()) => {
                log::info!("Identifiants enregistres — redemarrage dans 2s");
                planifier_redemarrage();
                send_json(request, 200, &StatusResponse { status: "ok" })
            }
            Err(e) => send_error(request, 503, "storage_failed", e.to_string()),
        }
    })?;

    // --- Route : état du boîtier (source de vérité) ---
    let channels_status = Arc::clone(&channels);
    let wifi_status = Arc::clone(&wifi);
    server.fn_handler("/status", Method::Get, move |request| {
        let relays = channels_status
            .lock()
            .map_err(|_| anyhow::anyhow!("verrou empoisonné"))
            .map(|c| {
                c.iter()
                    .map(|(channel, guard)| RelayState {
                        channel,
                        on: guard.is_on(),
                        on_duration_secs: guard.on_duration_secs(),
                        remaining_secs: guard.remaining_secs(),
                    })
                    .collect::<Vec<_>>()
            });

        let network = wifi_status
            .lock()
            .map_err(|_| anyhow::anyhow!("verrou empoisonné"))
            .and_then(|w| wifi::status(&w));

        match (relays, network) {
            (Ok(relays), Ok(network)) => send_json(
                request,
                200,
                &DeviceStatus {
                    api: API_VERSION,
                    id: device_id(),
                    device: "Habita",
                    firmware: env!("CARGO_PKG_VERSION"),
                    uptime_secs: uptime_secs(),
                    network,
                    relays,
                },
            ),
            (Err(e), _) | (_, Err(e)) => send_error(request, 503, "unavailable", e.to_string()),
        }
    })?;

    // --- Route : effacer les identifiants Wi-Fi et redémarrer ---
    let storage_reset = Arc::clone(&storage);
    server.fn_handler("/config/reset", Method::Post, move |request| {
        let effacement = storage_reset
            .lock()
            .map_err(|_| anyhow::anyhow!("verrou empoisonné"))
            .and_then(|mut st| st.clear_wifi());

        match effacement {
            Ok(()) => {
                log::info!("Reset Wi-Fi — redemarrage dans 2s");
                planifier_redemarrage();
                send_json(request, 200, &StatusResponse { status: "ok" })
            }
            Err(e) => send_error(request, 503, "storage_failed", e.to_string()),
        }
    })?;

    log::info!("Serveur HTTP demarre (API v{API_VERSION}, {nombre_canaux} canal/canaux)");
    Ok(server)
}

/// Redémarre le boîtier après un court délai.
///
/// Le délai laisse le temps à la réponse HTTP de partir : redémarrer
/// immédiatement laisserait l'app sans verdict, incapable de distinguer un
/// enregistrement réussi d'un échec.
fn planifier_redemarrage() {
    std::thread::spawn(|| {
        std::thread::sleep(std::time::Duration::from_secs(2));
        unsafe {
            esp_idf_svc::sys::esp_restart();
        }
    });
}
