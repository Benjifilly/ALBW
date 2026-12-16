# ALBW · Guide français

[Accueil](../README.md) · [Dépannage en anglais](SETUP.md) · [Contribuer](../CONTRIBUTING.md)

ALBW permet de jouer à **A Link Between Worlds** à deux ou trois sur PC. Chaque joueur lance sa propre copie du jeu et retrouve les autres dans la même zone. Le projet est expérimental. Fais une sauvegarde de tes données avant de commencer.

## Prérequis

- Windows 64 bits, avec un pilote graphique à jour.
- [Rust via rustup](https://rustup.rs/) et [Git](https://git-scm.com/download/win). Git est facultatif si tu récupères le ZIP.
- Ta propre copie déchiffrée du jeu **EUR**, identifiant `00040000000EC400`. Le jeu, les clés et les sauvegardes sont exclus du dépôt.

## Installation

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

1. Clique sur **Play** et indique le dossier contenant le jeu.
2. Clique sur **Recompile** sous Play. ALBW génère sur ton PC le code qui relie le jeu à la coop. Si aucun compilateur C n’est détecté, tu peux accepter le téléchargement de Zig ou installer MinGW-w64 GCC.
3. Attends que **Native PC Port** s’affiche. Tu peux alors lancer le jeu.

## Jouer à plusieurs

L’hôte ouvre **Multiplayer → Host a room → Open room**. Les invités choisissent **Join** dans la liste. Si le salon reste invisible, l’hôte copie l’adresse **This network** et les invités la collent dans **Join by address**. Lancez le jeu avec la même version du client, puis retrouvez-vous dans la même zone.

Pour essayer seul, ouvre **ALBW.exe** deux fois. Crée un salon dans la première fenêtre et rejoins `127.0.0.1:24873` dans la seconde si tu as gardé le port par défaut.

**F1** ouvre le menu. **Tunics** sépare la tenue de la teinture. **Original** rétablit sa couleur initiale. **Settings → Link** permet de régler les pseudos et les portraits hors écran.

## Sauvegardes et mise à jour

Ferme les fenêtres du jeu et copie les dossiers `user/`, `players/` et `states/` s’ils existent. La progression, les ennemis et certains changements de zone peuvent se désynchroniser.

Avec Git, exécute `git pull --ff-only` puis `.\run-albw.cmd`. Avec un ZIP, extrais la nouvelle version dans un autre dossier. Si les fichiers de `overrides/` ont changé, utilise **Library → Recompile again**. Assure-toi que chaque joueur a effectué la même mise à jour.

Pour [signaler un problème](https://github.com/Benjifilly/ALBW/issues/new/choose), précise la version, la zone, le nombre de joueurs et les étapes pour reproduire le problème. Retire les chemins personnels et les adresses réseau des extraits de journal.
