# Transports en commun, trains, bateaux et avions

Étude du 2026-12-08 : comment Cities: Skylines II (CS2) fait fonctionner ses
transports, ce que CityMayor a déjà, l'architecture à poser et un
découpage en lots. Demande : bus, tram, métro, train, en surface comme en
sous-sol ; bateaux avec ports et marinas ; petits, moyens et grands
aéroports.

## Ce que disent les sources

Les journaux de développement de 2023 [1][2] et la présentation du jeu [3] décrivent les principes ;
ils ne donnent presque aucun chiffre (capacités, prix, attentes) : les
nôtres seront à nous.

| Sujet | CS2 |
|---|---|
| Ordre de construction | Dépôt → arrêts et gares → voies ou routes → lignes [1] |
| Lignes | Outil de ligne qui relie des arrêts ; points de passage pour les bus ; plusieurs lignes partagent un arrêt ; nom, couleur, activation [1] |
| Réglages d'une ligne | Prix du billet, nombre de véhicules, heures de service (jour, nuit, les deux) ; longueur, arrêts, passagers, taux d'occupation [1][2] |
| Vue d'ensemble | Panneau des lignes par mode ; vue d'information : lignes sur la carte, passagers et touristes par mois et par mode, fret en tonnes [1] |
| Bus | Débloqués par palier ; dépôt ; abribus ou poteau sur la route ; bus thermiques ou électriques (amélioration du dépôt) ; lignes interurbaines [1] |
| Taxi | Sans ligne ; dépôt ; station de taxis, puis centrale qui permet la prise en charge partout ; petite capacité [1] |
| Tram | Dépôt ; rails posés sur une route existante (outil de remplacement) ou voie à part ; voie simple ou double ; ponts, viaducs, tranchées, tunnels ; cher mais silencieux et sans pollution [1] |
| Métro | Atelier ; voies réservées, souterraines, au sol ou surélevées ; entrée de station compacte entre les bâtiments [1] |
| Train | Dépôt (voyageurs et fret) ; raccordé au réseau ferré de la carte ; gares à voies intégrées qui créent les aiguillages ; quais en plus ; correspondances [1] |
| Bateau | Port de voyageurs et port de fret reliés aux voies maritimes (outil dédié) ; lignes vers l'extérieur ou entre ports ; il faut de l'eau libre jusqu'au bord de la carte [1] |
| Avion | Aéroport de voyageurs, terminal de fret en amélioration ; lignes aériennes directes vers l'extérieur ; zones d'approche qui limitent la hauteur des bâtiments ; l'aéroport international a « la taille d'une petite ville » [1] |
| Choix du mode | Temps, confort et argent ; le prix du billet compte ; plus de véhicules, moins d'attente [1][2] |
| Fret | Gare de fret, port (« 1 000 tonnes » par navire), avion (rapide, petite capacité) ; les camions distribuent depuis les terminaux [1] |
| Déblocage | Bus et taxis par paliers ; le reste dans l'arbre « Transports » avec des points de développement [1] |

Non trouvé : passages à niveau, liaisons train–métro, tailles d'aéroports
autres qu'international, pistes, marinas (CS2 n'en a pas ; c'est une
demande à nous).

## Ce que CityMayor a déjà

- **Trajets domicile-travail** (`sim-core/src/traffic.rs`) : A*
  déterministe, marche ou voiture selon le temps de marche (règles 3),
  charge des routes, vue Trafic et vue Piétons.
- **Véhicules visibles** (`render/src/vehicles.rs`) : voitures, bus,
  véhicules de service sur les voies, feux, stops, priorités, aucun
  chevauchement ; véhicules longs (bus scolaire, 11 m) gérés depuis le
  lot 10. Le modèle `bus.glb` existe et ne roule pas encore.
- **Piétons** (`render/src/pedestrians.rs`) : trottoirs, traversées, feux
  piétons, trajets vers l'école.
- **Routes** : ponts et tunnels qui suivent le relief (`render/src/roads.rs`,
  `Structure`), mais aucun croisement à deux niveaux : une route en croise
  une autre à niveau, l'autoroute ne croise rien.
