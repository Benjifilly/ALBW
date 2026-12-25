# Sauvegardes communes d'aventure — Architecture, protocole et guide

**Jeu ciblé** : *The Legend of Zelda: A Link Between Worlds* (EUR v1.0, `PROGRAM_ID = 0x0004_0000_000E_C400`)
**Protocole réseau** : salon LAN **`VERSION = 5`**, protocole co-op **`COOP_PROTOCOL = 20`**, enveloppe d'aventure **`b"ADV1"`** (`format_version = 1`)
**Principe fondamental** : **l'hôte fait autorité**, les sauvegardes personnelles (`user/savedata/00040000000EC400/`) ne sont **jamais modifiées ni écrasées** par la coopération.

---

## 1. Architecture des sauvegardes communes

### 1.1 Isolation du système de fichiers (`FsState` & `host_archive.rs`)

Toute aventure partagée s'exécute dans un répertoire dédié sous `user/coop/`, totalement séparé des sauvegardes personnelles (`user/savedata/00040000000EC400/`) et des réglages individuels (`settings.toml`, teintures, touches, audio/vidéo) :

- **Redirection dynamique (`crates/zakuro-core/src/services/fs.rs`)** :
  - `FsState` maintient un champ runtime non sérialisé (`#[serde(skip)] savedata_override: Option<PathBuf>`).
  - Un unique helper `savedata_archive()` achemine `ARCHIVE_SAVEDATA (0x0004)`, `FormatThisUserSaveData (0x080F)` et `FormatSaveData (0x084C)` vers la racine active (`savedata_override` si défini, sinon `user/savedata/00040000000EC400`). Les autres archives (`EXTDATA`, `SHARED_EXTDATA`, `SYSTEM_SAVEDATA`, `SDMC`) restent sur `user_dir`.
  - **Verrou sur handles ouverts** : `set_savedata_override()` **refuse** tout changement de racine tant que `open_savedata_handles() > 0` (archives `ARCHIVE_SAVEDATA`, fichiers `FileBacking::Host` et répertoires ouverts sous la racine active). L'application ferme proprement l'instance de jeu (après flush si sale) avant de changer de racine.
- **Détection fiable des points de sauvegarde (`commit`)** :
  - Les opérations `Write (0x0803)`, `SetSize (0x0805)`, `Create*`, `Delete*`, `Rename*` et `Format*` sur la racine active marquent `savedata_dirty = true` et enregistrent les chemins touchés.
  - `FSFile::Write` utilise `host_archive::write_at_checked()` et propage les erreurs disque plein / droits (`FS_OUT_OF_SPACE`, `FS_ACCESS_DENIED`, `FS_FILE_NOT_FOUND`, `FS_NOT_IMPLEMENTED`) au lieu de renvoyer un faux succès IPC `0`.
  - `FSFile::Flush (0x0809)` exécute `host_archive::fsync_file()`.
  - Un commit officiel incrémente `savedata_revision` et arme `take_savedata_commit()` :
    1. sur **`ControlArchive (0x080D, action = 0)`** (`ARCHIVE_ACTION_COMMIT_SAVE_DATA`) ;
    2. à la **fermeture du dernier handle de fichier de sauvegarde ouvert** (`FSFile::Close 0x0808`, avec comptage de références sur `OpenLinkFile 0x080C`) lorsque `savedata_dirty` est vrai ;
    3. via **`force_commit_savedata()`** lors de la fermeture propre (`leave_room()`, changement de mode, `shutdown()`).
  - Le mode `preview` (aperçu garde-robe en pause) continue de bloquer écritures et commits.
- **Garde anti-contamination sur `load_state()` (`crates/zakuro-core/src/state/mod.rs`)** :
  - `load_state()` préserve les champs `#[serde(skip)]` (`savedata_override`, révision, état dirty) et compare l’identité de la copie avant toute modification. Les anciens états personnels sans identifiant restent lisibles en mode personnel. Une copie solo exige son propre identifiant, même quand aucun fichier de sauvegarde n’était ouvert.
  - Avant toute mutation de l'émulateur, `validate_savedata_paths()` rejette tout savestate contenant des chemins `OpenArchive.host` / `SavedBacking::Host` pointant hors de la racine active (impossible de charger un état solo en co-op ou un état `user/coop/` en solo).

### 1.2 Autorité de l'hôte & cycle de vie session

