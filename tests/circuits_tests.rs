use habita_firmware::circuits::{Breaker, Circuit, Config, Curve, Usage, MAX_NOM_OCTETS};

fn circuit(channel: u8, name: &str, ampere: u16, section_mm2: f64) -> Circuit {
    Circuit {
        channel,
        name: name.to_owned(),
        usage: Usage::Socket,
        breaker: Breaker {
            ampere,
            curve: Curve::C,
            section_mm2,
            max_watts: 0,
        },
        installer: None,
    }
}

#[test]
fn normaliser_recalcule_la_puissance_maximale() {
    let mut config = Config {
        circuits: vec![circuit(1, "Prises", 16, 2.5)],
    };
    config.circuits[0].breaker.max_watts = 999;

    config.normaliser();

    assert_eq!(config.circuits[0].breaker.max_watts, 16 * 230);
}

#[test]
fn valider_accepte_une_configuration_complete() {
    let config = Config {
        circuits: vec![
            circuit(1, "Eclairage", 10, 1.5),
            circuit(2, "Prises", 16, 2.5),
        ],
    };

    assert_eq!(config.valider(2), Ok(()));
}

#[test]
fn valider_refuse_un_canal_inconnu_ou_duplique() {
    let canal_inconnu = Config {
        circuits: vec![circuit(3, "Four", 20, 4.0)],
    };
    assert!(canal_inconnu.valider(2).unwrap_err().contains("inconnu"));

    let canal_duplique = Config {
        circuits: vec![
            circuit(1, "Eclairage", 10, 1.5),
            circuit(1, "Prises", 16, 2.5),
        ],
    };
    assert!(canal_duplique
        .valider(2)
        .unwrap_err()
        .contains("decrit deux fois"));
}

#[test]
fn valider_refuse_les_valeurs_physiquement_implausibles() {
    let nom_vide = Config {
        circuits: vec![circuit(1, "   ", 16, 2.5)],
    };
    assert!(nom_vide.valider(1).unwrap_err().contains("nom vide"));

    let calibre_invalide = Config {
        circuits: vec![circuit(1, "Prises", 0, 2.5)],
    };
    assert!(calibre_invalide.valider(1).unwrap_err().contains("calibre"));

    let section_invalide = Config {
        circuits: vec![circuit(1, "Prises", 16, f64::NAN)],
    };
    assert!(section_invalide.valider(1).unwrap_err().contains("section"));
}

#[test]
fn valider_compte_la_longueur_du_nom_en_octets_utf8() {
    let nom_trop_long = "é".repeat(MAX_NOM_OCTETS / 2 + 1);
    let config = Config {
        circuits: vec![circuit(1, &nom_trop_long, 16, 2.5)],
    };

    assert!(config.valider(1).unwrap_err().contains("octets"));
}

#[test]
fn deserialisation_ignore_max_watts_puis_normaliser_le_recalcule() {
    let json = r#"{
        "circuits": [{
            "channel": 1,
            "name": "Chauffe-eau",
            "usage": "water_heater",
            "breaker": {
                "ampere": 20,
                "curve": "C",
                "section_mm2": 4.0,
                "max_watts": 1
            }
        }]
    }"#;

    let mut config: Config = serde_json::from_str(json).unwrap();
    assert_eq!(config.circuits[0].breaker.max_watts, 0);

    config.normaliser();

    assert_eq!(config.circuits[0].breaker.max_watts, 20 * 230);
}
