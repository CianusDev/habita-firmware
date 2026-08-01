use crate::safety::SafetyGuard;
use anyhow::Result;
use esp_idf_svc::http::server::{Configuration, EspHttpServer};
use esp_idf_svc::http::Method;
use esp_idf_svc::io::Write;
use std::sync::{Arc, Mutex};

/// Démarre le serveur HTTP et enregistre les routes de contrôle.
/// Retourne le serveur : il doit rester vivant, sinon il s'arrête.
pub fn start(guard: Arc<Mutex<SafetyGuard<'static>>>) -> Result<EspHttpServer<'static>> {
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

    log::info!("Serveur HTTP demarre");
    Ok(server)
}