- **Autorité liée au transport uniquement** : l'identité de l'hôte provient exclusivement de la couche transport (`room.is_host()`, `room.host_mac()` en LAN via réservation de `LAN_HOST` + `FromRoom::Welcome`, et en Internet/EOS via l'hôte authentifié de la session). Aucun paquet invité ni `members().first()` n'est jamais utilisé pour déterminer l'hôte.
- **Invité bloqué avant montage** : lorsqu'un invité rejoint un salon, toute instance personnelle d'ALBW est fermée (après flush si sale), et le démarrage du jeu ainsi que `link_room()`, `bind_wallet()`, `frame_with_packets()` et `keepalive_with_packets()` restent bloqués jusqu'à réception, vérification SHA-256 et montage de la sauvegarde d'aventure dans un répertoire de session isolé. Un invité ne peut **jamais** pousser sa sauvegarde vers l'hôte ni injecter son avancement personnel.
- **Politique `F5` / `F8` (savestates)** :
  - En **solo personnel**, les états rapides conservent leur chemin habituel, `states/<program_id>/<slot>.state`.
  - Après **Continuer en solo**, chaque copie dispose de ses propres emplacements sous `user/coop/solo_exports/<export_id>/states/`. Vous pouvez utiliser le même numéro dans plusieurs copies sans écraser les autres. Le chargement direct d’un fichier d’une autre copie est également refusé.
  - En **coopération partagée (`self.room.is_some()`)** : `F5`, `F8`, `Action::{SaveState, LoadState}` et les commandes playtest `SaveState` / `LoadState` / `LoadStateFile` sont **désactivés** avec message explicite afin de prévenir toute divergence ou contamination d'archive. `ImportAzaharSave` est également bloqué en co-op et en copie solo.

---

## 2. Format de stockage sur disque

Toutes les données co-op vivent sous `<user_dir>/coop/` :

```text
<user_dir>/coop/
├── adventures/
│   └── <adventure_id>/
│       ├── .host.lock
│       ├── .lock
│       ├── metadata.json
│       ├── savedata/
│       │   ├── 00040000000EC400.format
│       │   └── 00040000000EC400/
│       │       ├── Save_0.bin
│       │       ├── Save_1.bin
│       │       ├── Save_2.bin
│       │       └── SaveCommon.bin
│       └── backups/
│           └── rev-000001-<sha8>/
│               ├── metadata.json
│               └── savedata/...
├── sessions/
│   ├── last_valid.json
│   ├── by_adventure/<adventure_id>.json
│   └── <session_id>/
│       ├── staging/
│       ├── cache_staging/
│       ├── revisions/rev-000002/00040000000EC400/...
│       ├── savedata/
│       │   ├── 00040000000EC400.format
│       │   └── 00040000000EC400/...
│       └── last_valid.json
└── solo_exports/
    └── <export_id>/
        ├── states/00040000000EC400/<slot>.state
        ├── metadata.json
        └── savedata/...
```

### Invariants de sécurité et d'intégrité

- **Identifiants et noms** : `validate_adventure_id()` n'autorise que `[a-z0-9_-]{1..=48}` ; `sanitize_adventure_name()` nettoie les caractères de contrôle/bidi (`1..=36` caractères).
- **Allowlist stricte des fichiers** : seuls `Save_0.bin`, `Save_1.bin`, `Save_2.bin` et `SaveCommon.bin` (plus le fichier frère `00040000000EC400.format`, 16 octets) sont empaquetés, vérifiés et transférés. `.azahar_migrated`, `settings.toml`, tout fichier inconnu, traversée (`..`, `/`, `\`), flux ADS Windows (`:`), octet nul (`\0`), nom réservé (`CON`, `NUL`, `COM1..9`, `LPT1..9`) ou lien symbolique / *reparse point* sous la racine sont rejetés (`host_archive::HostArchive::resolve()` et `albw_adventure::validate_save_filename()`).
- **Gabarits EUR v1.0 validés CRC32** : ALBW EUR efface les 3 emplacements au démarrage si l'un des fichiers `Save_0..2.bin` ou `SaveCommon.bin` manque. Lors d'un import d'un seul emplacement personnel (`Save 1/2/3`) ou d'une copie vers un dossier vierge, `empty_albw_slot_bytes()` (`5 636` octets, 4 CRC32 IEEE valides) et `empty_albw_common_bytes()` (`512` octets, CRC32 valide) initialisent les emplacements frères sans jamais copier ni fuiter les autres emplacements personnels.
- **Métadonnées (`metadata.json`, `format_version = 1`)** : enregistre `program_id`, `id`, `name`, `revision`, `created_unix`, `updated_unix`, `sha256` global, `uncompressed_len`, la table `files: Vec<FileMeta>` (taille + SHA-256 par fichier), `solo_only`, `origin_id`, `last_session_id`.
- **Écritures atomiques, rotation et verrous** :
  - `host_archive::write_file_atomic()` écrit dans un fichier temporaire unique `.tmp.<pid>.<seq>` dans le même répertoire parent, appelle `sync_all()`, ferme le handle puis effectue un `rename` atomique (jusqu'à 5 tentatives courtes sous Windows en cas de partage transitoire), en nettoyant le `.tmp` en cas d'erreur.
  - Les sauvegardes de secours tournent automatiquement dans `backups/rev-<NNNNNN>-<sha8>/` jusqu'à **`MAX_BACKUPS = 5`**.
  - Le système réserve `.host.lock` à l’hôte pendant tout le salon et `.lock` pendant chaque écriture. Les fichiers peuvent rester après la fermeture. Le système libère automatiquement les verrous à la fin du processus, y compris après un arrêt brutal. Laissez ces fichiers en place. Le nettoyage des aventures ignore les dossiers verrouillés.
  - `SaveCommitWorker` exécute les commits en jeu sur un thread d'arrière-plan (sans figer le rendu ni l'UI) et garantit une terminaison propre via `drain_and_join()` / `Drop` lors de `leave_room()` et `shutdown()`.

---

## 3. Protocole réseau (`VERSION = 5`, `COOP_PROTOCOL = 20`, `b"ADV1"`)

### 3.1 Compatibilité et refus explicite

- **LAN (`crates/zakuro-core/src/room.rs`)** : `VERSION = 5` et `COOP_PROTOCOL = 20`. Un client d'une ancienne version reçoit un refus explicite (`"Incompatible version (room v5 / co-op 20). Please update ALBW to join."`).
- **Internet / EOS (`crates/zakuro-core/src/room/online/session.rs`)** : partage `room::COOP_PROTOCOL` (`20`) et introduit l'opcode dédié `INCOMPATIBLE = 19` (distinct de `REFUSED`) renvoyant `"Incompatible version — please update ALBW to join."`.

### 3.2 Enveloppe `b"ADV1"` et transfert fenêtré

Les messages de sauvegarde circulent dans `ToRoom::Coop` / `FromRoom::Coop` avec le préfixe **`b"ADV1"`** (`AdventureMsg::{Hello, Manifest, Request, Chunk, Ack, CommitRevision, Abort, Rejected}`), démultiplexés en amont de `albw_coop` (`is_adventure_frame()` ; `Packet::decode_with_snap()` les ignore). Ce design fonctionne **avant** le démarrage de la ROM et n'alourdit jamais les paquets gameplay 60 Hz.

| Paramètre | Valeur | Rôle |
| --- | --- | --- |
| Taille de fragment LAN | `CHUNK_SIZE_LAN = 8 192` octets | Débit fluide en réseau local |
| Taille de fragment EOS | `CHUNK_SIZE_EOS = 4 096` octets | Évite la famine sur le canal ordonné EOS (`MTU = 1 170`) |
| Fenêtre en vol | `TRANSFER_WINDOW = 2` | Max 2 fragments sans acquittement ; priorité préservée au gameplay |
| Débit plafond | `MAX_BYTES_PER_SEC = 256 KiB/s` | Empêche la saturation des files (`SERVER_OUTBOX_CAP = 128`, `COOP_KEPT = 256`) |
| Plafond trame `ADV1` | `<= 16 KiB` (`<= room::LARGEST = 64 KiB`) | Rejet avant allocation / décodage |
| Plafonds bundle | `MAX_SINGLE_FILE = 256 KiB`, `MAX_BUNDLE_UNCOMPRESSED = 1 MiB`, `MAX_BUNDLE_COMPRESSED = 1 MiB`, `MAX_CHUNKS = 256` | Protection mémoire & anti-bombe LZ4 (`lz4_decompress_bounded` vérifie l'en-tête `u32` avant décompression) |
| Reprise / timeout | `CHUNK_RETRY_AFTER = 600 ms`, `TRANSFER_TIMEOUT = 20 s` | `Ack` sélectifs (`missing`), tolérance doublons et désordre, reprise sur reconnexion |

**Contrôles d'intégrité côté récepteur (`AdventureGuestReceiver`)** :
1. Rejet de tout `Manifest`, `Chunk`, `CommitRevision` ou `Abort` dont `from_mac != expected_host_mac` (`spoofed_count++`). L'hôte rejette tout message de poussée envoyé par un invité.
2. Rejet de tout retour en arrière (`revision < mounted_revision`) et de toute équivocation (même `revision` avec SHA-256 différent).
3. Vérification complète sur le bundle réassemblé : décompression LZ4 bornée -> taille exacte -> SHA-256 global -> `program_id` -> allowlist de noms -> écriture atomique en `staging/` -> re-vérification disque -> permutation atomique vers `savedata/` lors du premier montage.
4. Si l’hôte sauvegarde à nouveau, `CommitRevision` déclenche une nouvelle demande. L’invité vérifie les fichiers reçus dans `cache_staging/`, puis conserve la copie dans `revisions/rev-<NNNNNN>/`. Le jeu continue d’utiliser le dossier déjà ouvert. Le pointeur de l’aventure avance seulement après validation. Si le transfert échoue, l’export solo conserve la dernière révision complète.

---

## 4. Récupération après incident

| Incident | Comportement automatique | Action utilisateur si nécessaire |
| --- | --- | --- |
| **Crash pendant une écriture** | Au démarrage / à l'ouverture, `cleanup_orphaned_temps()` et `recover_adventure()` suppriment les `.tmp.*`, `staging/` et `.swap-old-*` orphelins. | Aucune. |
| **Sauvegarde active tronquée ou corrompue** | `recover_adventure()` vérifie les SHA-256 contre `metadata.json` et restaure automatiquement la plus récente sauvegarde valide dans `backups/rev-*/` (toast *« Aventure restaurée depuis une sauvegarde de secours. »*). | En cas de besoin manuel, ouvrir le dossier de l'aventure depuis le menu F1 et inspecter `backups/`. |
| **Fermeture brutale de l'hôte** | L'invité est notifié (*« L’hôte a quitté la partie. »*), sa dernière copie locale validée pour cette aventure est préservée ; il n'est jamais promu hôte et ses sauvegardes personnelles ne sont pas touchées. | Cliquer sur **Continuer cette aventure en solo** dans **F1 → Multijoueur** pour créer une copie solo indépendante dans `solo_exports/`. |
| **Coupure réseau pendant le transfert** | Le transfert est interrompu côté hôte, la copie partielle reste confinée dans `staging/` ou `cache_staging/` sans jamais être montée ; la reconnexion reprend ou redémarre proprement sur la dernière révision. | Cliquer sur **Réessayer** ou **Annuler** dans l'encart de synchronisation si le délai expire (`20 s`). |
| **Disque plein ou dossier en lecture seule** | L'erreur d'écriture est remontée proprement au jeu et à l'UI sans corrompre la sauvegarde active ni les sauvegardes personnelles. | Libérer de l'espace disque ou vérifier les permissions du dossier `user/coop/`. |

---

## 5. Guide utilisateur rapide

1. **Créer ou choisir une aventure (hôte)** : ouvrir **F1 → Multijoueur** (onglet **Internet** ou **Réseau local**), puis cliquer sur **Choisir…** dans l'encart **Aventure** :
   - **Nouvelle aventure** : démarre une sauvegarde commune vierge.
   - **Importer une sauvegarde personnelle** : copie au choix **Sauvegarde 1**, **2**, **3** ou **Tous les emplacements** vers une aventure commune indépendante. *Vos sauvegardes personnelles ne sont jamais modifiées.*
   - **Reprendre / Renommer / Dupliquer / Supprimer** : gérez plusieurs aventures distinctes (par exemple une par groupe d'amis) sans aucun mélange. La suppression demande toujours confirmation.
2. **Ouvrir le salon et jouer** : lancer le salon (Internet ou LAN). L'hôte bascule automatiquement sur l'aventure sélectionnée.
3. **Rejoindre en tant qu'invité** : rejoindre le salon normalement. Le jeu affiche **Synchronisation de l'aventure…** puis charge automatiquement la copie de l'aventure de l'hôte dès qu'elle est vérifiée — que vous ayez déjà une sauvegarde personnelle ou aucune.
4. **Sauvegarder en partie** : utilisez les girouettes en jeu comme d'habitude. Lorsque l'hôte sauvegarde, une notification discrète (*« Sauvegarde commune mise à jour. »*) confirme la mise à jour et la création d'une copie de secours. Les états rapides **F5 / F8** sont désactivés pendant la coopération partagée pour protéger l'avancement.
5. **Continuer en solo ou revenir à vos sauvegardes personnelles** :
   - Après le départ de l'hôte, choisissez **Continuer en solo** pour créer une copie solo indépendante (modifiable librement sans affecter le groupe ni vos sauvegardes personnelles).
   - Quitter le salon ou cliquer sur **Revenir à la sauvegarde personnelle** ferme proprement l'aventure et restaure l'accès à vos sauvegardes solo habituelles.
