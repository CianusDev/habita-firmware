use crate::safety::SafetyGuard;

/// Les canaux de commutation du boîtier, indexés par leur numéro d'API.
///
/// Le contrat expose `/relay/1/on`, `/relay/2/on`… et un tableau `relays` dans
/// `/status`. Cette structure fait le lien entre ces numéros — qui commencent à
/// **1**, comme sur un tableau électrique — et les gardes de sécurité, indexés
/// à partir de 0 comme tout tableau Rust.
///
/// ⚠️ Ne contient que les canaux **réellement câblés**. Annoncer un canal 2 qui
/// ne commande aucun relais donnerait à l'application un interrupteur inerte,
/// et à l'utilisateur la certitude de piloter un circuit qui ne bouge pas. Un
/// canal absent répond `404`, ce qui est une information exacte.
pub struct Channels {
    guards: Vec<SafetyGuard<'static>>,
}

impl Channels {
    pub fn new(guards: Vec<SafetyGuard<'static>>) -> Self {
        log::info!("Channels: {} canal/canaux cable(s)", guards.len());
        Self { guards }
    }

    /// Nombre de canaux câblés.
    pub fn count(&self) -> usize {
        self.guards.len()
    }

    /// Accès en écriture par numéro d'API. `None` si le canal n'existe pas.
    ///
    /// La conversion 1-indexé → 0-indexé est faite ici et nulle part ailleurs :
    /// c'est le seul endroit où l'on peut se tromper d'une unité.
    pub fn guard_mut(&mut self, channel: u8) -> Option<&mut SafetyGuard<'static>> {
        if channel == 0 {
            return None;
        }
        self.guards.get_mut(channel as usize - 1)
    }

    /// Parcourt les canaux avec leur numéro d'API.
    pub fn iter(&self) -> impl Iterator<Item = (u8, &SafetyGuard<'static>)> {
        self.guards
            .iter()
            .enumerate()
            .map(|(index, guard)| (index as u8 + 1, guard))
    }
}