- **Services** posables sans effet de transport : dépôt et gare de bus,
  dépôt de taxis, dépôt de tram, station de métro, gare ferroviaire,
  parkings. Ils sont déjà dans l'arbre (lot 12).
- **Eau** : fleuve, affluents, lacs, mer sur les cartes côtières ;
  barrages. **Carte** de 8 × 8 km en parcelles à acheter, autoroute
  d'entrée au bord ouest.
- **Paliers et arbre** (lots 11 et 12), **budget** mensuel détaillé.
- Pas de marchandises : l'industrie donne des emplois, pas de biens à
  transporter.

## Architecture proposée

### Réseaux

- **Route** (existant) : bus, taxis, et trams sur les routes à rails.
- **Voies ferrées** (`sim-core/src/rail.rs`, nouveau) : un graphe à part,
  sur le modèle de `RoadNetwork` (nœuds, segments en courbes de Bézier,
  aiguillages aux nœuds), avec un **genre** (tram, métro, train) et un
  **niveau** par segment :
  - **surface** : suit le relief, ponts et tranchées comme les routes ;
  - **surélevé** : viaduc sur piles, hauteur fixe au-dessus du sol ;
  - **souterrain** : profondeur fixe, n'occupe aucune tuile en surface
    (ni bâtiment, ni zonage) ; seules les entrées de station en prennent.
  Deux segments ne se croisent que s'ils sont à des niveaux différents, ou
  par un vrai nœud (aiguillage) s'ils sont du même genre et du même
  niveau. Un rail de surface qui croise une route crée un **passage à
  niveau** (barrières, priorité au train) ; une rampe relie la surface au
  souterrain ou au viaduc.
- **Voies d'eau** : pas de graphe à tracer ; une recherche de chemin sur les
  tuiles d'eau assez profondes, des quais aux bords de la carte.
- **Air** : pas de réseau ; des couloirs d'approche dans l'axe des pistes.

### Lignes et voyageurs

- `sim-core/src/transit.rs` : une **ligne** = un mode, une liste d'arrêts,
  un nombre de véhicules, une couleur, un prix ; son tracé est calculé sur
  son réseau (A*), sa fréquence découle de sa longueur et de ses
  véhicules.
- **Choix du mode** : à chaque trajet domicile-travail, on compare la
  voiture (temps de route), la marche, et le transport (marche jusqu'à
  l'arrêt + attente moitié de l'intervalle + trajet + correspondances +
  marche finale, plus le prix ramené en temps). Tout en entiers, à
  l'échelle du bâtiment comme aujourd'hui. Les voyageurs chargent les
  lignes ; une ligne pleine renvoie des gens vers la voiture.
- **Budget** : billets en recette, entretien des dépôts, des voies et des
  véhicules en dépense.
- **Interface** : outil de ligne (cliquer les arrêts), panneau des lignes,
  fiche de ligne, vue d'information Transports, couleurs de lignes sur la
  carte.

### Sous-sol et hauteur dans le rendu

- **Vue souterraine** : quand un outil de métro est en main, le sol et les
  bâtiments s'estompent et les tunnels et stations apparaissent (comme
  dans CS2). Les tunnels ne se dessinent pas en surface en temps normal ;
  les rames de métro roulent sous terre et ne se voient qu'en vue
  souterraine ou sur les parties au sol et surélevées.
- **Viaducs** : piles en béton, tablier, caténaires pour tram et train.
- Les passages à niveau ont leurs barrières et leurs feux, que les
  véhicules routiers respectent (comme les feux actuels).

### Ce qu'il faudra modéliser dans Blender

| Lot | Modèles |
|---|---|
| Bus | Abribus et poteau d'arrêt ; bus articulé |
| Tram | Rame de tram (2 ou 3 caisses articulées) ; arrêt de tram ; rails dans la chaussée ; caténaire |
| Train | Locomotive, voitures voyageurs, rame régionale ; quai ; traverses et ballast ; passage à niveau ; caténaire |
| Métro | Rame de métro ; entrée de station ; station souterraine (quais) ; viaduc et pile ; portail de tunnel |
| Eau | Ferry, bateau de croisière, cargo ; port de voyageurs, embarcadère ; marina (pontons, voiliers, bateaux à moteur) |
| Air | Petit avion à hélice, avion régional, long-courrier ; aérodrome (piste en herbe, hangar), aéroport régional (terminal, tour, piste), aéroport international (terminaux, passerelles, deux pistes) |
| Fret | Wagon porte-conteneurs, conteneurs, grue de quai, terminal de fret |

