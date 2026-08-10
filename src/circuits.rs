use serde::{Deserialize, Serialize};

/// Tension nominale du réseau — 230 V, 50 Hz en Côte d'Ivoire.
///
/// Sert au seul calcul dérivé du firmware, `max_watts`. Une installation en
/// triphasé ou sur un autre réseau invaliderait ce chiffre : c'est pour ça
/// qu'il est nommé ici et pas écrit dans une multiplication.
pub const TENSION_NOMINALE_V: u32 = 230;

/// Longueur maximale d'un nom de circuit, en octets UTF-8.
///
/// Compté en **octets**, pas en caractères : « Éclairage séjour » fait 18
/// caractères mais 20 octets. C'est l'octet qui remplit la NVS.
pub const MAX_NOM_OCTETS: usize = 32;

/// Bornes de plausibilité d'un calibre DPN domestique, en ampères.
///
/// Volontairement une plage et non un catalogue fermé : refuser un calibre
/// légitime parce qu'il manque à une liste écrite ici bloquerait une mise en
/// service sur le terrain, ce qui est pire qu'accepter une valeur inhabituelle.
const CALIBRE_MIN_A: u16 = 1;
const CALIBRE_MAX_A: u16 = 63;

/// Bornes de plausibilité d'une section de conducteur, en mm².
///
/// En `f64` et non `f32` : le backend LLVM Xtensa ne compile pas la
/// désérialisation serde_json d'un `f32`
/// (`Cannot select: XtensaISD::PCREL_WRAPPER TargetConstantPool [2 x float]`).
/// Le calcul flottant est émulé de toute façon sur cette cible ; la double
/// précision ne coûte rien de sensible sur un chemin de configuration.
const SECTION_MIN_MM2: f64 = 0.5;
const SECTION_MAX_MM2: f64 = 25.0;

/// Usage du circuit. **Donnée d'installation, pas préférence d'affichage** :
/// elle vit dans le boîtier avec le reste de la mise en service, et pilote
/// l'icône côté app.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Usage {
    Lighting,
    Socket,
    WaterHeater,
    Other,
}

/// Courbe de déclenchement du disjoncteur.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Curve {
    B,
    C,
    D,
}

/// Le disjoncteur qui protège le circuit — **le vrai organe de sécurité**.
///
/// Le firmware n'en fait rien d'autre que le décrire : il ne compare aucune
/// mesure à ce calibre et ne coupe rien. La protection reste entièrement du
/// côté du DPN, qui la tient sans électronique. Voir `safety.rs`.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Breaker {
    /// Calibre en ampères : le 16 de « DPN C16 ».
    pub ampere: u16,
    pub curve: Curve,
    /// Section du conducteur en mm². `f64` imposé par la cible Xtensa, voir
    /// `SECTION_MIN_MM2`.
    pub section_mm2: f64,
    /// Puissance maximale admissible, en watts.
    ///
    /// **Calculée par le boîtier, jamais reçue.** `skip_deserializing` la met à
    /// zéro à la lecture — d'une requête comme de la NVS — et `normaliser()` la
    /// recalcule aussitôt. Une valeur périmée écrite par un firmware plus ancien
    /// se corrige donc toute seule au démarrage, et un client qui tenterait de
    /// l'imposer serait ignoré sans erreur.
    #[serde(skip_deserializing)]
    pub max_watts: u32,
}

/// L'électricien qui a fait la mise en service, tel qu'il l'a déclarée.
///
/// Le firmware ne vérifie pas ces champs — il n'a aucun moyen de valider un
/// numéro de certification. Il les conserve pour que l'écran 06 puisse dire
/// **qui** a posé les valeurs affichées.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Installer {
    pub name: String,
    pub cert: String,
    /// Date de mise en service, en `AAAA-MM-JJ`. Texte, pas date : le boîtier
    /// n'a pas d'horloge et ne peut ni la vérifier ni la comparer.
    pub date: String,
}

/// Un circuit tel que l'électricien l'a décrit à la mise en service.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Circuit {
    /// Numéro de canal, à partir de **1**, comme sur un tableau électrique.
    pub channel: u8,
    pub name: String,
    pub usage: Usage,
    pub breaker: Breaker,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub installer: Option<Installer>,
}

/// La mise en service complète du boîtier, telle que stockée en NVS.
///
/// Enveloppée dans un objet plutôt que rendue comme un tableau nu : un objet
/// peut accueillir un champ de plus sans casser les clients existants.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Config {
    pub circuits: Vec<Circuit>,
}

impl Config {
    /// Recalcule tout ce qui est dérivé.
    ///
    /// À appeler après **chaque** lecture, d'où qu'elle vienne. C'est le seul
    /// endroit du firmware où `max_watts` prend une valeur.
    pub fn normaliser(&mut self) {
        for circuit in &mut self.circuits {
            circuit.breaker.max_watts = u32::from(circuit.breaker.ampere) * TENSION_NOMINALE_V;
        }
    }

    /// Vérifie qu'une configuration reçue est enregistrable.
    ///
    /// Rend le motif du refus, destiné au journal de développement — l'app
    /// s'appuie sur le code d'erreur HTTP, pas sur ce texte.
    ///
    /// Ce qui est vérifié tient en une phrase : que chaque circuit désigne un
    /// canal qui existe, une seule fois, avec des valeurs physiquement
    /// plausibles. Ce qui **n'est pas** vérifié : la cohérence entre le calibre
    /// et la section. Un C20 sur du 1,5 mm² est une faute d'installation
    /// réelle, mais le boîtier n'a pas à refuser d'enregistrer ce qui est
    /// effectivement câblé dans le tableau — il décrirait alors une
    /// installation qui n'existe pas.
    pub fn valider(&self, canaux_cables: u8) -> Result<(), String> {
        if self.circuits.len() > usize::from(canaux_cables) {
            return Err(format!(
                "{} circuits pour {canaux_cables} canal/canaux cable(s)",
                self.circuits.len()
            ));
        }

        let mut vus: Vec<u8> = Vec::with_capacity(self.circuits.len());

        for circuit in &self.circuits {
            let canal = circuit.channel;

            if canal == 0 || canal > canaux_cables {
                return Err(format!("canal {canal} inconnu"));
            }
            if vus.contains(&canal) {
                return Err(format!("canal {canal} decrit deux fois"));
            }
            vus.push(canal);

            let nom = circuit.name.trim();
            if nom.is_empty() {
                return Err(format!("canal {canal} : nom vide"));
            }
            if circuit.name.len() > MAX_NOM_OCTETS {
                return Err(format!(
                    "canal {canal} : nom de {} octets, maximum {MAX_NOM_OCTETS}",
                    circuit.name.len()
                ));
            }

            let ampere = circuit.breaker.ampere;
            if !(CALIBRE_MIN_A..=CALIBRE_MAX_A).contains(&ampere) {
                return Err(format!(
                    "canal {canal} : calibre {ampere} A hors de \
                     {CALIBRE_MIN_A}..{CALIBRE_MAX_A}"
                ));
            }

            let section = circuit.breaker.section_mm2;
            if !section.is_finite() || !(SECTION_MIN_MM2..=SECTION_MAX_MM2).contains(&section) {
                return Err(format!(
                    "canal {canal} : section {section} mm2 hors de \
                     {SECTION_MIN_MM2}..{SECTION_MAX_MM2}"
                ));
            }
        }

        Ok(())
    }
}
