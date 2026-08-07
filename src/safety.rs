use crate::relay::Relay;
use anyhow::Result;
use std::time::{Duration, Instant};

/// Durée maximale pendant laquelle le relais peut rester activé
/// sans confirmation. Valeur volontairement prudente pour cette
/// première version — à affiner plus tard avec de vrais seuils
/// électriques (surcharge/surchauffe réels, capteurs V2).
const DEFAULT_MAX_ON_SECS: u64 = 60 * 30; // 30 min

/// Seuil effectif, réglable **à la compilation uniquement** :
///
/// ```sh
/// HABITA_MAX_ON_SECS=10 cargo run
/// ```
///
/// ⚠️ Pourquoi une variable d'environnement plutôt qu'une constante qu'on
/// modifierait le temps d'un test : ce seuil est la seule protection autonome
/// du firmware V1. Une valeur de test laissée dans le source part en production
/// au prochain flash, et le relais couperait le circuit toutes les 10 secondes.
/// Ici, la valeur de test ne vit que dans la ligne de commande — un `cargo run`
/// ordinaire revient d'office aux 30 minutes.
///
/// `option_env!` est évalué à la compilation, donc aucun coût à l'exécution et
/// aucun moyen de changer ce seuil sur un boîtier déjà flashé : ni l'app, ni le
/// réseau ne peuvent l'affaiblir.
///
/// Une valeur illisible ou nulle retombe sur la valeur par défaut : sur une
/// fonction de sécurité, une faute de frappe ne doit jamais désarmer la
/// protection.
const MAX_ON_DURATION: Duration = Duration::from_secs(match option_env!("HABITA_MAX_ON_SECS") {
    Some(brut) => parse_secs(brut),
    None => DEFAULT_MAX_ON_SECS,
});

/// Convertit la variable d'environnement en secondes, à la compilation.
///
/// Écrit à la main plutôt qu'avec une crate de parsing const : c'est dix lignes,
/// et une dépendance de plus sur un firmware de sécurité se justifierait mal.
/// `str::parse` n'est pas utilisable ici — il n'est pas `const`.
///
/// Toute entrée qui n'est pas un entier positif retombe sur la valeur par
/// défaut. Sur une protection, une faute de frappe doit être sans effet, jamais
/// un désarmement.
const fn parse_secs(brut: &str) -> u64 {
    let octets = brut.as_bytes();
    if octets.is_empty() {
        return DEFAULT_MAX_ON_SECS;
    }

    let mut valeur: u64 = 0;
    let mut i = 0;
    // Boucle `while` et non `for` : les itérateurs ne sont pas encore utilisables
    // dans un contexte `const`.
    while i < octets.len() {
        let chiffre = octets[i];
        if chiffre < b'0' || chiffre > b'9' {
            return DEFAULT_MAX_ON_SECS;
        }
        valeur = valeur * 10 + (chiffre - b'0') as u64;
        i += 1;
    }

    if valeur == 0 {
        DEFAULT_MAX_ON_SECS
    } else {
        valeur
    }
}

/// Couche de sécurité qui encapsule un Relay.
/// Toute commande passe par ici : le code applicatif ne doit
/// jamais manipuler un Relay directement.
pub struct SafetyGuard<'a> {
    relay: Relay<'a>,
    on_since: Option<Instant>,
}

impl<'a> SafetyGuard<'a> {
    pub fn new(relay: Relay<'a>) -> Self {
        // Toujours journalisé : c'est ce qui permet de reconnaître un binaire de
        // test d'un binaire de production, sans relire le source ni la commande
        // de compilation.
        let secs = MAX_ON_DURATION.as_secs();
        if secs == DEFAULT_MAX_ON_SECS {
            log::info!("SafetyGuard: coupure automatique apres {secs}s");
        } else {
            log::warn!(
                "SafetyGuard: SEUIL DE TEST — coupure automatique apres {secs}s \
                 (defaut: {DEFAULT_MAX_ON_SECS}s). Ne pas flasher en production."
            );
        }

        Self {
            relay,
            on_since: None,
        }
    }

    /// Demande d'activation venant du code applicatif (ex: app mobile plus tard).
    pub fn request_on(&mut self) -> Result<()> {
        self.relay.on()?;
        self.on_since = Some(Instant::now());
        log::info!("SafetyGuard: relais activé");
        Ok(())
    }

    /// Demande de désactivation venant du code applicatif.
    pub fn request_off(&mut self) -> Result<()> {
        self.relay.off()?;
        self.on_since = None;
        log::info!("SafetyGuard: relais désactivé");
        Ok(())
    }

    /// Coupure d'urgence — prioritaire sur tout le reste.
    fn force_off(&mut self, reason: &str) -> Result<()> {
        self.relay.off()?;
        self.on_since = None;
        log::warn!("SafetyGuard: coupure de sécurité ({reason})");
        Ok(())
    }

    /// État actuel du relais, tel que connu par la couche sécurité.
    pub fn is_on(&self) -> bool {
        self.on_since.is_some()
    }

    /// Depuis combien de secondes le relais est actif (None si éteint).
    pub fn on_duration_secs(&self) -> Option<u64> {
        self.on_since.map(|t| t.elapsed().as_secs())
    }

    /// Secondes restantes avant la coupure automatique (None si éteint).
    ///
    /// Exposé pour que l'app n'ait pas à dupliquer `MAX_ON_DURATION` de son
    /// côté : le seuil vit ici et nulle part ailleurs. S'il est affiné en V2
    /// (vrais seuils électriques), l'app suit sans recompilation.
    ///
    /// `saturating_sub` plutôt qu'une soustraction directe : `check()` n'est
    /// appelé que toutes les secondes par la boucle principale, il existe
    /// donc une brève fenêtre où la durée dépasse déjà le seuil sans que la
    /// coupure ait eu lieu. Sans saturation, `Duration` paniquerait sur le
    /// dépassement. On renvoie 0 : coupure imminente.
    pub fn remaining_secs(&self) -> Option<u64> {
        self.on_since
            .map(|t| MAX_ON_DURATION.saturating_sub(t.elapsed()).as_secs())
    }

    /// À appeler régulièrement dans la boucle principale.
    /// Vérifie les conditions de sécurité et coupe si nécessaire.
    pub fn check(&mut self) -> Result<()> {
        if let Some(since) = self.on_since {
            if since.elapsed() > MAX_ON_DURATION {
                self.force_off("durée maximale d'activation dépassée")?;
            }
        }
        // Futur (V2) : vérification courant/température réels ici.
        Ok(())
    }
}
