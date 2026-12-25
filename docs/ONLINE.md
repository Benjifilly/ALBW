# Jouer par Internet avec un code de salon

**Test privé sur Windows x64.** L’hôte peut inviter jusqu’à deux amis. Le jeu utilise les relais Epic Online Services (EOS). Il ne demande ni ouverture de port, ni VPN, ni lancement d’Epic Games Launcher. Le ZIP Internet de test inclut le module et sa configuration. Le paquet standard ne les inclut pas. Le solo et le réseau local restent disponibles sans ce module.

## Inviter un ami

1. Dans ALBW, ouvrir **F1 → Multijoueur → Internet → Ouvrir le salon**. Attendre l’affichage du code, puis choisir **Copier** et le transmettre en privé.
2. Sur le deuxième PC, ouvrir **Internet → Rejoindre par code**. Coller le code ou utiliser **Clavier** à la manette. Les espaces, tirets et minuscules sont acceptés.
3. Vérifier le pseudo de l’invité et choisir **Accepter** ou **Refuser** dans le menu multijoueur de l’hôte. Une demande expire au bout de 30 secondes. Un pseudo ne prouve pas l’identité du joueur.
4. Reprendre le jeu. Le menu indique le temps d’aller-retour vers l’hôte en millisecondes. Une brève interruption peut se résorber automatiquement. Après 15 secondes sans message, il faut refaire une demande si le salon est toujours ouvert. Si l’hôte quitte, il faut ouvrir un nouveau salon.

## Compatibilité et rubis

Tous les joueurs doivent utiliser la même génération du client. La v0.3.0 utilise le protocole coop **20** sur LAN et Internet et la version **5** du salon LAN. Les générations précédentes (18/3 et 19/4) ne peuvent pas rejoindre cette nouvelle version et reçoivent un refus explicite. Le numéro du canal EOS reste inchangé.

À l’entrée dans un salon, l’hôte partage automatiquement sa sauvegarde d’aventure commune (isolée des sauvegardes personnelles) avec les invités avant le lancement de la partie. Pour protéger la cohérence de cette aventure partagée, les états rapides **F5 / F8** sont désactivés en coopération partagée tout en restant disponibles en solo (voir [SHARED_SAVES.md](SHARED_SAVES.md)).

L’hôte valide les gains, les dépenses, les neuf outils payants de Ravio, les dons de Maiamai et les clés de donjon. Les contrôles continuent pendant une pause F1. Chaque client applique la correction en reprenant la partie. Les modifications de rubis avec les outils de test restent locales.

La synchronisation reste expérimentale. Vérifier les ramassages simultanés et les passages de portes quand plusieurs joueurs tentent de dépenser la même ressource. Certains événements de l’histoire restent locaux.

## Fonctionnement

Le [module des salons](../crates/zakuro-core/src/room/online.rs) génère huit caractères aléatoires, sans I, O, 0 ni 1. Un code permet de trouver l’hôte pendant 24 heures au maximum. La [session](../crates/zakuro-core/src/room/online/session.rs) vérifie la version du protocole coop et le jeu annoncé. Les deux places réservées aux invités incluent les demandes en attente. L’accord porte sur une connexion précise.

Le [module Windows](../scripts/eos/bridge.h) utilise un canal EOS fiable et ordonné. L’hôte attribue l’identité de l’expéditeur et relaie les messages entre invités. Le jeu ne tente pas de liaison directe entre les PC. Le protocole du salon LAN reste indépendant. Les tests de routage, d’admission, de fragmentation et de reprise s’exécutent sans accès Internet avec `cargo test --locked --profile dev-fast -p zakuro-core room::`.

## Construire le ZIP privé Internet

Réserver cette procédure au responsable du paquet. Dans le portail Epic, utiliser un client de jeu distinct du client de développement, avec une politique personnalisée exigeant un utilisateur authentifié. Pour le test par code, limiter les actions à `lobbies:connect`, `lobbies:readLobby` et `lobbies:findLobbies`. Ne jamais utiliser un client serveur. Le formulaire Windows reprend les trois identifiants de déploiement du profil de développement s’il existe. Renseigner les deux champs du client dédié.

```powershell
$zip = "$env:USERPROFILE\Downloads\EOS-SDK-61511980-Release-v1.20.1.3.zip"
.\scripts\eos\configure.ps1 -Player
.\scripts\build-portable.ps1 -InternetTestSdkZip $zip
```

