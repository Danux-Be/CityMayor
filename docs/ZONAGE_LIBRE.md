# Zonage libre, parcelles et bâtiments procéduraux

Étude du 2026-12-14. Trois choses vont ensemble : tracer une zone à la forme
que l'on veut, la laisser se découper en parcelles de tailles variées, et
générer des bâtiments qui épousent ces parcelles. Ce document dit ce que le
code fait aujourd'hui, ce que l'on change, et dans quel ordre.

Choix déjà faits : tracé au **polygone** (clic par clic) et au **pinceau** ;
découpage **automatique** en parcelles ; le zonage et les parcelles d'abord,
les bâtiments procéduraux ensuite.

## Ce que fait le jeu aujourd'hui

| Étape | Code | Limite |
|---|---|---|
| Zoner | `Command::ZoneRect`, un rectangle de tuiles de 8 m | Escaliers le long des rues en biais ou courbes |
| Parcelles | `LotLayer::build_with` : façades de 8 m sur 8 m, un rang, le long des routes | Toutes pareilles ; ignorent la forme zonée |
| Pousser | `World::grow` : une tuile zonée, avec parcelle et route ouverte, reçoit un bâtiment | Un bâtiment par tuile |
| Dessiner | `urban::site_for` réunit des parcelles voisines, puis cherche un modèle du catalogue à leur taille | Étirement borné, sinon modèle de secours |

Deux propriétés sont à garder :

- **Tout passe par « bâtiment → tuile → parcelle → route »** : courant, eau,
  déchets, santé, trafic, piétons, flammes, terrassement. Une parcelle garde
  donc une **tuile porteuse** unique, celle de son centre, et ces systèmes ne
  changent pas.
- **Une sauvegarde est un scénario et un journal de commandes** rejoué à
  l'identique. Les calculs restent en entiers ou en `Fixed`, et le nouveau
  comportement n'existe qu'à partir des **règles 26**. Le lot Z1 fait
  exception : il n'ajoute qu'une commande, que les anciennes parties ne
  contiennent pas, et sert donc aussi dans les villes existantes.

## Le zonage libre

### Un masque fin plutôt que des polygones

Garder les polygones obligerait à calculer des unions et des différences de
polygones (repeindre, effacer, chevaucher), fragiles en virgule fixe. On garde
plutôt un **masque de cellules de 2 m** (16 par tuile) :

- réunir, remplacer et effacer reviennent à écrire des cellules ;
- le résultat ne dépend que de l'ordre des commandes ;
- 2 m est plus fin qu'un trottoir : l'escalier ne se voit plus, et le contour
  affiché est lissé ;
- une tuile uniforme, le cas presque partout, reste une seule valeur ; seules
  les tuiles que traverse un bord gardent leurs 16 cellules.

La tuile de 8 m reste la maille de la valeur foncière, de la pollution et de
la desserte. Sa zone se **déduit** du masque (zone majoritaire, si elle couvre
au moins un quart de la tuile).

### Le geste

| Geste | Effet |
|---|---|
| Polygone | Un clic par sommet ; clic sur le premier sommet (ou double-clic) pour fermer |
| Pinceau | Bouton maintenu, trois rayons |
| Clic droit, Échap | Retire le dernier sommet ; sans tracé en cours, repose l'outil |
| Zone « non zonée » | Les mêmes gestes effacent |

Les sommets s'accrochent au bord des trottoirs. Le
fantôme montre la forme avant de valider. Le geste s'annule (Ctrl+Z).

Une seule commande porte les deux gestes :
`Command::ZoneShape { shape, zone }`, où `shape` est un polygone ou un trait
de pinceau. Le nombre de points est borné, comme pour le terrassement.
`ZoneRect` reste pour les anciennes parties et les scénarios.

**Une rue attenante est obligatoire** :

- une zone tracée à moins de 12 m d'un trottoir est prolongée jusqu'à lui ;
- une zone qui ne touche aucune rue est refusée (une autoroute ne compte pas) ;
- on peut agrandir vers le fond une zone du même type qui touche déjà la rue ;
- dézoner reste possible partout.

