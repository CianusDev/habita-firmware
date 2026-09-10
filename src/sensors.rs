//! Capteurs additionnels : ce que le boîtier mesure en plus de commuter.
//!
//! ## Deux règles qui expliquent toute la structure
//!
//! **1. Un capteur ne se lit jamais dans un gestionnaire HTTP.** Le DHT22 exige
//! deux secondes entre deux trames et immobilise le cœur pendant cinq
//! millisecondes ; l'application interroge `/status` toutes les cinq secondes,
//! et parfois depuis deux téléphones. Lire à la demande donnerait une réponse
//! lente, un capteur maltraité, et des mesures différentes selon qui demande.
//!
//! Un thread d'échantillonnage lit donc à son rythme et **dépose** ses valeurs
//! ici ; `/status` ne fait que recopier le dernier dépôt. C'est le même principe
//! que le reste du produit : le boîtier est la source de vérité, l'application
//! en est le miroir.
//!
//! **2. Une mesure ne s'écrit jamais en NVS.** La flash de l'ESP32 supporte un
//! nombre fini d'effacements ; une écriture par échantillon la détruirait en
//! quelques mois. Les mesures vivent en RAM et disparaissent au redémarrage,
//! comme l'état des relais. Seuls des **événements** — le journal de l'étape 3 —
//! auront le droit d'être écrits.
//!
//! ## Ce que l'application reçoit
//!
//! Chaque mesure porte sa valeur, son âge et son éventuel défaut :
//!
//! ```json
//! {"gpio":23,"kind":"temperature","unit":"°C","value":27.4,"age_secs":2,
//!  "fault":null}
//! ```
//!
//! `value` et `fault` peuvent coexister : c'est alors la **dernière valeur
//! connue**, avec la raison pour laquelle elle ne se rafraîchit plus. Le couple
//! `age_secs` + `fault` dit tout ce qu'il faut pour l'afficher honnêtement,
//! plutôt que de faire disparaître un chiffre sans explication.

use std::sync::{Arc, Mutex};
use std::thread;

use anyhow::Result;
use esp_idf_svc::hal::adc::oneshot::{AdcChannelDriver, AdcDriver};
use esp_idf_svc::hal::adc::ADC1;
use esp_idf_svc::hal::cpu::Core;
use esp_idf_svc::hal::delay::FreeRtos;
use esp_idf_svc::hal::gpio::{Gpio23, Gpio34, PinDriver, Pull};
use esp_idf_svc::hal::task::thread::ThreadSpawnConfiguration;
use serde::Serialize;

use crate::device::uptime_secs;
use crate::{dht22, ldr};

/// Période d'échantillonnage.
///
/// Calée sur la contrainte du DHT22 — deux secondes entre deux trames — avec
/// une marge : viser exactement la limite du capteur, c'est la franchir dès que
/// l'ordonnanceur prend du retard. La photorésistance, qui n'a aucune
/// contrainte, suit le même rythme : rien ne justifie de la lire plus souvent
/// que ce que l'application affiche.
const PERIODE_MS: u32 = dht22::INTERVALLE_MIN_MS + 500;

/// Un relevé au journal série toutes les `RESUME_TOUS_LES` périodes, soit
/// environ trente secondes.
///
/// Le compromis : journaliser chaque échantillon noierait le port série d'un
/// boîtier qui tourne des heures, mais ne rien journaliser rendrait le câblage
/// impossible à mettre au point — c'est la seule fenêtre sur la tension lue par
/// la photorésistance, que l'API ne publie pas.
const RESUME_TOUS_LES: u32 = 12;

/// Ce qu'un capteur mesure.
///
/// L'unité est portée par le type et non saisie ailleurs : c'est ce qui garantit
/// qu'une température ne partira jamais en pourcentage.
#[derive(Serialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Temperature,
    Humidity,
    Light,
}

impl Kind {
    pub const fn unit(self) -> &'static str {
        match self {
            Kind::Temperature => "°C",
            Kind::Humidity => "%",
            Kind::Light => "%",
        }
    }
}

/// Une mesure telle qu'elle part dans `/status`.
///
/// `age_secs` plutôt qu'un horodatage : le boîtier n'a pas d'horloge avant
/// l'étape 3, et une durée écoulée reste juste sans savoir quelle heure il est.
#[derive(Serialize)]
pub struct SensorState {
    pub gpio: u8,
    pub kind: Kind,
    pub unit: &'static str,
    pub value: Option<f64>,
    pub age_secs: Option<u64>,
    pub fault: Option<&'static str>,
}

/// Une mesure et ce qu'on sait de sa fraîcheur.
struct Mesure {
    gpio: u8,
    kind: Kind,
    valeur: Option<f64>,
    /// `uptime_secs` au moment de la dernière valeur retenue.
    mesuree_a: u64,
    defaut: Option<&'static str>,
}

/// Les mesures du boîtier, partagées entre le thread d'échantillonnage et le
/// serveur HTTP.
///
/// La liste est **fixée au démarrage** à partir du câblage réel : rien ne s'y
/// ajoute à l'exécution. Un capteur en panne reste donc dans la liste, avec son
/// défaut — le faire disparaître laisserait l'utilisateur sans explication
/// devant un écran qui perd une tuile.
pub struct Sensors {
    mesures: Vec<Mesure>,
}

