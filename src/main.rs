mod channels;
mod circuits;
mod device;
mod http_server;
mod mdns;
mod relay;
mod safety;
mod storage;
mod wifi;
use crate::{channels::Channels, safety::SafetyGuard, storage::Storage};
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

    // Un seul relais est câblé aujourd'hui, sur GPIO 4. Le contrat expose donc
    // un seul canal : annoncer un canal 2 inerte donnerait à l'application un
    // interrupteur qui ne commande rien. Câbler le second relais consiste à
    // ajouter son garde à ce vecteur — les routes et `/status` suivent seuls.
    let canal_1 = SafetyGuard::new(Relay::new(PinDriver::output(peripherals.pins.gpio4)?));
    let channels = Arc::new(Mutex::new(Channels::new(vec![canal_1])));

    // Le serveur doit rester vivant : on garde la variable.
    let _server = http_server::start(
        Arc::clone(&channels),
        Arc::clone(&storage),
        Arc::clone(&wifi),
    )?;

    // Doit rester vivant, comme le serveur.
    let _mdns = mdns::start()?;

    // Boucle principale. Elle ne surveille rien aujourd'hui : la seule
    // protection autonome envisagée est thermique, et la sonde n'existe pas
    // encore côté matériel (voir `safety.rs`). Le circuit reste protégé par son
    // DPN, comme avant Habita.
    //
    // Elle doit malgré tout exister : rendre la main depuis `main` ferait
    // redémarrer l'ESP32. Le serveur HTTP et mDNS tournent sur leurs propres
    // tâches ; c'est ici que la lecture de température viendra se brancher.
    loop {
        FreeRtos::delay_ms(1000);
    }
}
