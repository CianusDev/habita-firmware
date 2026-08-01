use crate::relay::Relay;
use anyhow::Result;
use std::time::{Duration, Instant};

/// Durée maximale pendant laquelle le relais peut rester activé
/// sans confirmation. Valeur volontairement prudente pour cette
/// première version — à affiner plus tard avec de vrais seuils
/// électriques (surcharge/surchauffe réels, capteurs V2).
const MAX_ON_DURATION: Duration = Duration::from_secs(60 * 30); // 30 min

/// Couche de sécurité qui encapsule un Relay.
/// Toute commande passe par ici : le code applicatif ne doit
/// jamais manipuler un Relay directement.
pub struct SafetyGuard<'a> {
    relay: Relay<'a>,
    on_since: Option<Instant>,
}

impl<'a> SafetyGuard<'a> {
    pub fn new(relay: Relay<'a>) -> Self {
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
