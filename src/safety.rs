use crate::relay::Relay;
use anyhow::Result;
use std::time::Instant;

/// Point de passage unique vers un relais.
///
/// ## Ce que cette couche protège — et ce qu'elle ne protège pas
///
/// **Elle ne protège pas le circuit.** C'est le rôle du DPN, et il le tient
/// mieux que n'importe quel logiciel : sa protection magnétique coupe un
/// court-circuit en moins de 20 ms, sa protection thermique traite les
/// surcharges prolongées, et il fonctionne sans électronique, sans alimentation
/// et sans code — donc sans bug possible. Un ESP32 devrait lire un capteur,
/// interpréter, décider, commander : plus lent, et beaucoup plus de choses qui
/// peuvent mal tourner. Prétendre faire mieux ajouterait du risque de faux
/// déclenchement — couper le frigo d'un client par erreur — pour un bénéfice
/// nul.
///
/// **Elle protégera le boîtier**, ce que le DPN ne fait pas : le relais et
/// l'alimentation chauffent, et rien en amont ne surveille leur température.
/// C'est le seul terrain où ce firmware apporte quelque chose.
///
/// ## État actuel
///
/// Aucune protection autonome n'est active : la sonde de température n'existe
/// pas encore côté matériel. Le firmware **commute, il ne protège pas**. Une
/// coupure sur durée d'activation existait ici ; elle a été retirée le 8 août
/// 2026 parce qu'elle ne protégeait rien — ni le circuit, déjà couvert par le
/// DPN, ni le boîtier, une durée n'étant pas une température — et qu'elle
/// coupait des circuits sans qu'aucune grandeur physique ne le justifie.
///
/// La surveillance thermique se branchera ici : lecture de la sonde, machine à
/// états `Normal → Alerte → Coupé` avec hystérésis au réarmement, et refus de
/// `request_on` tant que la température n'est pas redescendue.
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

    /// Demande d'activation venant du code applicatif (l'app mobile).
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

    /// État du relais, tel que connu par cette couche.
    ///
    /// C'est une **intention**, pas une mesure : la dernière commande acceptée.
    /// Relire la broche ne changerait rien — elle donnerait le registre de
    /// sortie, donc ce que l'ESP32 pilote, pas ce que le contact a fait. Bobine
    /// coupée, contact soudé ou driver mort renverraient tous « allumé ». Une
    /// vraie mesure demande un retour matériel : contact auxiliaire, ou
    /// détection de tension en aval.
    pub fn is_on(&self) -> bool {
        self.on_since.is_some()
    }

    /// Depuis combien de secondes le relais est actif (None si éteint).
    ///
    /// Information d'affichage — « allumé depuis 3 h » — et non de sécurité.
    /// Repart de zéro au redémarrage du boîtier comme à chaque nouvelle
    /// commande ; c'est `uptime_secs` qui permet de distinguer les deux.
    pub fn on_duration_secs(&self) -> Option<u64> {
        self.on_since.map(|t| t.elapsed().as_secs())
    }
}