Refus aussi : hors du territoire, polygone qui se recoupe ou de moins de
3 sommets.
Les tuiles sous un bâtiment ou un service ne changent pas. Une zone peut
enjamber une rue : ce sont les parcelles qui l'évitent.

## Les parcelles

*(Lot Z2, règles 26 : `LotLayer::subdivide`.)* Elles partent **des rues**, car
un bâtiment sans accès ne sert à rien :

1. **Couper le rang de façade** de chaque côté de chaque rue en cases
   d'environ 8 m, réunies par 1 à 4 selon un motif tiré d'une graine (rue,
   côté, suite de six cases). Une case seule reste à chaque carrefour, pour
   les bâtiments d'angle. Dans une courbe, la plus grande parcelle qui tient.
2. **Faire pousser les fonds** : toutes les parcelles s'allongent ensemble,
   2 m à la fois, jusqu'à une voisine, une rue, un rail, un service, le bord de
   la zone ou 24 m. Deux rues dos à dos se partagent ainsi l'îlot.

| Zone | Façade | Profondeur |
|---|---|---|
| Résidentielle, commerciale | 1 à 4 cases (8 à 32 m) | 8 à 32 m |
| Industrielle | presque toujours 2 à 4 cases | 8 à 32 m |

Le cœur d'un grand îlot reste un jardin : pour y bâtir, on y trace une rue.
Une parcelle peut dépasser le bord de la zone de 1,5 m, la tolérance du calcul.

### Ce qui est bâti ne bouge plus

- une parcelle **bâtie est figée** : elle est reprise telle quelle, et le
  découpage se fait autour ;
- si sa route est coupée en deux par un carrefour, elle se rattache au
  tronçon qui passe devant sa façade ;
- si sa route disparaît, elle perd sa desserte ;
- une rue neuve au fond du jardin raccourcit la parcelle ; en travers de la
  façade, elle démolit le bâtiment.

Tout est recalculé à chaque route ou zonage, et non la seule zone touchée :
la pose d'une rue sur la démo reste à ~165 ms au pire (200 ms en #82).

Démolir vise la parcelle entière : toucher un coin du jardin suffit, et le
fantôme montre ce qui tombera.

### Capacité

La capacité d'un bâtiment suit son nombre de **cases de façade** : trois cases
logent autant que trois petits bâtiments, soit la même population par mètre de
rue qu'avant.

### Équilibre (lot Z3)

La démo, une fois remplie (12 000 ticks), avec les règles de la 0.0.7 puis
avec les parcelles variables :

| | Règles 25 (0.0.7) | Règles 26 | Écart |
|---|---|---|---|
| Bâtiments | 1 357 | 916 | −32 % |
| Habitants | 30 379 | 30 756 | +1 % |
| Emplois | 8 800 | 8 844 | +1 % |
| Impôts (par mois) | 295 832 $ | 299 112 $ | +1 % |
| Tuiles polluées (air > 30 %) | 3 392 | 3 392 | 0 % |
| Bruit moyen sur les logements | 5,1 % | 4,9 % | stable |
| Risque total d'incendie | 16 904 | 13 876 | −18 % |

Aucun réglage n'a été changé. La ville se remplit un peu plus vite (+21 %
d'habitants à 3 000 ticks), puis rejoint le même palier. Il y a moins de
départs de feu, mais chacun touche un bâtiment plus grand.
`wider_parcels_keep_the_city_balanced` surveille population, emplois et impôts
à 5 % près.

## Les bâtiments procéduraux

Le bâtiment se déduit de la parcelle, de la zone, de la capacité, de la
richesse et d'une graine tirée de la tuile : rien à sauvegarder.

1. **Volumes** : barre, L, U, cour, socle avec tour, retraits d'étages.
2. **Toits** : deux pans, croupe, mansarde, ou plat avec édicules.
3. **Façades** : étages puis travées ; chaque travée reçoit une pièce
   (fenêtre, balcon, vitrine, porte) d'un **kit modélisé dans Blender**.
4. **Styles** de quartier, selon la zone, la richesse et le lieu.

Le chantier et la version lointaine viennent de la même recette : les étages
montent un par un, et au loin il ne reste que les volumes. Les modèles du
catalogue restent utilisés quand ils tiennent sur la parcelle.

### Ce que fait B1 (`crates/render/src/massing.rs`)

