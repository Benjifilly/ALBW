# Crédits des images et des polices

## Titre ALBW

`Cinzel-ExtraBold.ttf` est une instance statique de [Cinzel](https://github.com/google/fonts/tree/main/ofl/cinzel) de graisse 800. La licence SIL Open Font License 1.1 est incluse dans `Cinzel-OFL.txt`.

## Fond de l'écran titre

`fresc_backdrop.jpg` vient d'un tableau du domaine public, publié par la National Gallery of Art (Washington) dans sa collection Open Access. Le musée le met à disposition sans restriction : *« This object's media is free and in the public domain »*.

| Fichier | Œuvre | Source |
|---|---|---|
| `fresc_backdrop.jpg` | Thomas Cole, *The Departure*, 1837, huile sur toile, 100,3 × 161,6 cm. National Gallery of Art, Corcoran Collection (don de William Wilson Corcoran), 2014.79.13 | [nga.gov/artworks/166439-departure](https://www.nga.gov/artworks/166439-departure) |

L'original, réduit à 2 600 px, est dans `packaging/brand/sources`. `packaging/brand/fresc_brand.py` en tire le fond : recadrage, étalonnage et vignettage.

## Accueil et vestiaire

Le blason ailé, les boutons en bois et les pictogrammes sont des dessins originaux de `packaging/brand/sources/royal.svg`. Pour régénérer `royal.png`, rendre le SVG sur fond transparent à sa taille intrinsèque de 1 024 × 1 792 pixels, sans marge.

Les icônes de tuniques, de cottes et de fioles sont dessinées sur une grille de 20 × 20 pixels dans `crates/zakuro/src/theme/inventory.rs`. Elles utilisent les couleurs de `albw_dye::swatch`.

## Icône de la fenêtre

L’icône de la fenêtre et celle de l’exécutable reprennent l'icône du jeu lui-même, telle qu'elle est dans la copie du joueur (le fichier `icon` de son ExeFS, 48 × 48). ALBW la lit au lancement et la garde dans `user/fresc.ico`, que la compilation suivante met dans l'exécutable. Aucune image du jeu n'est dans ce dépôt.