Le profil local `%LOCALAPPDATA%\ALBW\eos-player.dat` est protégé par Windows DPAPI. **Tous les destinataires peuvent extraire les identifiants du client joueur depuis le module compilé.** Le module joueur ne charge aucun profil de développement. Garder les fichiers de configuration et le ZIP hors du dépôt et des publications publiques. Sans l’option `-InternetTestSdkZip`, la construction standard reste indépendante du SDK.

Extraire `dist/ALBW-Internet-test-Windows-x64.zip` dans un dossier neuf sur chaque PC. Consulter `INTERNET.txt` pour les prérequis, les modalités du test et les conditions du module. Les mises à jour standard ne mettent pas à jour le module Internet. Remplacer le paquet de test complet à chaque nouvelle version.

## Test du SDK Windows pour le développement

Le test est indépendant du jeu. Il utilise le SDK C officiel pour Windows x64, GCC et Windows PowerShell. Le programme extrait uniquement les en-têtes, la bibliothèque d’importation et la DLL x64 dans `target`. Il vérifie la signature de la DLL avant de l’utiliser. Conserver l’archive Epic en dehors du dépôt.

Depuis la racine du dépôt, adapter le chemin du ZIP puis vérifier le chargement du SDK. Cette première commande ne lit aucun identifiant.

```powershell
$zip = "$env:USERPROFILE\Downloads\EOS-SDK-61511980-Release-v1.20.1.3.zip"
.\scripts\eos\probe.ps1 -SdkZip $zip
```

Pour installer le module de développement, placer le dossier `online` à côté du fichier `ALBW.exe`. Depuis la racine du dépôt, la commande suivante prépare `online/ALBW-Online.exe` et `online/EOSSDK-Win64-Shipping.dll` après vérification de la signature et essai hors ligne. Les bibliothèques Visual C++ x64 sont également nécessaires.

```powershell
.\scripts\eos\probe.ps1 -SdkZip $zip -BuildWorker .\online
```

Pour tester un déploiement Epic, ouvrir le formulaire avec `.\scripts\eos\configure.ps1`. Utiliser les identifiants produit, sandbox et déploiement d’un même environnement, puis les deux valeurs du client de jeu non privilégié. Ne jamais utiliser un client serveur ou d’administration. Les cinq champs sont protégés par Windows DPAPI pour le compte courant dans `%LOCALAPPDATA%\ALBW\eos-dev.dat`. Les autres applications du même compte peuvent potentiellement y accéder. Garder ce fichier hors des archives, des captures et du dépôt. Sa suppression efface la configuration locale du test et conserve l’identité gérée par le SDK.

```powershell
.\scripts\eos\probe.ps1 -SdkZip $zip -Online
```

Cette commande crée ou réutilise un identifiant d’appareil EOS, ouvre une session Connect et vérifie la politique de relais. Elle crée un salon de trois places sans annonce publique, recherche le code exact, vérifie l’identité de l’hôte et demande la fermeture du salon. Elle interroge ensuite le service de détection du NAT. Le test ne lit ni la ROM ni les sauvegardes.

### Essai entre deux clients de développement

Chaque environnement doit être configuré séparément pour le même déploiement, avec son propre identifiant d’appareil. Les commandes suivantes nécessitent deux consoles interactives et le SDK C. Ne jamais envoyer les identifiants du client à un autre joueur. Le programme de diagnostic ne fait pas partie du paquet Windows.

```powershell
# Sur le premier PC
.\scripts\eos\probe.ps1 -SdkZip $zip -Peer Host
# Sur le second PC
.\scripts\eos\probe.ps1 -SdkZip $zip -Peer Join
```

L’hôte affiche un code temporaire. Le saisir chez l’invité dans les deux minutes. L’hôte a ensuite 30 secondes pour répondre avec Y ou N. Échap ferme l’attente. Seul l’hôte peut accepter la connexion. Le diagnostic attend un seul invité et n’affiche pas son pseudo. Fermer le test en cas de demande inattendue. Pour vérifier le relais, ajouter `-ForceRelay` aux **deux** commandes. Ne conserver ni capture ni journal du code actif.

Le salon sert à retrouver l’identité EOS de l’hôte. L’invité ne rejoint pas la liste des membres EOS. Le programme vérifie le code, la catégorie de salon et le mode de visibilité avant de demander une connexion P2P. Le canal de diagnostic envoie un message initial de deux octets. Après acceptation, l’hôte transmet 65 536 octets aléatoires en 57 paquets fiables et ordonnés. Il compare le retour octet par octet avant de confirmer la réception.

### Résultats du prototype

Essais avec le SDK C 1.20.1.3, un PC Windows et une deuxième identité dans le bac à sable Windows sur le même accès Internet.

