# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

# CLAUDE.md — Habita Firmware

Ce fichier donne le contexte du projet à Claude Code. À lire avant toute intervention sur le code.

## Contexte du projet

Habita est un système de domotique basé sur ESP32, conçu pour rendre les installations
électriques existantes « connectées » sans remplacer les appareils du foyer. Le boîtier
se raccorde aux disjoncteurs DPN (Disjoncteur Phase + Neutre) du tableau électrique.

Marché cible : Afrique de l'Ouest (Côte d'Ivoire en premier), foyers à revenu modeste.
Porteur de projet : solo, autofinancé, deadline prototype fonctionnel = **janvier 2027**.

Ce dépôt contient uniquement le **firmware** (le microcontrôleur ESP32). L'application
mobile Flutter et la conception du boîtier/PCB sont dans d'autres dépôts/dossiers.

## Priorité absolue : la pédagogie avant la vitesse

⚠️ Le porteur de projet apprend Rust et l'écosystème ESP32 en même temps qu'il construit
Habita. Il ne veut **pas** juste un code qui marche généré rapidement — il veut comprendre
ce qui se passe de bout en bout, parce qu'il devra maintenir et faire évoluer ce firmware
seul pendant des années.

Donc, à chaque intervention de code :
- Expliquer **pourquoi** un choix est fait, pas seulement l'implémenter.
- Préférer un code un peu plus verbeux mais compréhensible à une astuce Rust idiomatique
  mais opaque pour un débutant.
