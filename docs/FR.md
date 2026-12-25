# ALBW · Guide français

[Accueil](../README.md) · [Dépannage en anglais](SETUP.md) · [Contribuer](../CONTRIBUTING.md)

ALBW permet de jouer à **A Link Between Worlds** à deux ou trois sur PC. Chaque joueur lance sa propre copie du jeu et retrouve les autres dans la même zone. Le projet est expérimental. Fais une sauvegarde de tes données avant de commencer.

## Prérequis

- Windows 64 bits, avec un pilote graphique à jour.
- Pour compiler le client toi-même, installe [Rust via rustup](https://rustup.rs/) et [Git](https://git-scm.com/download/win). La version portable est déjà compilée.
- Ta propre copie déchiffrée du jeu **EUR**, identifiant `00040000000EC400`. Le jeu, les clés et les sauvegardes sont exclus du dépôt.

## Installation rapide

[Télécharge ALBW pour Windows x64](https://github.com/Benjifilly/ALBW/releases/latest/download/ALBW-Windows-x64.zip). Extrais tout le ZIP dans un dossier dédié, ouvre **ALBW.exe** et passe au [premier lancement](#premier-lancement). Garde le fichier `ALBW.portable` et le dossier `overrides/` à côté du programme.

La version portable vérifie les versions stables de GitHub au démarrage. Si une version plus récente est disponible, elle est téléchargée puis vérifiée. Ferme toutes les fenêtres du jeu pour l’installer, puis relance ALBW. Tu peux couper cette fonction dans **Paramètres → Général → Mises à jour automatiques**. En cas d’échec, consulte `albw-update.log` et le [guide de récupération](RELEASES.md).

## Compiler le client depuis les sources

Ouvre PowerShell après l’installation de Rust et de Git.

```powershell
git clone https://github.com/Benjifilly/ALBW.git
cd ALBW
rustup toolchain install stable-x86_64-pc-windows-gnu --profile minimal
.\run-albw.cmd
```

Tu peux aussi [télécharger le ZIP des sources](https://github.com/Benjifilly/ALBW/archive/refs/heads/main.zip). Extrais tout son contenu, ouvre un terminal dans le dossier contenant `Cargo.toml` et exécute les deux dernières commandes.

Le premier lancement construit le client. Cette étape peut prendre plusieurs minutes. Ensuite, tu peux ouvrir directement **ALBW.exe**. Garde le dossier **overrides** à côté de l’exécutable.

## Premier lancement

Depuis la [version 0.2.5](../CHANGELOG.md), le client suit la langue du système. Pour choisir le français, ouvre **Settings → General → Interface language** et sélectionne **Français**. Le réglage **Paramètres → Général → Langue de la console** détermine séparément la langue du jeu au prochain démarrage.

1. Clique sur **Jouer** et indique le dossier contenant le jeu.
2. Clique sur **Recompiler** sous Jouer. ALBW génère sur ton PC le code qui relie le jeu à la coop. Si aucun compilateur C n’est détecté, tu peux accepter le téléchargement de Zig ou installer MinGW-w64 GCC.
3. Attends que **Version PC native** s’affiche. Tu peux alors lancer le jeu.

## Jouer à plusieurs

**Utilisez la même version sur tous les PC.** Les versions antérieures à la v0.3.0 sont incompatibles. Le ZIP public permet de jouer en solo et en réseau local. Le [module Internet](ONLINE.md) reste en test privé.

1. L’hôte ouvre **Multijoueur → Aventure → Choisir…**. Il peut créer une aventure, reprendre celle du groupe ou importer une copie de sa sauvegarde personnelle. Il choisit ensuite **Créer un salon → Ouvrir le salon**.
2. Les invités du même réseau choisissent **Rejoindre**. Si le salon reste invisible, l’hôte copie l’adresse **Réseau local** et les invités la collent dans **Rejoindre par adresse**. Attendez la fin de la synchronisation, puis ouvrez le même emplacement.
3. L’hôte sauvegarde à la girouette. Les invités reçoivent la nouvelle sauvegarde en arrière-plan. Après le départ de l’hôte, **Continuer en solo** crée une copie indépendante à partir de la dernière sauvegarde entièrement reçue. Les changements plus récents peuvent être perdus.

Le groupe partage les rubis, les outils de Ravio, les dons de Maiamai et les clés de donjon. Les cœurs actuels, l’endurance, la position, les tenues et les commandes restent individuels. Certains événements de l’histoire peuvent encore différer entre joueurs.

Les aventures sont rangées dans `user/coop/`. Les états rapides **F5 / F8** restent disponibles en solo, avec des emplacements distincts pour chaque copie. Consulte le [guide des sauvegardes et de la récupération](SHARED_SAVES.md). Partage ton aventure uniquement avec des personnes de confiance et garde le port du salon sur le réseau local.

Pour essayer seul, ouvre **ALBW.exe** deux fois. Crée un salon dans la première fenêtre et rejoins `127.0.0.1:24873` dans la seconde si tu as gardé le port par défaut.

**F1** ouvre le menu. Le personnage et le décor se mettent à jour derrière le volet quand tu changes de tenue ou que tu actives ou désactives un pack. La partie reste en pause. **Tuniques** sépare la tenue de la teinture. **D’origine** rétablit sa couleur initiale. **Paramètres → Link** permet de régler les pseudos et les portraits hors écran.

### Revenir après une chute

Si un autre joueur est encore debout, choisis **Regarder** après ta défaite. Le bouton du jeu affiche **Regarder** en français et **Spectate** en anglais. Dans les autres langues du jeu, il conserve son libellé d’origine. Le nom du joueur que tu regardes apparaît en jaune au-dessus des cœurs. Utilise **L** et **R** pour changer de point de vue quand deux compagnons sont disponibles.

Si un message annonce la chute de ton compagnon, attends qu’il passe en spectateur, puis active une **girouette**. Son retour est annoncé au même endroit.

## Sauvegardes et mise à jour

Ferme les fenêtres du jeu et copie les dossiers `user/`, `players/` et `states/` s’ils existent. La progression, les ennemis et certains changements de zone peuvent se désynchroniser.

**À partir de la v0.2.2**, si les mises à jour automatiques sont activées, la première fenêtre de la version portable vérifie les fichiers de la coop. Avec une seule copie EUR détectée et déjà compilée en mode natif, ALBW lance la mise à jour nécessaire en arrière-plan. Attends la fin de la barre de progression avant de rejoindre un salon. Le nombre indiqué par **en cache** correspond aux fichiers déjà compilés qui servent à nouveau.

Une mise à jour de l’interface seule ne demande aucune compilation. Conserve le cache local dans `%LOCALAPPDATA%\3dsrecomp`. Un changement de compilateur, de code du jeu ou une suppression du cache peut imposer une compilation complète. En cas d’échec ou si tu as plusieurs copies du jeu, sélectionne la bonne copie dans **Bibliothèque → Recompiler à nouveau**.

Si tu compiles depuis les sources, les mises à jour restent manuelles. Avec Git, exécute `git pull --ff-only` puis `.\run-albw.cmd`. Avec un ZIP, extrais la nouvelle version dans un autre dossier. Si les fichiers de `overrides/` ont changé, utilise **Bibliothèque → Recompiler à nouveau**. Assure-toi que chaque joueur a effectué la même mise à jour.

Pour un problème de sécurité, utilise le [formulaire privé](https://github.com/Benjifilly/ALBW/security/advisories/new) et lis les [consignes de confidentialité](../SECURITY.md).

Pour [signaler un problème](https://github.com/Benjifilly/ALBW/issues/new/choose), précise la version, la zone, le nombre de joueurs et les étapes pour reproduire le problème. Retire les chemins personnels et les adresses réseau des extraits de journal.
