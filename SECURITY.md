# Sécurité · Security

[Signaler un problème en privé / Report a vulnerability privately](https://github.com/Benjifilly/ALBW/security/advisories/new)

## Français

### Signaler un problème

Utilisez le formulaire privé ci-dessus. Indiquez la version d’ALBW, votre version de Windows, le mode de jeu et l’effet observé. Donnez les étapes minimales pour reproduire le problème avec des données de test. Gardez les détails sensibles hors des issues et discussions publiques.

Retirez les chemins personnels, adresses, codes de salon et identifiants Epic des journaux. Ne joignez jamais de ROM, clé, sauvegarde, capture réseau ni copie de la mémoire.

### Versions et précautions

Les correctifs concernent la [dernière version stable](https://github.com/Benjifilly/ALBW/releases/latest) pour Windows x64.

- **Réseau local.** Rejoignez uniquement des personnes de confiance. Les échanges LAN ne sont pas chiffrés par l’application. Gardez le port 24873 sur le réseau local.
- **Sauvegardes.** L’hôte transmet une copie de l’aventure aux invités, qui peuvent la conserver après la partie. Les fichiers coop sont rangés dans `user/coop/`. Conservez une copie de secours avant de mettre à jour le client.
- **Mises à jour.** Le client vérifie la version, l’adresse de téléchargement, la taille et l’empreinte SHA-256 annoncées par GitHub. L’installateur vérifie à nouveau l’empreinte et remplace uniquement les fichiers prévus. La confiance repose sur le dépôt GitHub et le compte du mainteneur.
- **Internet.** Le module Epic Online Services reste réservé aux essais privés. Il est distribué séparément et se met à jour en remplaçant le paquet de test complet.

## English

### Reporting a vulnerability

Use the [private reporting form](https://github.com/Benjifilly/ALBW/security/advisories/new). Include your ALBW and Windows versions, the play mode, the impact you observed and the minimum steps to reproduce it with test data. Keep sensitive details out of public issues and discussions.

Remove personal paths, addresses, invitation codes and Epic credentials from logs. Never attach game files, keys, saves, packet captures or memory dumps.

### Supported versions and precautions

Security fixes target the [latest stable Windows x64 release](https://github.com/Benjifilly/ALBW/releases/latest).

- **Local network.** Only play with people you trust. LAN messages have no application-level encryption. Keep port 24873 on your local network.
- **Saves.** Guests receive a copy of the host’s adventure and can keep it after leaving. Co-op files live in `user/coop/`. Keep a backup before updating.
- **Updates.** The client checks the version, download URL, size and SHA-256 digest from GitHub. The installer checks the digest again and replaces only the expected files. These checks rely on the integrity of the repository and maintainer account.
- **Internet.** The optional Epic Online Services module is distributed separately for private testing. Replace the entire test package to update it.