- **Style européen mitoyen** : façade au trottoir, pignons aveugles contre les
  voisins (avec fenêtres quand le terrain d'à côté est libre), cour ou jardin
  derrière.
- **Sept formes**, selon la largeur et la profondeur : barre, L, T, U, cour
  fermée, socle avec tour (bureaux), barre isolée dans son jardin. Les ailes
  sont plus basses que le corps sur rue.
- **Toits** : deux pans en tuile ou en ardoise, mansarde à lucarnes, un pan sur
  les ailes, toit plat avec attique, édicule, climatiseurs et panneaux.
- **Fenêtres entières** : la texture s'ajuste à un nombre entier de travées.
- **Au catalogue** : pavillons, petits commerces, usines, angles de rue, et un
  immeuble sur cinq là où un modèle tient.

`CITYMAYOR_TOUR=1 CITYMAYOR_CORNERS=1 CITYMAYOR_SHAPES=1` photographie deux
immeubles par forme, côté rue et côté cour.

### Ce que fait B2 (`kit.rs`, `yard.rs`, `tools/blender/make_facade_kit.py`)

- **Kit Blender** (`kit.glb`, 38 pièces, de près seulement) : appui, linteau,
  encadrement de pierre, balconnet et balcon filant de fer, balcons de béton
  et vitré, bow-window, marquises, escalier de secours, porte de garage ;
  porche, perron, garages, arbustes, massifs, bac, abri, banc, buis.
- **Fenêtres creusées** : le mur s'arrête au bord de chaque fenêtre peinte
  (ouvertures mesurées sur les textures), la vitre recule de 20 cm, les
  tableaux prennent la matière du mur. Toujours sur la façade sur rue ; sur
  les cours, les ailes et les pignons percés tant que l'immeuble reste léger.
  Les modèles du catalogue et des angles sont creusés à l'export
  (`make_catalog.py`, `OPENINGS`) : deux passes, la première à plat pour
  peser le modèle, la seconde creuse au plus 1 400 sommets, la rue d'abord,
  sans dépasser 4 900. Au loin, les murs restent plats.
- **Façades** habillées selon leur texture : linteaux sur la brique, appuis
  sur l'enduit, encadrements et balcons de fer sur la pierre de taille, balcon
  filant à l'étage noble, bow-windows, escaliers de secours à l'arrière des
  immeubles de brique modestes, marquises des boutiques.
- **Reculs** : rien n'avance de plus d'un demi-mètre sur le trottoir. Les
  balcons profonds et les marquises reculent la façade (pelouse ou parvis) ;
  les maisons de ville ont souvent un jardinet (porche, buis, massifs, porte
  de garage et son entrée).
- **Jardins** : cours et jardins d'immeubles (arbustes, massifs, abri, banc,
  bacs), jardins des maisons du catalogue (arbustes, massifs, garage et allée)
  dans les cases que le modèle laisse libres.
- **Budget** : la façade prend le plus riche de quatre niveaux de détail qui
  tient sous ~2 600 sommets ; un immeuble reste sous 6 000.

Captures : `CITYMAYOR_SHAPES` ajoute des vues `detail-bow`, `detail-pierre`,
`detail-secours` et `jardin-N`. `CITYMAYOR_WINDOW_AT=x,y` place la fenêtre (sous
X11 : `env -u WAYLAND_DISPLAY`).

### Ce que fait B3a : quartiers (`massing::District`)

- **Quartiers** d'environ 240 m aux contours irréguliers (cellules de
  Voronoï, graine par carré), stables : rien à sauvegarder.
- **Quatre caractères** :

  | Caractère | Part | Façades | Toits | Plus fréquent |
  |---|---|---|---|---|
  | Faubourg de brique | 30 % | brique, brique claire | tuiles, parfois ardoise | escaliers de secours, lofts |
  | Pierre de taille | 20 % | pierre, enduit, hôtel | ardoise, mansardes (90 %) | balcons de fer |
  | Enduits clairs | 30 % | enduit, hôtel, villa | tuiles | jardinets, bow-windows |
  | Moderne | 20 % | béton, préfabriqué | plats | balcons, retraits |

