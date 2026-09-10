mod channels;
mod circuits;
mod device;
mod dht22;
mod http_server;
mod ldr;
mod mdns;
mod relay;
mod safety;
mod sensors;
mod storage;
mod wifi;
use crate::{
    channels::Channels,
    safety::SafetyGuard,
    sensors::{Kind, Sensors},
    storage::Storage,
};
use esp_idf_svc::{
    eventloop::EspSystemEventLoop,
    hal::{delay::FreeRtos, gpio::PinDriver, peripherals::Peripherals},
    nvs::EspDefaultNvsPartition,
};
use relay::Relay;
use std::sync::{Arc, Mutex};

// --- Brochage ---------------------------------------------------------------
//
// Le câblage réel de la carte d'essai, et rien d'autre. Ces constantes sont la
// seule description qu'ait le firmware du matériel qui l'entoure : changer un
// fil, c'est changer une ligne ici.
//
// La déclaration des modules depuis l'application (`/config/modules`, écran 09)
// est une autre affaire, et reste à faire — étape 5 de `conception-v1.md` § 8.
// Elle ne peut pas se réduire à un réglage : associer une broche à un pilote se
// fait au démarrage, quand `Peripherals::take()` distribue les broches une fois
// pour toutes. Un capteur déclaré à chaud demanderait de prendre toutes les
// broches candidates au démarrage et de choisir ensuite quel pilote y poser.
//
// ⚠️ Ces numéros sont **descriptifs** : c'est `peripherals.pins.gpio23` qui lie
// réellement le pilote à la broche, et le compilateur ne peut pas vérifier que
// les deux concordent. Ils existent parce que l'application les affiche —
// `GPIO 23` sous une tuile de module. Le relais, lui, n'a pas de constante :
// son numéro n'est publié nulle part.

/// Capteur DHT22 — température et humidité ambiantes.
pub const GPIO_DHT22: u8 = 23;

/// Photorésistance — luminosité relative. Broche d'entrée seule, sur ADC1.
pub const GPIO_LDR: u8 = 34;

fn main() -> anyhow::Result<()> {
    esp_idf_svc::sys::link_patches();
    esp_idf_svc::log::EspLogger::initialize_default();

    let peripherals = Peripherals::take()?;

    // Les deux canaux du module double relais : `IN1` sur GPIO 4, `IN2` sur
    // GPIO 27. L'ordre de ce vecteur **est** la numérotation de l'API : le
    // premier élément répond à `/relay/1/on`. Les intervertir donnerait un
    // boîtier qui commute le mauvais départ sans qu'aucun test logiciel ne s'en
    // aperçoive — seul le claquement du bon relais le dit.
    //
    // ⚠️ Ce bloc vient avant le Wi-Fi, la NVS et le serveur, et doit y rester :
    // entre le reset et l'appel à `Relay::new`, les broches sont des entrées qui
    // flottent, et ce module — actif au niveau bas — voit alors ses deux relais
    // coller (les deux LED de canal s'allument à chaque redémarrage, sans que
    // personne l'ait demandé). Le logiciel ne peut pas supprimer cette fenêtre,
    // rien ne tourne avant `main` ; la construire ici, avant les initialisations
    // qui prennent des dizaines de millisecondes, la ramène au strict minimum du
    // démarrage. Le correctif complet est matériel : résistances de tirage sur
    // `IN1`/`IN2` vers 3V3 — voir `CLAUDE.md`, § « Avant le premier raccordement
    // au 230 V ».
    //
    // Canal 2 sur GPIO 27, et non GPIO 12 : GPIO 12 (MTDI) est une broche de
    // strapping dont le niveau au reset fixe la tension d'alimentation de la
    // flash. Le module relais, en tirant `IN2` vers son niveau de repos, la
    // maintenait haute au reset — flash mal alimentée, la carte ne démarrait
    // plus (`invalid header: 0xffffffff` en boucle). GPIO 27, 26 et 25 n'ont
    // aucune fonction de démarrage. Le câble de `IN2` est à déplacer sur GPIO 27.
    let canal_1 = SafetyGuard::new(Relay::new(PinDriver::output(peripherals.pins.gpio4)?)?);
    let canal_2 = SafetyGuard::new(Relay::new(PinDriver::output(peripherals.pins.gpio27)?)?);
    let channels = Arc::new(Mutex::new(Channels::new(vec![canal_1, canal_2])));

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

    // Capteurs additionnels. Les mesures vivent en RAM et rien n'en est écrit
    // en NVS : la flash ne supporterait pas une écriture toutes les deux
    // secondes et demie, et une mesure périmée n'a de toute façon aucune
    // valeur après un redémarrage.
    let sensors = Arc::new(Mutex::new(Sensors::new(&[
        (GPIO_DHT22, Kind::Temperature),
        (GPIO_DHT22, Kind::Humidity),
        (GPIO_LDR, Kind::Light),
    ])));

    // L'échantillonnage tourne sur son propre thread, épinglé au cœur 1 :
    // lire le DHT22 immobilise le cœur cinq millisecondes, ce qui n'est
    // acceptable que loin de la pile Wi-Fi. Un échec de démarrage n'arrête pas
    // le boîtier — commuter un circuit reste possible sans capteurs.
    if let Err(e) = sensors::demarrer(
        Arc::clone(&sensors),
        peripherals.pins.gpio23,
        peripherals.adc1,
        peripherals.pins.gpio34,
    ) {
        log::error!("Capteurs non demarres ({e}) — le boitier commute quand meme");
    }

    // Le serveur doit rester vivant : on garde la variable.
    let _server = http_server::start(
        Arc::clone(&channels),
        Arc::clone(&storage),
        Arc::clone(&wifi),
        Arc::clone(&sensors),
    )?;

    // Doit rester vivant, comme le serveur.
    let _mdns = mdns::start()?;

    // Boucle principale. Elle ne surveille rien : le DHT22 mesure l'ambiance,
    // pas le boîtier, et le firmware ne coupe toujours rien de lui-même. La
    // protection thermique reste à faire, et demande une sonde au contact du
    // relais ou de l'alimentation (voir `safety.rs`). Le circuit, lui, reste
    // protégé par son DPN, comme avant Habita.
    //
    // Elle doit malgré tout exister : rendre la main depuis `main` ferait
    // redémarrer l'ESP32. Le serveur HTTP, mDNS et l'échantillonnage des
    // capteurs tournent sur leurs propres tâches.
    loop {
        FreeRtos::delay_ms(1000);
    }
}
