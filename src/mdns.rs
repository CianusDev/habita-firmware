use anyhow::Result;
use esp_idf_svc::mdns::EspMdns;

/// Nom d'hôte du boîtier : joignable via http://habita.local
const HOSTNAME: &str = "habita";

/// Nom lisible du service, affiché par l'app lors de la découverte.
const INSTANCE_NAME: &str = "Habita Boitier";

/// Démarre l'annonce mDNS.
/// Le EspMdns retourné doit rester vivant, sinon l'annonce s'arrête.
pub fn start() -> Result<EspMdns> {
    let mut mdns = EspMdns::take()?;

    mdns.set_hostname(HOSTNAME)?;
    mdns.set_instance_name(INSTANCE_NAME)?;

    // Annonce le service HTTP sur le port 80.
    // "_http" + "_tcp" sont les identifiants standards d'un service web.
    mdns.add_service(None, "_http", "_tcp", 80, &[])?;

    log::info!("mDNS demarre : http://{HOSTNAME}.local");
    Ok(mdns)
}