impl Sensors {
    /// Déclare les mesures produites par le matériel câblé.
    pub fn new(declarees: &[(u8, Kind)]) -> Self {
        let mesures = declarees
            .iter()
            .map(|&(gpio, kind)| Mesure {
                gpio,
                kind,
                valeur: None,
                mesuree_a: 0,
                // Tant qu'aucune trame n'est arrivée, l'absence de valeur n'est
                // pas une panne : c'est un capteur qu'on n'a pas encore
                // interrogé. L'application distingue les deux.
                defaut: None,
            })
            .collect();

        log::info!("Capteurs: {} mesure(s) declaree(s)", declarees.len());
        Self { mesures }
    }

    /// Dépose une valeur fraîche et efface le défaut éventuel.
    pub fn publier(&mut self, gpio: u8, kind: Kind, valeur: f64) {
        if let Some(mesure) = self.trouver(gpio, kind) {
            // Arrondi au dixième : le DHT22 ne donne pas mieux, et sans cet
            // arrondi une division binaire ferait apparaître des `61.90000001`
            // dans le JSON.
            mesure.valeur = Some((valeur * 10.0).round() / 10.0);
            mesure.mesuree_a = uptime_secs();
            mesure.defaut = None;
        }
    }

    /// Signale un défaut sur toutes les mesures d'une broche.
    ///
    /// **La dernière valeur est conservée.** Une lecture ratée n'annule pas la
    /// précédente : c'est `age_secs` qui dira qu'elle vieillit, et `fault`
    /// pourquoi. Effacer la valeur ferait clignoter l'écran à chaque trame
    /// perdue, alors qu'il s'en perd régulièrement.
    pub fn signaler_defaut(&mut self, gpio: u8, code: &'static str) {
        for mesure in self.mesures.iter_mut().filter(|m| m.gpio == gpio) {
            mesure.defaut = Some(code);
        }
    }

    /// Instantané destiné à `/status`.
    pub fn etat(&self) -> Vec<SensorState> {
        let maintenant = uptime_secs();

        self.mesures
            .iter()
            .map(|mesure| SensorState {
                gpio: mesure.gpio,
                kind: mesure.kind,
                unit: mesure.kind.unit(),
                value: mesure.valeur,
                // Pas d'âge sans valeur : `0` se lirait « à l'instant ».
                age_secs: mesure
                    .valeur
                    .map(|_| maintenant.saturating_sub(mesure.mesuree_a)),
                fault: mesure.defaut,
            })
            .collect()
    }

    fn trouver(&mut self, gpio: u8, kind: Kind) -> Option<&mut Mesure> {
        self.mesures
            .iter_mut()
            .find(|m| m.gpio == gpio && m.kind == kind)
    }
}

/// Démarre l'échantillonnage sur un thread dédié.
///
/// **Épinglé au cœur 1**, alors que le Wi-Fi et le serveur HTTP tournent sur le
/// cœur 0. Ce n'est pas un réglage de performance : le DHT22 se lit
/// interruptions masquées, et `interrupt::free` ne masque que celles du cœur
/// courant. Sur le cœur 0, ces cinq millisecondes retarderaient la pile Wi-Fi ;
/// sur le cœur 1, elles ne gênent personne.
///
/// Les pilotes sont construits **dans** le thread : ils encapsulent des poignées
/// ESP-IDF qui n'ont pas vocation à traverser les threads. Ce sont les broches
/// nues, encore inertes, qui sont transmises.
pub fn demarrer(
    partage: Arc<Mutex<Sensors>>,
    broche_dht22: Gpio23<'static>,
    adc1: ADC1<'static>,
    broche_ldr: Gpio34<'static>,
) -> Result<()> {
    ThreadSpawnConfiguration {
        name: Some(c"capteurs"),
        stack_size: 4096,
        priority: 5,
        pin_to_core: Some(Core::Core1),
        ..Default::default()
    }
    .set()?;

    let lance = thread::Builder::new()
        .stack_size(4096)
        .spawn(move || boucle(&partage, broche_dht22, adc1, broche_ldr));

    // Rétablir la configuration par défaut : elle est **globale au processus**,
    // et tout thread créé ensuite — y compris par ESP-IDF — hériterait sinon de
    // l'épinglage au cœur 1.
    ThreadSpawnConfiguration::default().set()?;

    lance?;
    Ok(())
}