Les modèles existants (dépôts, gares, station de métro) servent de
bâtiments ; ceux du tableau sont à faire.

## Découpage en lots

Chaque lot a ses propres règles (les parties d'avant se rejouent sans
changement), ses tests, ses textes anglais et sa vérification visuelle.

| Lot | Contenu |
|---|---|
| T1 | **Bus** : arrêts sur les rues, outil de ligne, dépôt (véhicules), lignes et fréquences, choix du mode voiture / marche / bus, voyageurs aux arrêts, bus visibles qui s'arrêtent, billets et entretien au budget, panneau des lignes, vue Transports |
| T2 | **Taxis et cars** : taxis depuis le dépôt (stations, puis prise en charge partout), lignes de car vers l'extérieur par l'autoroute, gare routière, voyageurs entrants |
| T3 | **Tram** : routes à rails (rue, avenue, boulevard), voies de tram à part (surface, pont, viaduc), arrêts, dépôt, rames articulées, caténaires |
| T4 | **Rail** : voies ferrées (surface, ponts, tranchées, tunnels, viaducs), aiguillages, passages à niveau, raccordement au bord de la carte, gares, trains de voyageurs, trains de l'extérieur |
| T5 | **Métro** : réseau souterrain et surélevé, rampes, vue souterraine, stations souterraines et leurs entrées, rames, correspondances avec train et tram |
| T6 | **Eau** : voies d'eau vers le bord de la carte, port de voyageurs et embarcadères (ferries en ville et vers l'extérieur), marinas (bateaux de plaisance, tourisme, valeur foncière) |
| T7 | **Air** : aérodrome, aéroport régional et international (pistes orientées, zones d'approche qui limitent la hauteur, bruit), lignes aériennes vers l'extérieur, avions qui roulent, décollent et atterrissent |
| T8 | **Fret** : gare de fret, port de conteneurs, terminal de fret aérien ; demande des marchandises par l'industrie et le commerce (petite économie des biens) |

Ordre : chaque lot s'appuie sur le précédent. T1 pose tout le socle
(lignes, arrêts, choix du mode, panneau) ; T3 à T5 ajoutent un réseau de
voies partagé ; T6 et T7 se raccrochent aux lignes et à l'extérieur ; T8
demande l'économie des biens. Les nœuds de l'arbre (dépôt de tram, métro,
gare) existent déjà ; les ports, marinas et aéroports y entreront.

## Points d'attention

- **Coût par tick** : le choix du mode et la charge des lignes se calculent
  par lots de bâtiments, comme les trajets actuels, sans flottants.
- **Déterminisme** : lignes, arrêts et voies passent par des commandes du
  journal ; les véhicules visibles restent un rendu (comme aujourd'hui),
  la simulation ne connaît que des fréquences et des charges.
- **Sous-sol** : une voie souterraine ne bloque rien en surface ; une
  station prend une petite emprise (entrée). Le terrassement au-dessus
  d'un tunnel reste libre.
- **Hauteurs** : les zones d'approche d'un aéroport limiteront les
  bâtiments ; il faudra une hauteur maximale par tuile dans la croissance.
- **Marinas** : pas d'équivalent dans CS2 ; effet proposé : loisirs,
  tourisme et valeur foncière au bord de l'eau, bateaux visibles.

## Sources

1. Colossal Order, « Development Diary #3: Public & Cargo Transportation » (CS2) :
   https://colossalorder.fi/?p=1626 ; même texte sur
   https://www.paradoxinteractive.com/games/cities-skylines-ii/features/public-cargo-transportation
2. Colossal Order, « Development Diary #5: City Services » (CS2) :
   https://colossalorder.fi/?p=1688
3. Paradox, pages de présentation de CS2 :
   https://www.paradoxinteractive.com/games/cities-skylines-ii/features
