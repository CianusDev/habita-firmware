mod http_server;
mod mdns;
mod relay;
mod safety;
mod storage;
mod wifi;

use crate::{safety::SafetyGuard, storage::Storage};
use esp_idf_svc::{
    eventloop::EspSystemEventLoop,
    hal::{delay::FreeRtos, gpio::PinDriver, peripherals::Peripherals},
    nvs::EspDefaultNvsPartition,
};
use relay::Relay;
use std::sync::{Arc, Mutex};

fn main() -> anyhow::Result<()> {
    esp_idf_svc::sys::link_patches();
    esp_idf_svc::log::EspLogger::initialize_default();

    let peripherals = Peripherals::take()?;
    let sysloop = EspSystemEventLoop::take()?;
    let nvs = EspDefaultNvsPartition::take()?;

    // La partition NVS est utilisée à deux endroits : par notre Storage
    // (identifiants Wi-Fi) et par le driver Wi-Fi lui-même. On la clone :
    // EspDefaultNvsPartition est conçu pour ça (compteur de références interne).
    let storage = Arc::new(Mutex::new(Storage::new(nvs.clone())?));
    // Lecture des identifiants avant de démarrer le Wi-Fi
    let credentials = storage
        .lock()
        .map_err(|_| anyhow::anyhow!("verrou empoisonné"))?
        .load_wifi();

    if credentials.is_some() {
        log::info!("Identifiants Wi-Fi trouves en memoire");
    } else {
        log::info!("Aucun identifiant enregistre — mode AP seul");
    }

    // Le Wi-Fi doit rester vivant : on garde la variable.
    let wifi = Arc::new(Mutex::new(wifi::start(
        peripherals.modem,
        sysloop,
        nvs,
        credentials,
    )?));

    let pin = PinDriver::output(peripherals.pins.gpio4)?;
    let relay = Relay::new(pin);
    let guard = Arc::new(Mutex::new(SafetyGuard::new(relay)));

    // Le serveur doit rester vivant : on garde la variable.
    let _server = http_server::start(Arc::clone(&guard), Arc::clone(&storage), Arc::clone(&wifi))?;

    // Doit rester vivant, comme le serveur.
    let _mdns = mdns::start()?;

    // Boucle principale : la sécurité tourne indépendamment du HTTP.
    loop {
        {
            // Verrou pris brièvement, puis relâché immédiatement
            // pour ne pas bloquer les requêtes HTTP entrantes.
            let mut g = guard
                .lock()
                .map_err(|_| anyhow::anyhow!("verrou empoisonné"))?;
            g.check()?;
        }
        FreeRtos::delay_ms(1000);
    }
}