- Commenter les parties non-évidentes (gestion d'erreurs, lifetimes, ownership) avec de
  courtes explications en français ou anglais (au choix, mais rester cohérent).
- Si une modification a des implications sur la sécurité électrique (voir plus bas),
  le signaler explicitement, même si ce n'est pas demandé.
- Ne pas hésiter à proposer un plan avant de coder si la tâche est ambiguë ou complexe.

## Stack technique retenue

- **Langage firmware** : Rust, via l'écosystème `esp-rs` (fork Xtensa) + `esp-idf-svc` /
  `esp-idf-hal` (approche "std", pas no_std) — choisi pour la sécurité mémoire, pertinente
  vu que ce firmware gère une fonction de sécurité électrique critique.
- **Carte de développement** : ESP32-DevKitC (module ESP32-WROOM-32, architecture Xtensa).
- **Communication réseau** : serveur HTTP embarqué + mDNS pour la découverte automatique
  par l'app mobile sur le réseau Wi-Fi local. **Pas de cloud en V1** — fonctionnement
  100% local, aucune dépendance à un serveur distant.
- **App mobile associée** (autre dépôt) : Flutter.
- **Relais de coupure** : relais mécanique.

## Périmètre fonctionnel V1 (ce que le firmware doit faire)

- Piloter **2 canaux relais indépendants**, chacun raccordé à un DPN distinct.
- Exposer une API HTTP locale pour recevoir les commandes ON/OFF depuis l'app.
- Être découvrable automatiquement sur le réseau local via mDNS.
- Exposer des broches GPIO libres pour capteurs/actionneurs additionnels, configurés
  **manuellement** depuis l'app (pas de détection auto en V1 — prévue en V2).
- **Sécurité autonome non-négociable** : détecter une surcharge ou une surchauffe et
  couper le circuit concerné, **indépendamment de l'état de l'app ou de la connexion
  réseau**. Cette logique doit fonctionner même si le Wi-Fi tombe ou si l'app ne répond
  plus.

Hors périmètre V1 (ne pas implémenter sauf demande explicite) : mesure de consommation
électrique, contrôle cloud/distant, détection automatique de capteurs, gestion de
plusieurs boîtiers en réseau.

## Règles de sécurité (non-négociables)

Ce firmware pilote des relais connectés à des circuits 230V du domicile. Toute
modification touchant à la logique de coupure, aux seuils de sécurité, ou à la gestion
des GPIO liés aux relais doit être traitée avec une prudence particulière :

- Ne jamais supprimer ou contourner la logique de coupure autonome pour « simplifier »
  du code ou faciliter un test, sans le signaler clairement.
- Le module ne remplace pas la protection native du DPN (thermique/magnétique) : il
  s'ajoute en complément, il ne doit jamais désactiver un comportement de protection.
- En cas de doute sur une implication sécurité d'un changement, poser la question avant
  d'implémenter plutôt que de supposer.

## Commandes de développement

Pré-requis : environnement `esp-rs` actif (toolchain Xtensa installée via `espup`,
variables d'env exportées — généralement `. $HOME/export-esp.sh` dans le shell avant
toute commande `cargo`). `rust-toolchain.toml` pointe déjà vers le channel `esp`.

- Build debug : `cargo build`
- Build release (celui utilisé en CI) : `cargo build --release`
- Formatage : `cargo fmt` — vérifié en CI avec `cargo fmt --all -- --check`
- Lint : `cargo clippy --all-targets --all-features --workspace -- -D warnings` (les
  warnings clippy font échouer la CI, pas seulement `cargo build`)
- Flash + moniteur série sur le DevKit connecté : `cargo run` (le runner configuré dans
  `.cargo/config.toml` exécute `espflash flash --monitor` automatiquement)
- Tests : `cargo test --no-run` compile la bibliothèque, le binaire et les tests sans
  flasher la carte. `cargo test` tente d'exécuter les tests avec le runner `espflash` :
  il nécessite donc un ESP32 connecté. Les tests d'intégration sont dans `tests/` et
  importent la bibliothèque `habita_firmware`.

La CI (`.github/workflows/rust_ci.yml`) tourne ces trois commandes en matrice à chaque
push sur `main` et à chaque pull request : `cargo build --release`, `cargo fmt --all --
--check`, `cargo clippy --all-targets --all-features --workspace -- -D warnings`.
Toute modification doit passer ces trois checks avant d'être considérée terminée.

## Architecture

Généré depuis `esp-idf-template`, approche "std" (pas `no_std`). Deux fonctions d'init
sont obligatoires en tout début de `main()` et doivent rester en tête du fichier :

1. `esp_idf_svc::sys::link_patches()` — nécessaire pour que certains patches runtime
   d'`esp-idf-sys` se lient correctement (sans ça, comportement indéfini côté ESP-IDF).
2. `esp_idf_svc::log::EspLogger::initialize_default()` — relie la crate `log` (utilisée
   partout via `log::info!`, etc.) aux facilities de logging natives d'ESP-IDF.

Cible de compilation : `xtensa-esp32-espidf` (voir `.cargo/config.toml`), avec
`build-std = ["std", "panic_abort"]` — la std Rust est recompilée pour cette cible, ce
qui explique les temps de build plus longs que sur une cible desktop classique.

Dépendances clés (`Cargo.toml`) :
- `esp-idf-svc` (features `critical-section`, `embassy-time-driver`, `embassy-sync`) —
  bindings Rust "std" vers ESP-IDF : GPIO, HTTP server, mDNS, Wi-Fi, NVS, etc. viendront
  de là au fur et à mesure du développement des modules listés dans la section
  Conventions de code plus bas.
- `embassy-time` — primitives de temporisation async, utilisées avec le driver de temps
  fourni par `esp-idf-svc`.
- Les trois crates `esp-idf-*` sont patchées vers leurs dépôts Git `esp-rs` directement
  (`[patch.crates-io]`) plutôt que vers les versions publiées sur crates.io — l'écosystème
  `esp-rs` évolue vite et certains correctifs/fonctionnalités ne sont pas encore publiés.

Le toolchain ESP-IDF lui-même (compilateurs C, SDK IDF v5.5.3) est géré par `embuild`
(`build-rs`) et téléchargé dans `.embuild/` (ignoré par git) lors du premier build — ne
pas s'étonner d'un premier `cargo build` long.

### Les modules

```
src/
├── lib.rs          modules partagés et logique réutilisable
├── main.rs         init ESP32, brochage des relais, assemblage des tâches
├── device.rs       identité (MAC, nom, mot de passe AP), version d'API, uptime
├── wifi.rs         mode mixte AP + STA, scan, état réseau
├── mdns.rs         annonce _http._tcp
├── http_server.rs  les 8 routes de l'API v1
├── storage.rs      NVS : identifiants Wi-Fi, mise en service
├── circuits.rs     noms, calibres, usages — validation et normalisation
├── channels.rs     numéros de canaux (1-indexés) → gardes
├── safety.rs       point de passage unique vers un relais
├── relay.rs        une broche, deux méthodes
├── sensors.rs      cache des mesures + thread d'échantillonnage (cœur 1)
├── dht22.rs        pilote bit-bang du DHT22
└── ldr.rs          photorésistance sur ADC1

tests/
├── circuits_tests.rs  validation et normalisation de la mise en service
└── sensors_tests.rs   unités, état initial et défauts des capteurs
```

**Le brochage des relais est dans `main.rs`**, et nulle part ailleurs : canal 1 sur
GPIO 4 et canal 2 sur GPIO 27. Les constantes descriptives des capteurs sont dans
`lib.rs` : DHT22 sur GPIO 23 et photorésistance sur GPIO 34. Changer un fil, c'est
changer la ligne correspondante.

Deux points d'alimentation qui ont coûté une soirée de mise au point, et qu'aucune ligne
de code ne peut rattraper :

- **Le module double relais s'alimente en 5 V** (broche `5V`/`VIN` du DevKitC), pas en
  3,3 V. La bobine `SRD-05VDC-SL-C` ne colle pas à 3,3 V, alors que l'optocoupleur
  d'entrée s'allume dès ~1,2 V : sur du 3,3 V, la LED du canal obéit aux commandes et le
  contact ne bouge jamais. C'est le symptôme à reconnaître — commande apparemment saine,
  circuit jamais commuté.
- **Le module est actif au niveau bas** : `IN` tirée à la masse ferme le contact. Le sens
  vit dans `relay::NIVEAU_ACTIF`, et nulle part ailleurs.

Deux pièges qui ne se devinent pas, tous deux détaillés dans les modules concernés :

- **Le backend LLVM Xtensa ne compile pas la désérialisation serde_json d'un `f32`.**
  Utiliser `f64` — le JSON ne change pas, et le flottant est émulé sur cette cible de
  toute façon.
- **Un seul `read()` ne suffit pas à lire un corps de requête HTTP.** TCP découpe, et le
  JSON serait tronqué de façon intermittente. `lire_corps()` boucle jusqu'à épuisement.

## État d'avancement actuel

- [x] Environnement de développement Rust/ESP32 (`esp-rs`, `espup`, `ldproxy`, `espflash`)
      installé et fonctionnel.
- [x] Projet généré via `esp-idf-template`, premier "Hello, world!" flashé et vérifié sur
      le DevKit réel.
- [x] Contrôle GPIO basique (LED de test avant relais réel).
- [x] Pilotage de relais réels — 2 canaux, GPIO 4 et GPIO 27, module double relais
      alimenté en 5 V. Claquement des deux contacts vérifié le 29 août 2026, le canal 2
      alors sur GPIO 12 ; déplacé sur GPIO 27 le 10 septembre 2026 pour libérer la
      broche de strapping — recâblage de `IN2` et revérification à faire.
- [x] Serveur HTTP local pour recevoir les commandes ON/OFF.
- [x] mDNS pour la découverte automatique.
- [x] API v1 : canaux numérotés, codes HTTP, erreurs JSON. *Non vérifiée sur matériel.*
- [x] Mise en service en NVS (`/config/circuits`). *Non vérifiée sur matériel.*
- [x] Lecture de capteurs additionnels — DHT22 et photorésistance, publiés dans
      `sensors` de `/status`. **Vérifiée sur matériel le 29 août 2026** : les deux
      capteurs remontent jusqu'à l'application.
- [x] Extension à 2 canaux — câblée et vérifiée le 29 août 2026, sur carte d'essai et
      **hors 230 V**. Deux réserves matérielles avant tout raccordement au tableau,
      détaillées dans « Avant le premier raccordement au 230 V ».
- [ ] Déclaration des capteurs depuis l'app (`/config/modules`) — aujourd'hui, le
      câblage est décrit dans `main.rs` et l'app le dit.
- [ ] Journal des événements + `POST /time`.
- [ ] **Protection thermique du boîtier.** ⚠️ La ligne « logique de sécurité autonome »
      qui figurait ici était fausse : la coupure sur durée a été **retirée le 8 août
      2026** — elle ne protégeait ni le circuit, couvert par son DPN, ni le boîtier, une
      durée n'étant pas une température. `safety.rs` ne lit aucun capteur et **le
      firmware ne coupe plus rien de lui-même.** Ce qui viendra portera sur le matériel
      Habita : sonde au contact du relais ou de l'alimentation, seuils calibrés sur la
      carte réelle. Le DHT22 ne joue pas ce rôle — il mesure la pièce.

## Avant le premier raccordement au 230 V

Deux réserves matérielles, qu'aucune ligne de code ne peut lever — elles portent sur des
instants où le firmware ne tourne pas encore.

**Recâbler le fil de `IN2` (canal 2) de GPIO 12 vers GPIO 27.** GPIO 12 (MTDI) est une
broche de strapping : son niveau au reset fixe la tension d'alimentation de la flash, et
l'ESP32 y active un tirage interne vers le bas pour cela. Le module relais tire `IN2`
vers son niveau de repos ; sur GPIO 12, ce tirage maintenait la broche haute au reset —
flash mal alimentée, carte qui ne démarre plus (`invalid header: 0xffffffff` en boucle).
Le firmware pilote désormais le canal 2 sur GPIO 27 (`main.rs`, 10 septembre 2026 ;
GPIO 27, 26 et 25 n'ont aucune fonction de démarrage), mais le câble physique, lui,
reste à déplacer.

**Résistances externes de tirage sur `IN1` et `IN2`**, dans le sens du repos (vers le
haut, ce module étant actif au niveau bas). Entre le reset et la construction des
pilotes, les broches sont des entrées qui flottent pendant quelques centaines de
millisecondes. `Relay::new` impose l'état repos dès qu'il s'exécute, mais il ne s'exécute
pas avant : seule une résistance couvre cette fenêtre.

Un troisième point à surveiller, sans gravité mais qui fait perdre du temps : deux
bobines à ~70 mA s'ajoutent aux ~300 mA de l'ESP32 en émission Wi-Fi. Un port USB faible
peut provoquer un redémarrage au moment exact où les deux canaux commutent. Le remède est
une alimentation externe, jamais du code.

## Feuille de route (voir le planning complet dans le cahier des charges)

Phase 1 (faite) → Phase 2 : Firmware V0 (1 relais, sécurité de base) → Phase 4 :
Firmware V1 complet (2 canaux, sécurité fine, mDNS) → intégration avec l'app Flutter et
le boîtier physique.

## Documents de référence externes

Le cahier des charges complet et le planning détaillé du projet Habita existent dans un
document séparé (hors de ce dépôt). Si une décision de code semble en contradiction avec
ce qui est décrit ici, le signaler plutôt que de trancher silencieusement.

## Conventions de code

- Formatage : `cargo fmt` par défaut.
- Lint : `cargo clippy`, corriger les warnings sauf raison explicite de ne pas le faire.
- Gestion d'erreurs : utiliser `anyhow`/`Result` de façon explicite, éviter les
  `.unwrap()` en dehors du code de test ou de l'initialisation non récupérable — sur un
  firmware de sécurité, un panic non géré est un vrai risque fonctionnel.
- Nommage des modules : voir la carte plus haut. Un module par responsabilité, nom de
  fichier en anglais, commentaires et messages d'erreur en français.
