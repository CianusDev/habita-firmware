use habita_firmware::sensors::{Kind, Sensors};

#[test]
fn chaque_type_de_capteur_expose_la_bonne_unite() {
    assert_eq!(Kind::Temperature.unit(), "°C");
    assert_eq!(Kind::Humidity.unit(), "%");
    assert_eq!(Kind::Light.unit(), "%");
}

#[test]
fn une_mesure_declaree_est_initialement_sans_valeur_ni_age() {
    let sensors = Sensors::new(&[(23, Kind::Temperature)]);

    let etat = sensors.etat();

    assert_eq!(etat.len(), 1);
    assert_eq!(etat[0].gpio, 23);
    assert_eq!(etat[0].kind, Kind::Temperature);
    assert_eq!(etat[0].unit, "°C");
    assert_eq!(etat[0].value, None);
    assert_eq!(etat[0].age_secs, None);
    assert_eq!(etat[0].fault, None);
}

#[test]
fn un_defaut_est_associe_a_la_broche_sans_effacer_les_autres_broches() {
    let mut sensors = Sensors::new(&[
        (23, Kind::Temperature),
        (23, Kind::Humidity),
        (34, Kind::Light),
    ]);

    sensors.signaler_defaut(23, "timeout");

    let etat = sensors.etat();
    assert_eq!(etat[0].fault, Some("timeout"));
    assert_eq!(etat[1].fault, Some("timeout"));
    assert_eq!(etat[2].fault, None);
}
