# Comment sont faits les bâtiments de Cities: Skylines II

Étude du 2026-12-02, pour guider le catalogue de CityMayor. Sources : noms et
tailles des entrées des archives de l'installation locale (aucun modèle ni
texture extrait ou réutilisé), exemple officiel livré aux moddeurs
(`.ModdingToolchain/ExampleAssets`), journaux de développement de Paradox.
Les formes de CityMayor sont originales.

## Ce que montrent les fichiers

Nommage : `thème_FamilleNN_Lniveau_largeurxprofondeur`. **929 bâtiments zonés**
(variantes de coin comprises) sortent de **26 familles** seulement (dont une
variante de casse isolée), déclinées selon :

- le thème (européen, nord-américain, ou commun) ;
- le niveau : des modèles pour **L1, L3 et L5** (les niveaux 2 et 4 n'en ont pas ;
  Paradox dit que l'aspect change « un niveau sur deux ») ;
- la taille de parcelle.

| Famille | Largeur (cases) | Profondeur | Modèles |
|---|---|---|---|
| Rangs (`ResidentialMediumRow`) | 1 | 2–4 | 20 |
| Maisons (`ResidentialLow`) | 2–4 | 2–4 | 60 |
| Maisons de bord d'eau | 2–4 | 2–4 | 59 |
| Immeubles moyens | 2–5 | 2–5 | 42 |
| Tours d'habitation | 2–6 | 2–6 | 66 |
| Loyers modérés | 2–5 | 2–5 | 21 |
| Mixte, puis coins gauche et droit | 2–6 | 2–6 | 66 × 3 |
| Vieille ville, et coins | 1–4 | 2–4 | 42 × 3 |
| Devantures (`MixedStorefront`) | 1–6 | 1 | 36 |
| Commerce bas / dense | 2–5 / 2–6 | 2–5 / 2–6 | 42 / 54 |
| Stations-service, hôtels, motels | 2–6 | 2–5 | 18 chacun |
| Bureaux bas / denses | 2–5 / 2–6 | 2–5 / 2–6 | 21 / 33 |
| Manufactures / leurs entrepôts | 2–6 | 2–6 | 33 / 21 |
| Stockages (agricole, minerai, pétrole) | 2–6 | 2–6 | 14 chacun |

Trois niveaux de détail : complet, `LOD1`, `LOD2`. Taille médiane des fichiers
de géométrie : 80 ko, 63 ko, 10 ko (rapport médian LOD2 / complet : 0,14).
Des surfaces à part portent le suffixe `Win` (fenêtres).

Exemple officiel (caserne) : 7 745, 4 087 puis 222 triangles ; maillages séparés
pour les vitres (`Gls`) et les fenêtres (`Win`) ; textures de 4096² : couleur,
normale, masque, et **masque de contrôle** pour les variations de couleur.

## Ce que disent les journaux de développement

- Six types résidentiels, deux commerciaux, deux industriels, deux de bureaux.
- Bas niveaux d'aspect moins cher, hauts niveaux plus modernes et plus détaillés.
- Un pack ajoute 24 variantes par thème en ne changeant que les accessoires.
- Fabrication : concept, volumes blancs à l'échelle, puis détail.

Non vérifié : le wiki officiel (protégé contre la lecture automatique). La case
de 8 m n'est confirmée que pour le premier jeu ; c'est celle de CityMayor.

## Ce que CityMayor en reprend

| Principe | Dans CityMayor |
|---|---|
| Peu de familles, beaucoup de déclinaisons | 12 familles, 153 bâtiments (`make_catalog.py`) |
| Coins de rue gauche et droit | 62 bâtiments d'angle (`make_corners.py`) à deux façades, retournés pour l'autre côté ; la parcelle du coin réunit ses voisines des deux rues et va jusqu'aux deux trottoirs (`corners.rs`). Pas d'angle industriel |
| Parcelles de 1 à 6 cases | 1 à 4 cases, parcelles voisines réunies au rendu |
| Trois paliers visuels | trois richesses (0, 1, 2) |
| Masque de couleur | teinte par bâtiment (enduits, bardages) |
| Niveau lointain très léger | de près environ 1 230 sommets, au loin environ 120 |
| Fenêtres à part | vitres repérées par leur rugosité, allumées la nuit |

Non repris : thèmes au choix, profondeurs déclinées, véritable zone
de bureaux (les bureaux naissent dans les zones commerciales de forte valeur).

## Bâtiments de services

Comme dans Cities: Skylines II, le joueur les pose au bord d'une route ; ils ont
une grande parcelle aménagée (cour, stationnement, véhicules, clôture, arbres) et
un pictogramme propre à leur métier. `make_services.py` en modèle 55, de 2 × 2
cases (château d'eau) à 14 × 12 (centrale nucléaire), formes originales. Le nom
`service.<genre>.<largeur>.<profondeur>.<sol>` les relie à `ServiceKind`. Non
repris : agrandissements, bâtiments emblématiques, couverture et capacités.

Sources : [zones et bâtiments](https://www.paradoxinteractive.com/games/cities-skylines-ii/features/zones-signature-buildings),
[pack Beach Properties](https://www.paradoxinteractive.com/games/cities-skylines-ii/news/beach-properties-creating-an-asset-pack).
