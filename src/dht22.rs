//! Pilote du capteur DHT22 (AM2302) — température et humidité sur **un seul
//! fil**.
//!
//! ## Pourquoi ce pilote est écrit à la main
//!
//! Le DHT22 n'utilise ni I²C, ni SPI, ni UART : il parle un protocole qui lui
//! est propre, où **la durée d'une impulsion porte la valeur du bit**. Un bit à
//! 0 est un niveau haut de 26 µs, un bit à 1 un niveau haut de 70 µs. Il n'y a
//! donc aucun périphérique de l'ESP32 à qui déléguer la lecture : il faut
//! mesurer soi-même, à la dizaine de microsecondes près.
//!
//! ## La difficulté réelle : FreeRTOS et le Wi-Fi
//!
//! Mesurer 26 µs contre 70 µs est facile sur un microcontrôleur nu. Ici, le
//! cœur exécute aussi la pile Wi-Fi et le serveur HTTP : si une interruption
//! survient au milieu d'une impulsion, la mesure est fausse et la trame est
//! perdue. Deux précautions, prises ensemble :
//!
//! 1. **La lecture tourne sur le cœur 1** (voir `sensors::demarrer`), alors que
//!    le Wi-Fi et le serveur HTTP vivent sur le cœur 0.
//! 2. **Les interruptions du cœur 1 sont masquées** pendant les ~5 ms de la
//!    trame, et elles seules — `interrupt::free` n'agit que sur le cœur
//!    courant, donc le Wi-Fi n'est pas touché.
//!
//! Malgré ça, une trame se perd de temps en temps. C'est normal et prévu : un
//! échec laisse la dernière valeur en place, marquée d'un défaut, et la lecture
//! suivante arrive deux secondes et demie plus tard.
//!
//! ## Câblage
//!
//! Ligne de données sur GPIO 23, **résistance de tirage de 4,7 kΩ à 10 kΩ vers
//! 3V3**. Le tirage interne de l'ESP32 (~45 kΩ) est trop faible pour ramener la
//! ligne au niveau haut assez vite : sans résistance externe, les lectures
//! échouent de façon irrégulière — le symptôme le plus courant sur ce capteur.
//!
//! ⚠️ Ce capteur mesure l'**ambiance**, pas le boîtier. Il ne constitue pas la
//! protection thermique décrite dans `specs/conception-v1.md` § 7 : celle-ci
//! demande une sonde au contact du relais ou de l'alimentation, et le droit de
//! couper. Ici, le firmware mesure et publie, il ne décide de rien.

use core::fmt;

use esp_idf_svc::hal::delay::Ets;
use esp_idf_svc::hal::gpio::{InputOutput, PinDriver};
use esp_idf_svc::hal::interrupt;

/// Délai minimal entre deux trames, imposé par le capteur : il ne rafraîchit sa
/// mesure que toutes les deux secondes. L'interroger plus vite rend l'ancienne
/// valeur, ou rien du tout.
pub const INTERVALLE_MIN_MS: u32 = 2_000;

/// Durée du signal de réveil, en microsecondes.
///
/// **18 ms et non 1,5 ms.** L'AM2302 se contente de 800 µs — sa fiche technique
/// dit « au moins 800 µs, typiquement 1 ms, au plus 20 ms » — mais un DHT11, et
/// plusieurs clones vendus sous l'étiquette DHT22, exigent **18 ms**. Un réveil
/// de 18 ms satisfait les deux, reste dans la plage de l'AM2302, et ne coûte
/// rien : il se fait hors de la section critique, une fois toutes les 2,5 s.
///
/// C'est la première chose à suspecter devant un `no_response` sur un capteur
/// pourtant alimenté.
const REVEIL_US: u32 = 18_000;

/// Seuil qui sépare un 0 d'un 1, en microsecondes de niveau haut.
///
/// Le capteur émet 26–28 µs pour un 0 et 70 µs pour un 1 : l'écart est large,
/// et 50 µs tombe au milieu. Un seuil au milieu tolère la latence de notre
/// boucle de mesure, qui allonge légèrement toutes les durées.
const SEUIL_BIT_US: u32 = 50;

/// Une lecture complète du capteur.
pub struct Lecture {
    pub temperature_c: f64,
    pub humidite_pct: f64,
}

