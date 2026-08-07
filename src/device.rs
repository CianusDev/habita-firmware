use anyhow::{bail, Result};

/// Sel secret compilé dans le firmware, mélangé au MAC pour dériver le
/// mot de passe du point d'accès.
///
/// ⚠️ Pourquoi un secret est indispensable : l'adresse MAC n'est PAS un
/// secret. Elle est diffusée en clair dans les beacons Wi-Fi du boîtier
/// (c'est le BSSID). Un mot de passe qui serait une simple transformation
/// du MAC serait donc calculable par n'importe qui à portée radio.
/// En hachant `PEPPER || MAC`, connaître le MAC ne suffit plus : il faut
/// aussi connaître ce sel, qui n'est jamais émis sur les ondes.
const AP_PASSWORD_PEPPER: &[u8] = b"ZnK5Tkg61sjxYuIM2OkjRCCYDuik16HD";

/// Alphabet du mot de passe : 32 caractères, sans ceux qui se confondent
/// à la lecture (pas de I/1/l, pas de O/0). L'utilisateur devra recopier
/// ce mot de passe depuis une étiquette collée sur le boîtier.
const PASSWORD_ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

/// Longueur du mot de passe généré.
/// 12 caractères sur un alphabet de 32 = 60 bits d'entropie, très
/// au-dessus du minimum WPA2 (8 caractères).
const PASSWORD_LEN: usize = 12;

/// Lit l'adresse MAC Wi-Fi du module (6 octets).
/// Elle est gravée en usine dans l'eFuse : identique à chaque démarrage,
/// unique pour chaque ESP32. C'est notre source d'identité matérielle.
pub fn mac_address() -> [u8; 6] {
    let mut mac = [0u8; 6];
    // unsafe car appel FFI vers le C d'ESP-IDF : le compilateur Rust ne
    // peut pas vérifier que le pointeur passé est valide. Il l'est ici,
    // `mac` est un tableau de 6 octets vivant sur la pile.
    unsafe {
        esp_idf_svc::sys::esp_read_mac(
            mac.as_mut_ptr(),
            esp_idf_svc::sys::esp_mac_type_t_ESP_MAC_WIFI_STA,
        );
    }
    mac
}

/// Version du contrat HTTP exposé par ce firmware.
///
/// L'application la lit dans `/status` et refuse un boîtier dont la version lui
/// est inconnue, plutôt que d'interpréter de travers des champs qu'elle croit
/// reconnaître. **À incrémenter à chaque rupture de contrat** — c'est ce qui
/// rendra la prochaine indolore.
pub const API_VERSION: u8 = 1;

/// Secondes écoulées depuis le démarrage du boîtier.
///
/// Lu depuis le minuteur matériel d'ESP-IDF plutôt que d'un `Instant` gardé
/// quelque part : aucun état à faire circuler, et la valeur reste juste même si
/// une partie du firmware est réinitialisée.
///
/// Sert à l'app pour distinguer un redémarrage du boîtier d'une nouvelle
/// commande : `on_duration_secs` repart de zéro dans les deux cas, `uptime_secs`
/// seulement dans le premier.
pub fn uptime_secs() -> u64 {
    // esp_timer_get_time renvoie des microsecondes depuis le démarrage, sur un
    // entier 64 bits signé — soit environ 292 000 ans avant débordement.
    let micros = unsafe { esp_idf_svc::sys::esp_timer_get_time() };
    (micros as u64) / 1_000_000
}

/// Identifiant court du boîtier, dérivé des 3 derniers octets du MAC.
/// Ex. « A4-07-AC ». Forme lisible, destinée à l'affichage.
pub fn device_id() -> String {
    let mac = mac_address();
    format!("{:02X}-{:02X}-{:02X}", mac[3], mac[4], mac[5])
}

/// Nom réseau du boîtier, ex. « habita-a407ac ».
///
/// Source unique de vérité : ce nom sert À LA FOIS de SSID au point
/// d'accès et de nom d'hôte mDNS (http://habita-a407ac.local).
/// Les deux DOIVENT rester identiques — sinon deux boîtiers dans le
/// même foyer auraient des SSID distincts mais le même nom mDNS,
/// et se disputeraient le nom sur le réseau.
pub fn device_name() -> String {
    format!("habita-{}", device_id().to_lowercase().replace('-', ""))
}

/// Mot de passe du point d'accès, dérivé du MAC et du sel du firmware.
///
/// Déterministe : le même boîtier produit toujours le même mot de passe,
/// ce qui permet de l'imprimer sur une étiquette en production.
/// Distinct d'un boîtier à l'autre : compromettre un boîtier ne donne
/// pas accès aux autres.
pub fn ap_password() -> Result<String> {
    let mac = mac_address();

    // Entrée du hachage : le sel secret suivi du MAC complet (6 octets,
    // pas seulement les 3 de `device_id`, pour maximiser l'entrée).
    let mut input = Vec::with_capacity(AP_PASSWORD_PEPPER.len() + mac.len());
    input.extend_from_slice(AP_PASSWORD_PEPPER);
    input.extend_from_slice(&mac);

    let mut digest = [0u8; 32];
    // SHA-256 fourni par mbedtls, déjà embarqué dans ESP-IDF — pas de
    // crate supplémentaire à compiler. Le dernier argument à 0 signifie
    // « SHA-256 » (1 donnerait du SHA-224).
    let rc = unsafe {
        esp_idf_svc::sys::mbedtls_sha256(input.as_ptr(), input.len(), digest.as_mut_ptr(), 0)
    };
    if rc != 0 {
        bail!("echec du calcul SHA-256 pour le mot de passe AP (code {rc})");
    }

    // Chaque octet du condensat donne un caractère : on ne garde que ses
    // 5 bits de poids faible (`& 0x1F` = valeur de 0 à 31), ce qui indexe
    // exactement notre alphabet de 32 caractères.
    let password = digest
        .iter()
        .take(PASSWORD_LEN)
        .map(|byte| PASSWORD_ALPHABET[(byte & 0x1F) as usize] as char)
        .collect();

    Ok(password)
}
