use crate::device::{device_id, device_name};
use anyhow::Result;
use esp_idf_svc::mdns::EspMdns;

/// Démarre l'annonce mDNS.
/// Le EspMdns retourné doit rester vivant, sinon l'annonce s'arrête.
pub fn start() -> Result<EspMdns> {
    let mut mdns = EspMdns::take()?;

    // Nom d'hôte dérivé du MAC, identique au SSID du point d'accès.
    // Un nom fixe ("habita") suffirait avec un seul boîtier, mais deux
    // boîtiers dans le même foyer revendiqueraient habita.local en même
    // temps : mDNS résout ce conflit en renommant l'un d'eux (habita-2),
    // donc le nom publié cesserait d'être prévisible pour l'app.
    let hostname = device_name();
    mdns.set_hostname(&hostname)?;

    // Nom lisible affiché par l'app lors de la découverte. Suffixé par
    // l'identifiant pour rester distinguable quand il y a plusieurs
    // boîtiers dans la liste.
    mdns.set_instance_name(format!("Habita Boitier {}", device_id()))?;

    // Annonce le service HTTP sur le port 80.
    // "_http" + "_tcp" sont les identifiants standards d'un service web.
    mdns.add_service(None, "_http", "_tcp", 80, &[])?;

    log::info!("mDNS demarre : http://{hostname}.local");
    Ok(mdns)
}