/// Boucle d'échantillonnage. Ne rend jamais la main tant que les pilotes
/// tiennent.
fn boucle(
    partage: &Arc<Mutex<Sensors>>,
    broche_dht22: Gpio23<'static>,
    adc1: ADC1<'static>,
    broche_ldr: Gpio34<'static>,
) {
    let gpio_dht22 = crate::GPIO_DHT22;
    let gpio_ldr = crate::GPIO_LDR;

    // Collecteur ouvert avec tirage : voir `dht22`. Le tirage interne ne
    // remplace pas la résistance externe, il évite seulement que la ligne
    // flotte avant qu'elle soit posée.
    let mut ligne = match PinDriver::input_output_od(broche_dht22, Pull::Up) {
        Ok(ligne) => ligne,
        Err(e) => {
            log::error!("Capteurs: GPIO {gpio_dht22} inutilisable ({e})");
            marquer(partage, gpio_dht22, "init");
            return;
        }
    };

    // Le canal analogique possède son pilote d'ADC plutôt que de l'emprunter :
    // c'est ce qui lui permet de vivre dans une variable locale sans lier sa
    // durée de vie à une autre.
    let mut canal = match AdcDriver::new(adc1)
        .and_then(|adc| AdcChannelDriver::new(adc, broche_ldr, &ldr::configuration()))
    {
        Ok(canal) => canal,
        Err(e) => {
            log::error!("Capteurs: ADC1 sur GPIO {gpio_ldr} inutilisable ({e})");
            marquer(partage, gpio_ldr, "init");
            return;
        }
    };

    // Relâcher la ligne **avant** l'attente qui suit. `input_output_od` ne pose
    // que la direction et le tirage ; le registre de sortie vaut zéro après un
    // reset, et en collecteur ouvert ce zéro tire activement la ligne à la
    // masse. La laisser ainsi ferait voir au DHT22 un niveau bas de 1,5 s —
    // soit un signal de réveil qui n'en finit pas — au lieu du repos qu'il
    // attend pendant son initialisation.
    if let Err(e) = ligne.set_high() {
        log::error!("Capteurs: GPIO {gpio_dht22} non relachable ({e})");
        marquer(partage, gpio_dht22, "init");
        return;
    }

    // Le DHT22 a besoin d'une seconde après la mise sous tension avant de
    // répondre. Sans cette attente, la première trame échoue systématiquement
    // et le journal de démarrage affiche une erreur qui n'en est pas une.
    FreeRtos::delay_ms(1_500);

    let mut cycles: u32 = 0;
    let mut dernier_defaut: Option<&'static str> = None;

    loop {
        // Le résumé périodique sert la mise au point du câblage : il donne la
        // tension brute de la photorésistance, que l'API ne publie pas.
        let resume = cycles % RESUME_TOUS_LES == 0;
        cycles = cycles.wrapping_add(1);

        match canal.read() {
            Ok(mv) => {
                let pourcentage = ldr::pourcentage(mv);
                if resume {
                    log::info!("LDR GPIO {gpio_ldr}: {mv} mV -> {pourcentage:.0} %");
                }
                verrouiller(partage, |s| s.publier(gpio_ldr, Kind::Light, pourcentage));
            }
            Err(e) => {
                log::warn!("LDR GPIO {gpio_ldr}: lecture impossible ({e})");
                marquer(partage, gpio_ldr, "adc_error");
            }
        }

        match dht22::lire(&mut ligne) {
            Ok(lecture) => {
                if dernier_defaut.is_some() {
                    log::info!("DHT22 GPIO {gpio_dht22}: retour a la normale");
                    dernier_defaut = None;
                }
                if resume {
                    log::info!(
                        "DHT22 GPIO {gpio_dht22}: {:.1} C, {:.1} %",
                        lecture.temperature_c,
                        lecture.humidite_pct
                    );
                }
                verrouiller(partage, |s| {
                    s.publier(gpio_dht22, Kind::Temperature, lecture.temperature_c);
                    s.publier(gpio_dht22, Kind::Humidity, lecture.humidite_pct);
                });
            }
            Err(defaut) => {
                // En `warn` et non en `error` : une trame perdue de temps en
                // temps est le fonctionnement normal de ce capteur, pas une
                // panne du boîtier.
                //
                // Journalisé au changement de cause et au résumé, pas à chaque
                // trame : un capteur débranché produirait sinon une ligne
                // toutes les 2,5 s pendant des heures, et noierait le reste.
                if resume || dernier_defaut != Some(defaut.code()) {
                    log::warn!("DHT22 GPIO {gpio_dht22}: {defaut}");
                }
                dernier_defaut = Some(defaut.code());
                marquer(partage, gpio_dht22, defaut.code());
            }
        }

        FreeRtos::delay_ms(PERIODE_MS);
    }
}

/// Applique une modification aux mesures partagées.
///
/// Un verrou empoisonné n'interrompt pas l'échantillonnage : il signifie qu'un
/// autre thread a paniqué en tenant le verrou, et perdre les mesures par-dessus
/// n'aiderait personne. La tentative suivante réussira peut-être.
fn verrouiller(partage: &Arc<Mutex<Sensors>>, action: impl FnOnce(&mut Sensors)) {
    match partage.lock() {
        Ok(mut sensors) => action(&mut sensors),
        Err(_) => log::warn!("Capteurs: verrou empoisonne, mesure ignoree"),
    }
}

fn marquer(partage: &Arc<Mutex<Sensors>>, gpio: u8, code: &'static str) {
    verrouiller(partage, |s| s.signaler_defaut(gpio, code));
}
