use anyhow::Result;
use esp_idf_svc::hal::gpio::{Level, Output, PinDriver};

/// Niveau logique qui **ferme** le contact du relais.
///
/// Un module à optocoupleur — les cartes double relais à entrées `IN1`/`IN2` en
/// font partie — est le plus souvent *actif au niveau bas* : c'est la broche IN
/// tirée à la masse qui fait passer le courant dans la LED de l'optocoupleur, et
/// le relais colle. D'autres cartes, pilotées par un simple transistor, marchent
/// à l'inverse. Rien dans le code ne permet de deviner laquelle on a en main.
///
/// ⚠️ **À vérifier sur table, avant tout raccordement au 230 V.** Se tromper ici
/// inverse le produit entier : `/relay/1/off` fermerait le circuit, et
/// l'application afficherait « éteint » sur un départ alimenté. Le test tient en
/// deux commandes — c'est `/relay/1/on` qui doit faire claquer le relais, pas
/// `/relay/1/off`.
///
/// **Vérifié sur la carte d'essai** (module double relais IN1/IN2, 29 août
/// 2026) : au repos la broche était tirée au niveau bas et les deux LED de canal
/// restaient allumées ; la commande `on`, qui écrivait alors un niveau haut, les
/// éteignait. Le sens était donc inversé, et cette constante est passée à
/// `Level::Low`.
///
/// Contrôle de non-régression, à refaire après tout changement de module : `on`
/// doit **allumer** la LED du canal, `off` l'éteindre.
const NIVEAU_ACTIF: Level = Level::Low;

/// Représente un relais piloté par une broche GPIO.
///
/// Encapsule le sens de commande — voir [`NIVEAU_ACTIF`] — pour que le reste du
/// code ne parle jamais qu'en « ouvert » et « fermé ».
pub struct Relay<'a> {
    pin: PinDriver<'a, Output>,
}

impl<'a> Relay<'a> {
    /// Prend la broche et **impose l'état repos** avant toute autre chose.
    ///
    /// `PinDriver::output` bascule seulement la broche en sortie : le niveau
    /// appliqué est celui que le registre contient déjà, soit zéro après un
    /// reset. Sur un module actif au niveau bas, ce zéro colle le relais sans que
    /// personne l'ait demandé. Poser explicitement le repos ici garantit qu'un
    /// redémarrage laisse le circuit ouvert, et que `SafetyGuard::is_on()` — qui
    /// répond `false` au démarrage — dise la vérité sur le contact.
    ///
    /// Cela ne couvre pas la fenêtre qui précède : entre le reset et cet appel,
    /// la broche est une entrée qui flotte, pendant quelques centaines de
    /// millisecondes. Seule une résistance externe de tirage dans le sens du
    /// repos ferme ce trou — le logiciel ne le peut pas, il ne tourne pas encore.
    pub fn new(pin: PinDriver<'a, Output>) -> Result<Self> {
        let mut relay = Self { pin };
        relay.off()?;
        Ok(relay)
    }

    /// Active le relais (ferme le contact).
    pub fn on(&mut self) -> Result<()> {
        self.pin.set_level(NIVEAU_ACTIF)?;
        Ok(())
    }

    /// Désactive le relais (ouvre le contact).
    pub fn off(&mut self) -> Result<()> {
        self.pin.set_level(!NIVEAU_ACTIF)?;
        Ok(())
    }
}