- La richesse choisit dans la palette du quartier, la rue garde sa façade ;
  près d'un immeuble sur trois s'en écarte, et un toit sur huit change de
  matériau, pour que le quartier ne soit pas uniforme.
- Les bureaux suivent aussi : lofts de brique au faubourg, pierre et verre au
  centre ancien, murs-rideaux dans le moderne.

Captures : `CITYMAYOR_DISTRICTS=1` (avec `CITYMAYOR_TOUR=1`) photographie
chaque caractère, de haut (`quartier-<nom>-haut`) et depuis la rue.

### Ce que fait B3b : chantiers (`Massing::push_site`)

- **Fondations** : une dalle sous chaque bloc posé au sol (corps, ailes, fond
  de cour), coulée depuis le fond, coffrage autour.
- **Gros œuvre** : chaque bloc monte jusqu'à sa propre hauteur (les ailes
  s'arrêtent plus bas, la tour part du socle) : murs de brique ou de béton,
  dalles d'étage, poteaux, échafaudages par bloc.
- **Finitions** : l'immeuble nu sur la terre du chantier, sans balcons,
  marquises ni jardins ; habillé à mi-parcours ; les échafaudages tombent aux
  trois quarts.

Captures : `CITYMAYOR_SITES=1` (avec `CITYMAYOR_TOUR=1`) photographie un
chantier procédural par stade et fige la simulation pendant la visite.
`CITYMAYOR_VIEWS` accepte un préfixe (`site*`).

### Ce que fait B3c : montée de niveau (règles 27, `World::step_levels`)

- **Quand** : un bâtiment livré (ou surélevé) depuis deux jours de jeu monte
  d'un niveau, trois au plus, si la ville demande son type, s'il a le courant
  et l'eau, s'il est plein (logements : neuf sur dix), et si son terrain vaut
  au moins 0,45 (niveau 2) puis 0,60 (niveau 3).
- **Combien** : sa densité vise 1,3 puis 1,6 fois celle d'un bâtiment neuf
  sur le même terrain, sans changer de nature (`density_ceiling`) : une
  maison reste une maison (deux niveaux au plus), une maison de ville reste
  mitoyenne, un immeuble monte jusqu'à dix étages, des bureaux jusqu'à
  douze. Les zones d'approche des aéroports plafonnent toujours.
- **Travaux** : la moitié d'un chantier neuf pour les places ajoutées ; les
  occupants restent, le bâtiment compte déjà sa nouvelle capacité. On voit
  l'immeuble à sa nouvelle hauteur sous des échafaudages, sans palissade ni
  terre retournée. La fiche affiche le niveau et « Raising works ».
- **Coût** : huit emplacements examinés par tick, à tour de rôle.
- Les sauvegardes des règles 26 et avant se rejouent sans montée de niveau.

Démo, mêmes commandes :

| | Montées | Niveaux 1 / 2 / 3 | Habitants | Emplois |
|---|---|---|---|---|
| Règles 26, 24 000 ticks | 0 | 916 / 0 / 0 | 30 845 | 8 844 |
| Règles 27, 24 000 ticks | 543 | 373 / 543 / 0 | 33 254 (+8 %) | 9 202 (+4 %) |
| Règles 27, 60 000 ticks | 649 | 328 / 527 / 61 | 33 137 | 9 648 |

`the_city_rises_level_by_level` le vérifie. Captures : `CITYMAYOR_TICKS=20000
CITYMAYOR_SITES=1` ajoute une vue `site-surelevation`.

### Ce que fait B4a : le catalogue suit les quartiers

- Chaque modèle du catalogue et des angles reçoit le caractère de ses
  matériaux (`Design::style`), d'après leur surface (les toits comptent
  moitié) : brique, pierre, enduit ou moderne, s'il dépasse la moitié.
- `design_for` prend trois fois sur quatre un modèle au caractère du
  quartier, à défaut un modèle sans caractère net.
- Un immeuble ne garde un modèle du catalogue (un sur cinq) que s'il
  s'accorde au quartier ; sinon il est procédural, au style du quartier.
  Maisons, petits commerces et usines restent au catalogue.
- Démo : 49 modèles du catalogue au caractère de leur quartier pour 10
  d'un autre (49 pour 58 avant).