/// Pourquoi une lecture a échoué.
///
/// Une énumération plutôt qu'un message : le code part dans `/status` et
/// l'application le lit, donc il doit être **stable**. Le texte, lui, ne sert
/// qu'au journal série — c'est la même discipline que les erreurs de l'API,
/// où l'on se fie à `error` et jamais à `message`.
///
/// La distinction est utile au câblage : un capteur muet et une trame mal
/// cadencée n'ont pas la même cause, et pas le même remède.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Defaut {
    /// La broche elle-même a refusé la commande — cas très improbable.
    Broche,
    /// La ligne ne remonte pas au niveau haut une fois relâchée : résistance de
    /// tirage absente, ou fil de données en court-circuit à la masse.
    LigneAuNiveauBas,
    /// Aucun accusé de réception : capteur absent, mal câblé, ou résistance de
    /// tirage manquante.
    PasDeReponse,
    /// L'échange a commencé puis s'est interrompu : cadencement perturbé.
    TrameIncomplete,
    /// Les 40 bits sont arrivés mais ne se recoupent pas : au moins un bit a
    /// été mal mesuré.
    SommeDeControle,
    /// Trame cohérente, mesure impossible — signe d'un problème de câblage.
    HorsPlage,
}

impl Defaut {
    /// Code stable, publié tel quel dans `/status`.
    pub const fn code(self) -> &'static str {
        match self {
            Defaut::Broche => "pin_error",
            Defaut::LigneAuNiveauBas => "line_low",
            Defaut::PasDeReponse => "no_response",
            Defaut::TrameIncomplete => "frame_error",
            Defaut::SommeDeControle => "checksum",
            Defaut::HorsPlage => "out_of_range",
        }
    }
}

impl fmt::Display for Defaut {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let texte = match self {
            Defaut::Broche => "la broche a refuse la commande",
            Defaut::LigneAuNiveauBas => "la ligne ne remonte pas (resistance de tirage absente ?)",
            Defaut::PasDeReponse => "aucune reponse du capteur (cablage ou resistance de tirage)",
            Defaut::TrameIncomplete => "trame interrompue (cadencement)",
            Defaut::SommeDeControle => "somme de controle invalide",
            Defaut::HorsPlage => "mesure hors plage du capteur",
        };
        f.write_str(texte)
    }
}

/// Lit une trame et la décode.
///
/// La broche doit être configurée en **collecteur ouvert** (`input_output_od`)
/// avec tirage vers le haut : c'est le mode qui permet au maître et au capteur
/// de parler sur le même fil sans jamais se court-circuiter — chacun ne sait
/// que tirer la ligne au niveau bas, jamais la forcer au niveau haut.
pub fn lire(broche: &mut PinDriver<'_, InputOutput>) -> Result<Lecture, Defaut> {
    // 0. **Relâcher la ligne avant de la juger.** En collecteur ouvert, écrire
    //    un niveau haut ne force rien : cela rend seulement la main à la
    //    résistance de tirage. Sans ce relâchement, on lirait le niveau bas que
    //    la broche impose elle-même — le registre de sortie vaut zéro après un
    //    reset — et le test ci-dessous accuserait le câblage d'un défaut que
    //    nous venons de créer.
    broche.set_high().map_err(|_| Defaut::Broche)?;

    //    Une fois la ligne rendue, elle doit remonter. Si elle reste basse, le
    //    diagnostic est cette fois réel : résistance de tirage absente, fil de
    //    données à la masse, ou capteur qui tient la ligne. Le distinguer ici
    //    évite un `no_response` qui enverrait chercher au mauvais endroit. Les
    //    100 µs sont le même budget de remontée que dans `recevoir_trame`.
    if attendre(broche, true, 100).is_none() {
        return Err(Defaut::LigneAuNiveauBas);
    }

    // 1. Réveil : le maître tire la ligne au niveau bas (voir `REVEIL_US`).
    //    Pas de contrainte fine ici, donc pas besoin de masquer les
    //    interruptions : c'est la partie robuste de l'échange.
    broche.set_low().map_err(|_| Defaut::Broche)?;
    Ets::delay_us(REVEIL_US);

    // 2. À partir de la libération de la ligne, tout se joue à la dizaine de
    //    microsecondes : le capteur répond dans les 40 µs et la trame entière
    //    dure environ 5 ms. Les interruptions du cœur courant sont masquées le
    //    temps de la recevoir.
    let octets = interrupt::free(|| {
        // En collecteur ouvert, « mettre au niveau haut » signifie relâcher la
        // ligne : c'est la résistance de tirage qui la remonte.
        broche.set_high().map_err(|_| Defaut::Broche)?;
        recevoir_trame(broche)
    })?;

    // 3. Somme de contrôle : les quatre octets de données doivent redonner le
    //    cinquième. Une trame mal cadencée passe rarement ce test — c'est notre
    //    seule défense contre une mesure inventée par une impulsion mal
    //    mesurée.
    let somme = octets[0]
        .wrapping_add(octets[1])
        .wrapping_add(octets[2])
        .wrapping_add(octets[3]);
    if somme != octets[4] {
        return Err(Defaut::SommeDeControle);
    }

    let humidite_pct = f64::from(u16::from_be_bytes([octets[0], octets[1]])) / 10.0;

    // La température est signée, mais pas en complément à deux : c'est le bit
    // de poids fort de l'octet haut qui porte le signe, le reste étant la
    // valeur absolue en dixièmes de degré.
    let brut = u16::from_be_bytes([octets[2] & 0x7F, octets[3]]);
    let negatif = octets[2] & 0x80 != 0;
    let temperature_c = f64::from(brut) / 10.0 * if negatif { -1.0 } else { 1.0 };

    // Somme de contrôle juste mais valeur absurde : le capteur ne descend pas
    // sous -40 °C ni au-dessus de 80 °C. Refuser plutôt que publier — une
    // mesure hors plage signale un problème de câblage, pas une canicule.
    if !(-40.0..=80.0).contains(&temperature_c) || !(0.0..=100.0).contains(&humidite_pct) {
        return Err(Defaut::HorsPlage);
    }

    Ok(Lecture {
        temperature_c,
        humidite_pct,
    })
}

