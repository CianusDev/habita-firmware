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
- Tests : pas de tests unitaires actuellement. `harness = false` est réglé dans
  `Cargo.toml` (uniquement pour éviter des erreurs rust-analyzer avec la cible
  `espidf`, pas parce que le testing est exclu) — à revoir si des tests sont ajoutés.

La CI (`.github/workflows/rust_ci.yml`) tourne ces trois commandes en matrice à chaque
push sur `main` et à chaque pull request : `cargo build --release`, `cargo fmt --all --
--check`, `cargo clippy --all-targets --all-features --workspace -- -D warnings`.
Toute modification doit passer ces trois checks avant d'être considérée terminée.

## Architecture

Le projet est actuellement à l'état minimal (`src/main.rs` uniquement, sortie
"Hello, world!" sur les logs) — généré depuis `esp-idf-template`, approche "std" (pas
`no_std`). Deux fonctions d'init sont obligatoires en tout début de `main()` et devront
rester en tête de toute évolution du fichier :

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

Il n'y a pour l'instant qu'un seul fichier source. Au fur et à mesure que les modules du
périmètre V1 (relais, sécurité, serveur HTTP, mDNS, config GPIO) seront implémentés,
proposer une structure de fichiers avant de la créer, comme indiqué dans les Conventions
de code ci-dessous.

## État d'avancement actuel

- [x] Environnement de développement Rust/ESP32 (`esp-rs`, `espup`, `ldproxy`, `espflash`)
      installé et fonctionnel.
- [x] Projet généré via `esp-idf-template`, premier "Hello, world!" flashé et vérifié sur
      le DevKit réel.
- [x] Contrôle GPIO basique (LED de test avant relais réel).
- [x] Pilotage d'un relais réel (1 canal).
- [ ] Logique de sécurité autonome (surcharge/surchauffe).
- [ ] Serveur HTTP local pour recevoir les commandes ON/OFF.
- [ ] mDNS pour la découverte automatique.
- [ ] Extension à 2 canaux.
- [ ] Configuration manuelle des capteurs/actionneurs sur broches libres.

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
- Nommage des modules à définir au fur et à mesure (`relay`, `safety`, `http_server`,
  `mdns`, `gpio_config`...) — proposer une structure de fichiers avant de la créer si le
  projet grossit.