### Ce que fait B4b : la pose d'une route ne fige plus l'image

Mesuré sur la démo (version optimisée, `CITYMAYOR_ROADTEST=1`, qui écrit
aussi le détail de chaque passage de plus de 20 ms) :

| | Avant | Après |
|---|---|---|
| Image la plus longue à la pose d'une route | 171 ms | 60 ms |
| Tick de simulation qui pose la route | 63 ms | 43 ms |
| Rubans de la voirie (`scene::roads`) | 23 ms | 2 ms |
| Voies et chaussée | 46 ms | 15 à 24 ms |
| Solides de la caméra (routes) | 31 ms | 17 ms |
| Premier chargement de la ville | 961 ms | 526 ms |

- Rubans : une autoroute ne cherche plus ses passages au-dessus que dans
  les rubans dont l'emprise touche son tronçon (avant : tous).
- Sol terrassé : les îlots des carrefours sont rangés par cellule, la
  hauteur aux coins de tuile est gardée en mémoire le temps d'une
  construction, sans table allouée à chaque appel.
- Grilles à clés entières (solides de la caméra, terrassement) : hachage
  rapide (`rustc-hash`).
- Simulation, au bit près (les journaux se rejouent à l'identique) :
  - racine entière par une estimation flottante corrigée ;
  - divisions en 64 bits quand les valeurs y tiennent ;
  - le test d'emprise des parcelles compare des carrés, sans racine.
  
  Des tests vérifient que chaque raccourci donne le même résultat que le
  calcul d'origine.
- Reste : le redécoupage complet des parcelles à chaque route (environ
  20 ms). Le rendre local à la route posée est une piste pour plus tard.

## Lots

| Lot | Contenu | On valide sur |
|---|---|---|
| Z1 | Masque de 2 m, `ZoneShape`, polygone et pinceau, affichage | Une zone tracée le long d'une rue courbe |
| Z2 | Parcelles variables, parcelles bâties figées, capacité par case | Un îlot en biais ; une rue ajoutée dans un quartier bâti |
| Z3 | Équilibrage, scénarios convertis | Population et budget de la démo comparés à la 0.0.7 |
| B1 (fait) | Volumes et toits procéduraux | Captures de quartiers |
| B2 (fait) | Façades, fenêtres creusées, jardins et kit Blender | Captures de près |
| B3a (fait) | Styles de quartier | Captures de quartiers |
| B3b (fait) | Chantiers des immeubles procéduraux | Un immeuble qui monte |
| B3c (fait) | Montée de niveau (règles 27) | Une ville qui grandit |
| B4a (fait) | Mélange avec le catalogue | Captures de quartiers |
| B4b (fait) | Performances | Images par seconde, pose d'une route |

Entre Z2 et B1, les nouvelles parcelles portent les modèles actuels quand ils
tiennent, sinon le générateur de secours. Le jeu reste jouable à chaque lot,
mais son allure sera provisoire : mieux vaut ne publier de version qu'après B1.

## Ce que font les autres : City Masterplan

Regardé le 2026-12-14. Le jeu n'est pas sorti (« Coming soon » sur Steam) :
ce sont des annonces et des captures, pas des faits vérifiés en jeu.

- **Zonage non carré** annoncé pour la plupart des zones, encore en réglage
  (FAQ du studio, mai 2026) : même but que le nôtre, remplir les recoins
  qu'une grille laisse vides. Le geste n'est pas décrit.
- **Bibliothèque de modèles et génération procédurale** : le même mélange que
  nos lots B1 à B4.
- Les captures montrent des immeubles mitoyens et profonds (à viser en Z2),
  des cours et des puits de lumière sous des toits plats encombrés (B1), des
  bow-windows, des corniches et des escaliers de secours (B2).

## Risques

| Risque | Réponse |
|---|---|
| Une ancienne sauvegarde se rejoue autrement | Tout derrière les règles 26 ; le test de rejeu tourne sous les deux |
| Bâtiments déplacés ou perdus après une route | Parcelles figées (`built_parcels_never_move`) |
| Le gel à la pose revient | Mesure à chaque lot avec `CITYMAYOR_ROADTEST=1` |
| Économie déréglée | Le lot Z3 compare la démo avant et après |