/// Reçoit les 40 bits de la trame, précédés de l'accusé de réception.
///
/// Doit être appelée interruptions masquées : chaque mesure de durée y est
/// prise en tournant sur place, et une préemption au mauvais moment fausse un
/// bit.
fn recevoir_trame(broche: &PinDriver<'_, InputOutput>) -> Result<[u8; 5], Defaut> {
    // Première étape, et elle n'est pas décorative : **attendre que la ligne
    // soit effectivement remontée**. Relâcher la broche ne la met pas au niveau
    // haut instantanément — c'est la résistance de tirage qui la remonte, en un
    // temps qui dépend du câblage. Enchaîner directement sur « attendre le
    // niveau bas » lirait le bas qu'on vient tout juste de quitter, et toute la
    // trame se décalerait d'une impulsion : somme de contrôle fausse à chaque
    // lecture, sans que rien n'indique pourquoi.
    attendre(broche, true, 100).ok_or(Defaut::LigneAuNiveauBas)?;

    // Accusé de réception du capteur : ~80 µs de niveau bas, puis ~80 µs de
    // niveau haut. Son absence est le symptôme d'un capteur absent ou mal
    // câblé. Le capteur répond en 20 à 40 µs ; 200 µs laissent de la marge à un
    // tirage faible, qui ralentit tous les fronts.
    attendre(broche, false, 200).ok_or(Defaut::PasDeReponse)?;
    attendre(broche, true, 150).ok_or(Defaut::TrameIncomplete)?;
    attendre(broche, false, 150).ok_or(Defaut::TrameIncomplete)?;

    let mut octets = [0u8; 5];

    for index in 0..40 {
        // Chaque bit commence par ~50 µs de niveau bas, identiques pour un 0 et
        // pour un 1 : on les traverse sans les mesurer.
        attendre(broche, true, 100).ok_or(Defaut::TrameIncomplete)?;

        // C'est la durée du niveau haut qui suit qui porte la valeur.
        let duree_haut = attendre(broche, false, 150).ok_or(Defaut::TrameIncomplete)?;

        let bit = u8::from(duree_haut > SEUIL_BIT_US);
        octets[index / 8] = (octets[index / 8] << 1) | bit;
    }

    Ok(octets)
}

/// Attend que la ligne atteigne `niveau`, au plus `limite_us` microsecondes.
///
/// Rend la durée d'attente en microsecondes, ou `None` si le délai est dépassé.
/// L'attente est active — une temporisation FreeRTOS aurait un grain de 10 ms,
/// soit deux fois la trame entière.
fn attendre(broche: &PinDriver<'_, InputOutput>, niveau: bool, limite_us: u32) -> Option<u32> {
    let debut = maintenant_us();

    loop {
        if broche.is_high() == niveau {
            return Some((maintenant_us() - debut) as u32);
        }
        if maintenant_us() - debut > i64::from(limite_us) {
            return None;
        }
    }
}

/// Microsecondes depuis le démarrage, lues au minuteur matériel.
///
/// Reste juste interruptions masquées : c'est un compteur matériel, pas une
/// valeur entretenue par une interruption périodique.
fn maintenant_us() -> i64 {
    unsafe { esp_idf_svc::sys::esp_timer_get_time() }
}