| Vérification | Résultat |
|---|---|
| Connexion par appareil, redémarrage | Identité locale réutilisée, sans saisie de compte Epic |
| Salon sur invitation stricte | L’hôte le retrouve, mais l’invité reçoit `EOS_Sessions_NotAllowed` |
| Visibilité `EOS_LPL_JOINVIAPRESENCE` sans publication de présence | Recherche par code de huit caractères réussie par l’invité, sans activer `JoinLobbyById` |
| Hôte qui refuse | Aucun échange validé. L’invité attend encore le délai de 45 secondes |
| Hôte qui accepte, choix automatique | Route directe signalée par EOS, aller-retour de 64 Kio vérifié |
| Relais forcé | Route relayée signalée par EOS, même aller-retour vérifié |
| Windows vierge | Le chargement de la DLL EOS requiert aussi les bibliothèques Visual C++ x64. Prévoir la gestion de cette dépendance avant diffusion |

## Vérifications dans ALBW

Avec le protocole 20, deux instances du jeu et deux identités EOS ont partagé une aventure sur un seul accès Internet. Le second client EOS fonctionnait dans le bac à sable Windows avec les bibliothèques Visual C++ x64. Une première demande a expiré avant d’atteindre l’hôte. Après une nouvelle tentative, l’hôte a accepté l’invité et les deux joueurs se sont vus en jeu. La sauvegarde à la girouette est arrivée chez l’invité en arrière-plan. Après fermeture du salon, sa copie solo contenait la même sauvegarde.

Avant diffusion publique, tester deux accès Internet indépendants puis trois joueurs réels. Vérifier les chargements, les combats, les achats simultanés et les déconnexions prolongées. Examiner les délais de première connexion, la gestion des collisions de codes et les demandes répétées. Ne pas distribuer les identifiants de développement.

## Pourquoi conserver le réseau local

Le [salon actuel](../crates/zakuro-core/src/room.rs) utilise la diffusion UDP pour découvrir les salons, puis TCP pour la partie, sur le port 24873 par défaut. Le premier message contient le mot de passe sans chiffrement applicatif. **Ne pas publier ce port sur Internet.** Un code qui masque simplement une adresse ne résoudrait ni le chiffrement ni la traversée des box.

Le [client](../crates/zakuro/src/lib.rs) ouvre le serveur et se connecte lui-même en boucle locale. Il demande 16 places au salon générique. ALBW affiche [deux compagnons](../crates/zakuro/src/albw_coop.rs). Un salon Internet accueille trois joueurs, hôte compris.

## Mesures sur la version Windows 0.2.5

Deux puis trois processus isolés sur un même PC, sauvegardes copiées, près de la maison de Lavio. Chaque invité passe par un intermédiaire TCP local qui retarde les données dans les deux sens. Aucun service externe utilisé. Le délai indiqué est ajouté entre l’hôte et un invité. Entre deux invités, le message transite par l’hôte.

La variable `FRESC_COOP_SEND_HZ=30` force le mode réseau de tous les clients. La commande de diagnostic `probe` a confirmé `effective_60hz=false`. Pour chaque palier, attendre une seconde, déplacer l’hôte pendant 35 images, et interroger dès le début du déplacement 25 fois chaque client sur environ 5 à 6 secondes. Le débit est celui des données applicatives transférées, hors en-têtes réseau.

| Aller-retour ajouté par invité | Envoi hôte, 2 joueurs | Envoi hôte total, 3 joueurs | Relevés avec tous les compagnons signalés visibles, 2 puis 3 joueurs |
|---|---:|---:|---:|
| 0 ms | 75,1 kbit/s | 337,6 kbit/s | 50/50 et 75/75 |
| 40 ms | 95,1 kbit/s | 342,5 kbit/s | 50/50 et 75/75 |
| 80 ms | 97,8 kbit/s | 340,1 kbit/s | 50/50 et 75/75 |
| 150 ms | 101,4 kbit/s | 340,4 kbit/s | 50/50 et 75/75 |

Lors de l’essai à trois, le plus gros message observé faisait 456 octets, hors préfixe de longueur. La limite du lecteur TCP reste de 64 Kio. Tester séparément les rafales de progression et les combats chargés. Le débit ci-dessus ne constitue pas un minimum recommandé.

**Portée des mesures.** Le champ `drawn` indique que le client signale le compagnon comme dessiné. Il ne valide ni la fluidité à l’écran, ni la précision des coups, ni l’intégrité de l’inventaire. Ce test ne simule ni pertes, ni changements de route, ni NAT. Il porte sur la version stable, avant les correctifs de progression en cours. Les mesures de ce tableau concernent seulement le LAN.
