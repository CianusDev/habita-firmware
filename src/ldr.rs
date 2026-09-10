//! Photorésistance (LDR) sur GPIO 34 — luminosité ambiante.
//!
//! ## Ce que le boîtier mesure vraiment
//!
//! Une photorésistance n'est pas un luxmètre : c'est une résistance qui baisse
//! quand la lumière monte. Montée en pont diviseur avec une résistance fixe,
//! elle produit une **tension** que l'ESP32 sait convertir. Passer de cette
//! tension à des lux demanderait un étalonnage contre un instrument de
//! référence, capteur par capteur — ce que ni le prototype ni la production ne
//! feront.
//!
//! Le boîtier publie donc un **pourcentage relatif**, honnête sur ce qu'il est :
//! la position de la tension mesurée dans la fenêtre utile du convertisseur.
//! Il ne publie pas de lux, parce qu'il ne les connaît pas.
//!
//! ## Câblage supposé
//!
//! ```text
//!   3V3 ──[ LDR ]──┬── GPIO 34
//!                  │
//!                [ 10 kΩ ]
//!                  │
//!                 GND
//! ```
//!
//! Avec ce montage, la tension **monte avec la lumière**. Si le pont est câblé
//! dans l'autre sens (résistance fixe en haut, LDR vers la masse), la tension
//! baisse quand la lumière monte : passer [`MONTE_AVEC_LA_LUMIERE`] à `false`,
//! et rien d'autre ne change.
//!
//! GPIO 34 est une broche **d'entrée seule**, sans tirage interne ni sortie
//! possible — c'est exactement ce qu'il faut pour une entrée analogique, et
//! c'est pourquoi elle ne pourrait pas accueillir le DHT22, qui a besoin de
//! tirer la ligne au niveau bas.
//!
//! ⚠️ **ADC1 et pas ADC2.** Le convertisseur ADC2 de l'ESP32 est réquisitionné
//! par la pile Wi-Fi : toute lecture échoue tant que le Wi-Fi tourne, ce qui est
//! le cas en permanence ici. GPIO 34 appartient à ADC1, seul utilisable.

use esp_idf_svc::hal::adc::attenuation;
use esp_idf_svc::hal::adc::oneshot::config::{AdcChannelConfig, Calibration};

/// Sens du pont diviseur — voir le schéma en tête de module.
pub const MONTE_AVEC_LA_LUMIERE: bool = true;

/// Haut de la fenêtre utile du convertisseur, en millivolts.
///
/// Avec l'atténuation de 12 dB, l'ESP32 lit de 0 à 3,3 V mais ne reste linéaire
/// que jusqu'à ~2,45 V : au-delà, la mesure sature et cesse de vouloir dire
/// quelque chose. Rapporter le pourcentage à 2 450 mV plutôt qu'à 3 300 évite
/// une échelle dont le dernier quart serait plat.
const PLEINE_ECHELLE_MV: u16 = 2_450;

/// Réglage du canal analogique.
///
/// Atténuation maximale pour couvrir toute la plage du pont diviseur, et
/// étalonnage d'usine activé : l'ESP32 porte en eFuse une correction propre à
/// chaque puce, qui transforme un comptage brut en millivolts crédibles. Sans
/// elle, deux boîtiers identiques liraient des tensions différentes.
pub fn configuration() -> AdcChannelConfig {
    AdcChannelConfig {
        attenuation: attenuation::DB_12,
        calibration: Calibration::Line,
        ..Default::default()
    }
}

/// Convertit une tension en pourcentage de luminosité.
///
/// Le résultat est **relatif et non étalonné** : il dit « plus clair » ou « plus
/// sombre », pas combien de lux. Une valeur au plafond ou au plancher signale en
/// général un pont diviseur mal dimensionné pour l'éclairement du lieu, pas un
/// capteur en panne.
pub fn pourcentage(mv: u16) -> f64 {
    let borne = mv.min(PLEINE_ECHELLE_MV);
    let part = f64::from(borne) / f64::from(PLEINE_ECHELLE_MV) * 100.0;

    if MONTE_AVEC_LA_LUMIERE {
        part
    } else {
        100.0 - part
    }
}
