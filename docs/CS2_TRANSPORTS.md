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
gare) existent déjà ; les ports et marinas y sont (T6) ; les aéroports
n'y sont pas (T7 : l'arbre était plein), ils viennent par les paliers.

## Lot T1 : bus (fait, règles 15)

Le socle de tous les transports : arrêts, lignes, flotte, choix du mode,
panneau et vue d'information. Code : `sim-core/src/transit.rs` (réseau),
`sim-core/src/traffic.rs` (voyageurs), `render/src/transit.rs` (mobilier,
rubans), `render/src/vehicles.rs` (bus), `render/src/pedestrians.rs`
(voyageurs aux arrêts), `render/src/hud/transit.rs` (panneaux).

- **Arrêts** (`Command::BuildBusStop`, 500 $, 15 $ par mois) : au bord
  d'une rue, à 24 m au plus du clic, du côté cliqué (circulation à droite).
  Refusés sur l'autoroute et les anneaux de rond-point, à moins de 20 m
  d'un carrefour, à moins de 40 m d'un autre arrêt du même côté, sur un
  terrain pas acheté. Un arrêt garde son point et son sens : si la route
  est coupée ou refaite, il se replace sur celle qui passe là, sinon il
  reste orphelin (« hors route ») et ses lignes s'arrêtent. Le démolir
  retire les lignes qui n'auraient plus deux arrêts.
- **Lignes** (`Command::CreateLine`) : une boucle de 2 à 40 arrêts,
  parcourue dans l'ordre puis retour au premier. Le tracé est le plus court
  chemin orienté entre deux arrêts (sens uniques respectés, pas de
  demi-tour) ; un arrêt injoignable met la ligne en défaut avec le tronçon
  fautif. Réglages (`Command::SetLine`) : bus demandés (1 à 30, 3 par
  défaut), billet (0 à 10 $ par pas de 0,50 $, 2 $ par défaut), couleur
  (12 teintes), bus articulés. Suppression : `Command::RemoveLine`.
- **Flotte** : chaque dépôt de bus loge 20 bus, pris par les lignes dans
  l'ordre de création ; sans dépôt, rien ne roule (« no buses »). Un bus
  standard a 70 places, un articulé 110. Un tour de ligne dure le temps de
  route à 50 km/h (6 s de plus par carrefour) et 20 s à chaque arrêt ;
  l'intervalle est ce tour divisé par les bus en service ; la capacité est
  bus × places × tours par heure.
- **Voyageurs** : parmi les actifs qui ne marchent pas, ceux dont les deux
  parcelles sont à moins de 600 m d'un arrêt d'une même ligne comparent
  le bus (marche jusqu'à l'arrêt, demi-intervalle d'attente, trajet, marche
  finale, billet ramené en temps : 1,2 s par centime) à la voiture. La
  part du bus va de 85 % (bus 15 min plus rapide) à 0 (30 min plus lent).
  Une ligne pleine renvoie les suivants dans leur voiture (« refusés »).
  Les voyageurs marchent sur les tronçons de départ et d'arrivée ; les bus
  chargent les routes de leur tracé. Les petits trajets cumulent leurs
  restes d'arrondi pour ne pas tomber tous à zéro.
- **Budget** : billets (voyageurs du mois × prix) et entretien (dépôt
  2 500 $, arrêt 15 $, bus en service 400 $, +40 % pour un articulé) ont
  leurs lignes dans le budget. Alertes : lignes à l'arrêt, lignes pleines.
- **Progression** : le dépôt de bus vient au palier 4 avec la famille
  Transports ; arrêts et lignes s'ouvrent avec lui (`Feature::BusLines`).
  La première ligne rapporte 25 points d'expansion. Les bus articulés sont
  une amélioration de l'arbre (`Upgrade::ArticulatedBuses`, palier 6,
  2 points, `Command::DevelopUpgrade`).
- **Règles 15** : tout ce qui précède. Sous les règles 14, aucune commande
  de transport n'existe (les anciennes parties se rejouent à l'identique :
  testé sur la démo et sur une partie de bus rejouée aux règles 14).
- **Interface** : bouton Transports de la barre d'outils (dès les
  règles 15), avec l'outil d'arrêt (fantôme : côté, coût, raison d'un
  refus), l'outil de ligne (cliquer les arrêts, recliquer le premier pour
  fermer ; tracé et numéros en surimpression) et le panneau des lignes
  (voyageurs, flotte, une ligne par ligne avec sa charge). Un clic sur un
  arrêt ouvre sa fiche (lignes, montées, descentes, entretien) ; un clic
  sur une ligne du panneau ouvre la fiche de ligne (état, longueur, tour,
  bus, fréquence, voyageurs et capacité, refusés, billets du mois,
  entretien) avec ses boutons (bus ±, billet ±, couleur, articulés,
  supprimer). Les rubans colorés des lignes s'affichent avec le menu
  Transports, le panneau, une ligne choisie, un outil de bus ou la vue
  Transports (desserte à pied de 600 m autour des arrêts servis).
- **Rendu** : poteau d'arrêt (rues) et abribus vitré avec banc
  (avenues et boulevards), modélisés dans Blender
  (`tools/blender/make_services.py` : `stop.bus_pole`,
  `stop.bus_shelter`). Les bus de ligne, à la couleur de leur ligne,
  partent répartis le long de la boucle, prennent la voie du bord avant un
  arrêt, s'y arrêtent 12 s et repartent ; les bus en trop rentrent. Des
  voyageurs (jusqu'à 8 par arrêt, selon les montées et l'heure) attendent
  sur le trottoir, face à la rue, certains au téléphone ; quand un bus de
  leur ligne ouvre ses portes, ils marchent jusqu'à la porte avant et
  montent.
- **Démo** : un dépôt sur la rive est, une ligne de 5 arrêts sur l'avenue
  et une rue (abribus et poteau), une de 3 arrêts autour du pâté du
  boulevard ouest.
- Captures : `CITYMAYOR_TRANSIT=1` (tour : poteau, abribus, bus à l'arrêt,
  lignes de haut), `CITYMAYOR_OVERLAY=transit`, `CITYMAYOR_MENU=transport`,
  `CITYMAYOR_PANEL=lines|stop`, `CITYMAYOR_TOOL=bus-stop|bus-line`.
- **Pas encore** : pas de modèle de bus articulé (une ligne articulée
  montre des bus standard ; places et entretien sont bien ceux des
  articulés) ; les voyageurs qui descendent ne sont pas dessinés ; pas de
  lignes de nuit ni d'horaires ; pas de correspondances (un voyageur prend
  une seule ligne) ; pas de voies réservées aux bus. Taxis et cars : T2.

## Lot T2 : taxis et cars (fait, règles 16)

Taxis en ville, cars vers l'extérieur. Code : `sim-core/src/transit.rs`
(stations, flotte, tarif), `sim-core/src/coach.rs` (gares routières,
sorties, voyageurs), `sim-core/src/traffic.rs` (choix du taxi),
`render/src/vehicles.rs` (taxis hélés, cars), `render/src/hud/transit.rs`
(fiches).

- **Flotte de taxis** : chaque dépôt de taxis loge 25 taxis (entretien
  1 500 $ par mois, plus 300 $ par taxi occupé à l'heure de pointe). Le
  tarif est 3 $ de prise en charge plus un prix au km (1,50 $ par défaut,
  0 à 6 $ par pas de 0,25 $, `Command::SetTaxiFare`, réglé depuis la
  fiche du dépôt).
- **Stations** (`Command::BuildTaxiStand`, 300 $, 10 $ par mois) : posées
  comme un arrêt de bus (mêmes règles de place), elles n'acceptent pas les
  lignes (« a taxi stand takes no bus line »). Un actif dont la parcelle de
  départ est à 400 m d'une station la prend (1 min d'attente). Avec
  l'amélioration **centrale de réservation** (`Upgrade::TaxiDispatch`,
  palier 7, 2 points), un taxi vient le chercher partout à 3 km d'un dépôt
  (4 min d'attente).
- **Choix du taxi** : pour qui n'a pas pris le bus, le taxi est comparé à
  la voiture (attente, trajet, course ramenée en temps : 0,3 s par
  centime). La part va de 10 % (taxi 5 min plus rapide) à 0 (30 min plus
  lent) : quelques pour cent des trajets. Chaque course occupe un taxi le
  temps de l'aller, du retour et de 2 min de prise en charge ; la flotte
  pleine renvoie les suivants dans leur voiture (alerte « taxis short »).
  Les taxis chargent les routes. Les courses du mois (pointes du matin et
  du soir) vont au budget.
- **Gares routières** : chaque gare loge 6 cars de 50 places et relie la
  ville à la **sortie** la plus proche (route qui touche le bord de la
  carte ou bout d'autoroute en impasse), par le plus court chemin à
  90 km/h au plus. Réglages (`Command::SetCoaches`, fiche de la gare) :
  départs par heure (0 à 12, 2 par défaut, limités par les cars : aller,
  retour et 15 min de pause) et billet (15 $ par défaut, 0 à 50 $ par pas
  de 2,50 $). Sur 16 h de service, les places par jour bornent les
  voyageurs : 6 ‰ des habitants partent, des **visiteurs** arrivent (3 ‰
  des habitants et 20 ‰ des emplois de commerce), moins si le billet est
  cher. Les visiteurs relèvent la demande commerciale (jusqu'à +12 %).
  Entretien : 3 000 $ par car en service ; billets au budget. Sans sortie,
  la gare est « no exit » (alerte). Les cars chargent les routes de leur
  trajet.
- **Progression** : stations et cars s'ouvrent avec le dépôt de taxis et
  la gare routière (`Feature::TaxiStands`, `Feature::CoachLines`) ; la
  centrale de réservation est un nœud de l'arbre.
- **Règles 16** : tout ce qui précède. Sous les règles 15, ces commandes
  sont refusées, les dépôts de taxis et gares routières ne font rien, et
  les parties de bus se rejouent à l'identique (testé : démo et partie de
  bus aux règles 15).
- **Interface** : outil de station dans le menu Transports (fantôme, coût,
  raison d'un refus) ; le panneau des lignes a une ligne Taxis (courses par
  heure, taxis occupés) et une ligne Cars (voyageurs par jour, gares) ; la
  fiche d'une station donne ses courses, celle du dépôt de taxis la flotte,
  les courses, le tarif (boutons ±) et la prise en charge, celle de la
  gare routière l'état, le trajet vers l'extérieur, les cars, les places,
  les départs, partants et visiteurs, et le billet (boutons ±).
- **Rendu** : station modélisée dans Blender (`stop.taxi_stand` : mât et
  drapeau jaune à pictogramme, lanterne TAXI, banc, corbeille, marquage
  jaune peint sur la chaussée) ; **autocar** de 12,6 m
  (`tools/blender/make_vehicles.py`, caisse surélevée au-dessus des
  soutes). Les taxis sont tirés des trajets : un voyageur qui attend à
  une station monte dans le taxi qui s'y arrête ; les cars partent de la
  gare vers la sortie et en reviennent, au rythme des départs.
- **Démo** : un dépôt de taxis et une gare routière à l'est, deux stations
  (avenue et rue ouest).
- Captures : `CITYMAYOR_TRANSIT=1` (avec `station-taxis`,
  `gare-routiere`), `CITYMAYOR_PANEL=stand|taxis|coaches`,
  `CITYMAYOR_TOOL=taxi-stand`, et `CITYMAYOR_VIEWS=a,b` pour ne prendre que
  certaines vues de la visite.
- **Pas encore** : pas de taxis visibles en maraude sur appel (la
  centrale compte les courses, les taxis dessinés partent des stations) ;
  pas de vraie ligne de car vers une autre ville (les voyageurs sortent et
  reviennent par la sortie) ; les arbres de rue n'évitent pas les arrêts.

## Lot T3 : tram (fait, règles 17)

Rails sur les rues, arrêts de tram, lignes et rames articulées. Code :
`sim-core/src/road.rs` (rails d'un tronçon), `sim-core/src/transit.rs`
(arrêts, lignes, flotte, entretien), `sim-core/src/world.rs` (commandes),
`render/src/roads.rs` (rails et caténaire), `render/src/vehicles.rs`
(rames), `render/src/hud/transit.rs` (fiches).

- **Rails** (`Command::LayTramTracks`, au clic sur une rue) : posés sur une
  rue, une avenue ou un boulevard (pas d'autoroute, de chemin ni d'anneau
  de rond-point), 4 $ par mètre, 300 $ par km et par mois ; un second clic
  les retire (sans remboursement). Les rails sont un attribut du tronçon :
  ils suivent les coupures aux carrefours, et la route garde ses voitures.
- **Arrêts de tram** (`Command::BuildTramStop`, 800 $, 20 $ par mois) :
  mêmes règles de place qu'un arrêt de bus, mais seulement au bord d'une
  rue à rails (« no tram tracks here »).
- **Lignes** : l'outil de ligne garde le genre de son premier arrêt ; une
  ligne de tram ne prend que des arrêts de tram (« mixed stops ») et ne
  roule que sur les rails (sinon « no route between two stops »). Une rame
  porte 200 voyageurs, roule à 60 km/h au plus et perd 3 s par carrefour
  (6 s pour un bus) ; le choix du mode et les voyageurs sont ceux des bus.
- **Dépôts de tram** : 10 rames chacun (4 000 $ par mois, plus 900 $ par
  rame en service), une flotte à part de celle des bus. Sans dépôt, la
  ligne est « no tram available ».
- **Progression** : rails, arrêts et lignes s'ouvrent avec le dépôt de
  tram (palier 4, `Feature::TramLines`).
- **Règles 17** : tout ce qui précède. Sous les règles 16, ces commandes
  sont refusées et les parties se rejouent à l'identique (testé : démo
  aux règles 16, partie de taxis sans tram).
- **Interface** : outils Rails de tram et Arrêt de tram dans le menu
  Transports (fantôme : la rue visée verte à la pose, rouge au retrait ou
  au refus ; coût, entretien, raison d'un refus) ; le panneau des lignes a
  une ligne Trams (rames en service, flotte, km de rails) et compte les
  rames de chaque ligne de tram ; la fiche d'une ligne de tram donne ses
  rames et le véhicule (rame à trois caisses), celle d'un arrêt de tram ses
  lignes et ses montées, celle du dépôt la flotte et les rails.
- **Rendu** : rails sous la voie de bord de chaque sens (socle de béton,
  deux rails d'acier), **caténaire** (mâts des deux côtés tous les 30 m,
  câble transversal, fil de contact à 5,6 m, pendules). **Rame articulée**
  modélisée dans Blender (`tools/blender/make_tram.py` : tête et caisse
  centrale, la queue est la tête retournée ; baies, portes, pantographe,
  bogies, soufflets, trois niveaux de détail) : la caisse centrale et la
  queue sont tirées par leur attelage, comme l'essieu arrière d'une
  voiture ; files et distances comptent la rame entière (26 m). Une rame
  qui attend depuis 8 s à un carrefour encombré s'engage avec la place de
  sa seule tête (sinon les voitures prennent chaque trou avant elle).
  **Arrêt de tram** modélisé (`stop.tram_stop` : abri vitré, mât à
  drapeau vert et pictogramme, distributeur de billets, bande podotactile).
- **Démo** : un dépôt de tram à l'ouest, des rails autour du pâté nord
  (rue ouest, rue à sens unique, avenue, rue du nord), trois arrêts, une
  ligne de trois rames.
- Captures : `CITYMAYOR_TRANSIT=1` (avec `arret-tram-0..3`, `tram`,
  `rails-N`, `rails-pres-N`, `rails-long-N`, `rame-0..3` qui suivent une
  rame), `CITYMAYOR_PANEL=lines`, `CITYMAYOR_TOOL=tram-tracks|tram-stop`.
- **Au passage** : une voiture lente déjà trop près d'un passage pour
  s'arrêter avant les bandes ne cède plus à un piéton encore loin (elle
  s'arrêtait le nez sur la bande) ; le test des priorités ignore, comme
  les conducteurs, un prioritaire arrêté avant le carrefour.
- **Pas encore** : voies de tram à part (surface, pont, viaduc), reportées
  au lot T4 qui pose le graphe des voies ; les rails s'arrêtent au bord
  des carrefours ; sur les rues de 2 m de trottoir, l'abri de tram déborde ;
  la caisse d'une rame est un rectangle droit pour les collisions.

## Lot T4 : rail (fait, règles 18)

Voies ferrées, gares, trains de ville et trains de l'extérieur. Code :
`sim-core/src/rail.rs` (graphe des voies, intercités), `sim-core/src/world.rs`
(commandes, plan de pose, quais des gares), `sim-core/src/transit.rs`
(lignes de train), `render/src/roads/railway.rs` (voies, ouvrages,
caténaire, barrières), `render/src/trains.rs` (trains animés),
`ui/src/tools.rs` (outil Voie ferrée), `render/src/hud/transit.rs` (fiches).

- **Voies** (`Command::BuildRail { from, via, to, elevated }`) : une voie
  double en courbe de Bézier, sur un graphe à part des routes. Un bout
  s'accroche à un bout de voie (12 m), coupe une voie du même niveau qu'il
  touche (aiguillage), ou se pose sur un point neuf, ramené sur le bord de
  la carte s'il en est proche (raccordement à l'extérieur). Au sol :
  60 $ par mètre et 500 $ par km et par mois ; en **viaduc** (9 m) :
  200 $ par mètre et 1 500 $ par km et par mois. Les voies du même niveau
  qui se croisent partagent un nœud ; le relief donne les **ponts** et les
  **tranchées** par le profil en long des routes. Les bâtiments sous la
  voie sont démolis et leurs tuiles dézonées ; un service sur le tracé
  refuse la pose. Les parcelles ne poussent plus sur les voies.
- **Passages à niveau** : une voie au sol qui croise une route (pas une
  autoroute : « viaduct only ») crée un passage à niveau ; la voie descend
  au niveau de la chaussée, les barrières se ferment quand un train est à
  moins de 260 m et les voitures attendent.
- **Aiguillages** : un itinéraire ne tourne pas de plus de 50° d'un tronçon
  à l'autre ; un train ne fait demi-tour qu'en gare.
- **Gares** : la gare pose sa voie à quai (deux voies, 31 m derrière la
  façade, qui dépassent de 14 m de chaque côté pour s'y raccorder) et ses
  quais (`StopKind::Train`) ; démolir la gare retire sa voie. Chaque gare
  apporte 4 trains de ville.
- **Lignes de train** : l'outil de ligne, commencé sur une gare, ne prend
  que des gares ; le train roule sur les voies (100 km/h, 45 s en gare),
  rebrousse chemin aux terminus, porte 400 voyageurs et coûte 3 000 $ par
  mois en service ; billet par défaut 3 $.
- **Trains de l'extérieur** : chaque gare reliée par les voies au bord de
  la carte envoie des intercités (3 rames de 600 places, 120 km/h, de 1 à
  6 départs par heure, billet de 0 à 100 $, 30 $ par défaut, 5 000 $ par
  mois et par rame en service) ; ils emmènent des habitants et amènent des
  visiteurs qui soutiennent le commerce, comme les cars. Sans voie vers le
  bord : « no track to the outside ».
- **Progression** : voies, gares et lignes s'ouvrent avec la gare
  (`Feature::Railways`).
- **Règles 18** : tout ce qui précède. Sous les règles 17, ces commandes
  sont refusées et les parties se rejouent à l'identique (testé : démo aux
  règles 17, partie sans voies).
- **Interface** : outils Voie ferrée et Viaduc dans le menu Transports (un
  clic au départ, un à l'arrivée, puis la voie continue en courbe douce
  dans son axe ; fantôme vert ou rouge, longueur, coût, passages à niveau,
  raison d'un refus) ; la démolition retire une voie au clic (pas la voie
  à quai). Le panneau des lignes a une ligne Trains et une ligne Trains
  intercités ; la fiche de la gare donne les trains, les km de voie, le
  service intercité et ses réglages (départs, billet) ; budget : billets de
  train.
- **Rendu** : ballast, traverses, rails, mâts et fil de contact tous les
  55 m ; viaducs et ponts par les ouvrages des routes ; barrières rouges et
  blanches aux passages à niveau. **Trains** modélisés dans Blender
  (`tools/blender/make_train.py` : motrice, voiture, et la motrice
  carénée bordeaux de l'intercité ; bogies, portes, pantographe) : quatre
  voitures en ville, cinq pour l'intercité, placés d'après l'horaire de la
  simulation (accélération, freinage, arrêts en gare). Les voies de la
  halle de la gare sont alignées sur la voie à quai de la simulation.
- **Démo** : au sud de la ville, une voie d'un bord à l'autre de la carte,
  deux gares, un passage à niveau sur la route du sud, un viaduc de 640 m
  au-dessus de la vallée et du fleuve, une ligne entre les deux gares.
- **Au passage** : moins d'arbres (la forêt est plantée à 48 % de sa
  densité au lieu de 92 %) et plus d'arbres dans les trottoirs ni en
  accotement des terrains desservis ; seuls les terre-pleins des
  boulevards restent plantés (une rue plantée pourra devenir une variante
  de route). Les arbres s'écartent des voies.
- Captures : `CITYMAYOR_RAIL=1` (vues `gare-N`, `gare-quais-N`,
  `passage-niveau-0`, `viaduc`, `voie`, `train-0..2`, `intercite-0..1` qui
  suivent un train), `CITYMAYOR_PANEL=station|train-line`,
  `CITYMAYOR_TOOL=rail|viaduct`.
- **Pas encore** : tunnels creusés par l'outil, voies de tram à part
  (les rails de tram restent sur les rues), signaux et cantons (les trains
  d'une même voie ne s'évitent pas), voies uniques, gares de passage à
  plus de deux voies.

## Lot T5 : métro (fait, règles 19)

Réseau du métro, stations souterraines, rames, vue souterraine. Code :
`sim-core/src/metro.rs` (prix, rames), `sim-core/src/rail.rs` (niveaux de
voie, rampes), `sim-core/src/world.rs` (commandes, plan de pose commun au
train et au métro, quais des stations), `sim-core/src/transit.rs` (lignes
de métro), `render/src/roads/railway.rs` (voies, rampes et tranchées, vue
souterraine), `render/src/trains.rs` (rames animées), `ui/src/tools.rs`
(outil Métro), `render/src/hud/transit.rs` (fiches).

- **Réseau** : un second graphe de voies (`World::metro`), à part du train.
  `Command::BuildMetro { from, via, to, level }` pose une voie double à un
  niveau : **tunnel** (250 $ par mètre, 2 000 $ par km et par mois), **sol**
  (50 $ / m, 400 $ / km / mois) ou **viaduc** (150 $ / m, 1 200 $ / km /
  mois). Un tunnel ne touche à rien en surface : ni bâtiment, ni zonage, ni
  service sur le tracé ; une voie au sol ne croise aucune route (« go under
  it or over it »). `Command::RemoveMetro { at }` retire une voie.
- **Rampes** : un bout de voie s'accroche à un bout de n'importe quel
  niveau ; deux niveaux qui se rejoignent font une rampe. Dans le rendu, la
  voie souterraine suit le relief à 14 m sous le sol et remonte sur 150 m
  (moins sur un tronçon court) : tranchée ouverte entre deux murs de
  soutènement, sol creusé, puis portail et tunnel au-delà de 7,5 m.
- **Stations** : la station de métro pose son quai sous elle, en tunnel,
  dans l'axe de sa rue (100 m) et son arrêt (`StopKind::Metro`) ; on s'y
  raccorde par les bouts ; démolir la station retire son quai. Chaque
  station apporte 3 rames. Le bâtiment de la station sert d'édicule
  (entrée).
- **Lignes de métro** : l'outil de ligne, commencé sur une station, ne
  prend que des stations ; la rame roule à 70 km/h, s'arrête 30 s,
  rebrousse chemin aux terminus, porte 480 voyageurs et coûte 1 500 $ par
  mois en service ; billet de bus par défaut (2 $), recettes avec les
  autres billets.
- **Progression** : voies et lignes s'ouvrent avec la station de métro
  (`Feature::Metro`).
- **Règles 19** : tout ce qui précède. Sous les règles 18, ces commandes
  sont refusées, les stations de métro ne posent pas de quai, et les
  parties se rejouent à l'identique (testé : démo aux règles 18, partie
  avec des stations de métro).
- **Interface** : outils Tunnel, Voie et Viaduc de métro dans le menu
  Transports (même geste que la voie ferrée ; fantôme, longueur, coût,
  raison d'un refus) ; la démolition retire une voie de métro au clic, même
  en tunnel (pas le quai). **Vue souterraine** quand l'outil du métro est
  en main ou qu'une station ou une ligne de métro est inspectée : tunnels,
  quais et rames dessinés par-dessus la ville. Panneau des lignes : ligne
  Métro ; fiche de la station : rames et km de réseau.
- **Rendu** : voies sans caténaire (troisième rail), murs de tranchée et
  portails aux rampes, viaducs par les ouvrages des routes ; les arbres
  s'écartent des voies de surface et des rampes. **Rame** modélisée dans
  Blender (`tools/blender/make_metro.py`, avec les outils de
  `make_train.py` : caisse plus basse et plus étroite, trois portes larges
  par flanc, bandeau à la couleur de la ligne, pas de pantographe) : quatre
  voitures, cachées en tunnel (vues dans la vue souterraine).
- **Démo** : trois stations sous la rue courbe du centre, reliées en
  tunnel, une ligne ; une queue de manœuvre passe sous le fleuve, remonte
  en rampe sur le plateau de l'est et finit au sol.
- **Au passage** : la forme d'une rame de tram, pour le garde-fou des
  véhicules, suit maintenant la corde de la rame (tête → queue) au lieu de
  prolonger la tête tout droit, qui débordait dans la voie d'en face au
  sortir d'une courbe et bloquait la voiture qui y roulait.
- Captures : `CITYMAYOR_METRO=1` (vues `station-metro-N`, `metro-rampe`,
  `metro-rampe-pres`, `metro-reseau`, `metro-rame-0` qui suit une rame),
  `CITYMAYOR_UNDERGROUND=1` (vue souterraine toujours affichée),
  `CITYMAYOR_TOOL=metro|metro-ground|metro-viaduct`.
- **Pas encore** : correspondances entre métro, train et tram (une ligne
  ne prend qu'un genre d'arrêt ; les trajets ne changent pas de ligne),
  stations en surface ou en viaduc, intérieur des stations (quais et
  couloirs modélisés), signaux et cantons.

## Lot T6 : eau (fait, règles 20)

Voies d'eau, port de voyageurs et embarcadères, ferries, navires vers
l'extérieur, marinas. Code : `sim-core/src/ferry.rs` (carte de l'eau
navigable, chemins sur l'eau, navires, marinas), `sim-core/src/world.rs`
(commandes, quais des ports, budget, visiteurs, valeur foncière),
`sim-core/src/transit.rs` (lignes de ferry), `render/src/boats.rs`
(bateaux animés, pontons, passerelles), `ui/src/tools.rs` (outil
Embarcadère), `render/src/hud/transit.rs` (fiches).

- **Eau navigable** : une tuile d'eau calme de 2 m de fond au moins
  (`WaterMap`, refaite quand l'eau ou le relief change). Les bateaux vont
  d'un point à l'autre par A\* sur huit voisins (sans couper les angles,
  en évitant les bords du chenal), puis le chemin est tendu en lignes
  droites d'eau libre. Les ponts ne gênent pas.
- **Port de voyageurs** (8 × 5 tuiles, 35 000 $, 3 000 $ par mois) et
  **marina** (6 × 4, 14 000 $, 2 500 $ par mois) : sur la terre ferme,
  l'arrière à 48 m au plus d'une eau navigable (« error-service-no-dock »).
  Le port pose son quai (`StopKind::Ferry`) sur l'eau derrière lui, que
  seule la démolition du port retire, et apporte 4 ferries.
- **Embarcadères** : `Command::BuildFerryPier { at }`, un clic au bord de
  l'eau (eau navigable à 40 m au plus, 120 m d'un autre quai ; 4 000 $,
  40 $ par mois) ; le quai est sur l'eau, tourné vers la rive.
- **Lignes de ferry** : l'outil de ligne, commencé sur un quai, ne prend
  que des quais ; le ferry suit le chemin d'eau à 25 km/h, s'arrête 60 s,
  porte 300 voyageurs, coûte 2 000 $ par mois en service ; billet de 3 $
  par défaut. Deux quais sans chemin d'eau : ligne interrompue.
- **Navires vers l'extérieur** : comme les trains intercités, chaque port
  relié par l'eau au bord de la carte envoie ses navires (2 par port,
  900 places, 30 km/h) : 1 à 4 départs par heure, billet de 25 $ (2,50 $
  par cran, 80 $ au plus), 6 000 $ par mois et par navire. Les habitants
  partent, les visiteurs arrivent et soutiennent le commerce ; un billet
  plus cher en fait venir moins. Sans sortie : « No waterway to the
  outside ».
- **Marinas** : 36 anneaux loués 150 $ par mois chacun (recettes au
  budget), des visiteurs (60 par jour, plus 2 ‰ des habitants, 240 au
  plus) qui soutiennent le commerce, et +15 % de valeur foncière au bord,
  nul à 400 m.
- **Progression** : la marina au palier 7, le port au palier 8 (avec les
  embarcadères et les lignes, `Feature::Ferries`) ; nœuds de l'arbre pour
  les deux.
- **Règles 20** : tout ce qui précède. Sous les règles 19, les commandes
  sont refusées, le port et la marina ne se posent pas, et les parties se
  rejouent à l'identique (testé : démo aux règles 19, partie avec des
  embarcadères).
- **Interface** : outil Embarcadère dans le menu Transports (fantôme du
  point d'accostage, coût, raison d'un refus) ; panneau des lignes : lignes
  Ferries et Navires ; fiche du port (ferries, navires, départs et billet
  réglables) ; fiche de la marina (anneaux, visiteurs, loyers, valeur
  foncière) ; fiches du quai et de la ligne de ferry ; recettes des
  billets de bateau et des anneaux au budget ; rubans des lignes de ferry
  sur l'eau.
- **Rendu** : bateaux modélisés dans Blender
  (`tools/blender/make_boats.py`, couleurs par sommet) : ferry, navire,
  voilier (voiles ferlées ou hissées), vedette. Les ferries suivent
  l'horaire de leur ligne (accélération, freinage, accostage le long du
  ponton, parallèles à la rive) ; les navires descendent vers le bord de
  la carte et en reviennent, avec une escale au port ; deux bateaux par
  marina se promènent sur l'eau voisine. Carène aplatie sous la
  flottaison (l'eau est transparente). Embarcadère (ponton flottant, abri,
  mât à drapeau), passerelle jusqu'à la rive ; port (gare maritime vitrée,
  tour de l'horloge, passerelle couverte) et marina (capitainerie en bois,
  aire de carénage, cale, grue) dans `make_services.py` ; pontons de la
  marina (allée, catways, voiliers et vedettes amarrés) dessinés selon
  l'eau.
- **Démo** : une rue de quai sur la rive ouest, le port adossé au fleuve,
  deux embarcadères (nord-ouest, sud-est), une ligne de ferry, une marina
  au nord du boulevard ; les navires descendent le fleuve.
- Captures : vues `port`, `marina`, `embarcadere` (`CITYMAYOR_VIEWS`),
  `CITYMAYOR_TOOL=ferry-pier`.
- **Pas encore** : canaux creusés par le joueur, écluses, ports de
  plaisance qui grandissent, bateaux qui s'évitent, ferries pour voitures,
  correspondances entre ferry et autres lignes.

## Lot T7 : air (fait, règles 21)

Aérodrome, aéroport régional et aéroport international, zones d'approche,
bruit des avions, vols vers l'extérieur. Code : `sim-core/src/air.rs`
(classes d'aéroport, pistes, zones d'approche, bruit, vols),
`sim-core/src/world.rs` (commandes, budget, visiteurs, plafond de
hauteur), `sim-core/src/pollution.rs` (couche du bruit aérien),
`render/src/planes.rs` (avions animés), `render/src/hud/transit.rs`
(fiches).

- **Aéroports** : des services du groupe Transports, posés face à une rue
  comme les autres ; la piste longe la rue, à l'arrière de la parcelle.
  - aérodrome (40 × 12 tuiles, 25 000 $, 1 500 $ par mois) : une piste en
    herbe de 260 m, 3 avions de tourisme de 6 places ;
  - aéroport régional (72 × 20, 90 000 $, 6 000 $ par mois) : une piste de
    500 m, une aérogare, 6 avions régionaux de 70 places ;
  - aéroport international (110 × 40, 250 000 $, 15 000 $ par mois) : deux
    pistes parallèles de 800 m, une aérogare à passerelles, 12 long-
    courriers de 300 places.
- **Zones d'approche** : deux par piste, dans l'axe, qui s'élargissent de
  15 % de chaque côté (marge de 30 m) : bâtiments bas seulement jusqu'à
  200, 450 ou 700 m du bout de piste, moyens au plus jusqu'à 500, 1 200 ou
  2 000 m. La croissance s'arrête au plafond (« Approach zone: low
  buildings only »), les bâtiments déjà là restent.
- **Bruit** : une ellipse autour des pistes, plus forte au milieu
  (350, 700, 1 000 ‰), ajoutée au bruit des routes et de l'industrie sans
  l'amortissement des forêts et des parcs.
- **Vols vers l'extérieur** : `Command::SetFlights { airport, departures,
  fare_cents }`. Les départs par heure sont bornés par la flotte et la
  rotation (1,5, 2 ou 3 h) : 2, 3 ou 4 au plus, 1, 2 ou 2 par défaut ;
  billet de 40, 90 ou 150 $ (120, 250, 400 $ au plus), entretien de 300,
  3 000 ou 9 000 $ par mois et par avion en service. La demande vient des
  habitants (3 ‰ partent, 2 ‰ font venir des visiteurs) et des emplois du
  commerce (15 ‰), multipliée par l'attrait du meilleur aéroport ; elle se
  partage entre les aéroports selon leurs places et leur attrait, et un
  billet cher en fait venir moins. Les visiteurs soutiennent le commerce.
- **Progression** : aérodrome au palier 9 (`Feature::Flights`), régional
  au palier 12, international au palier 16. Pas de nœud dans l'arbre : il
  était plein (110 points jusqu'au palier 20).
- **Règles 21** : tout ce qui précède. Sous les règles 20, les aéroports ne
  se posent pas, `SetFlights` est refusée, et les parties se rejouent à
  l'identique (testé).
- **Interface** : fiche de l'aéroport (pistes, avions, places, départs et
  billet réglables, partants et visiteurs, zones d'approche) ; recettes
  des billets d'avion au budget.
- **Rendu** : avions modélisés dans Blender d'après photos
  (`tools/blender/make_planes.py`) : avion de tourisme, régional à hélices,
  long-courrier. Une heure de vols se joue en deux minutes : chaque avion
  arrive en approche à 3°, se pose, freine, dégage la piste, roule jusqu'à
  un poste, y reste, recule, roule jusqu'au seuil, décolle et monte (un
  vol régional sur quatre à l'aéroport international). Pistes, voies de
  circulation, aires de stationnement, aérogares, tours de contrôle,
  hangars et passerelles dans `make_services.py`.
- **Démo** : un aéroport régional sur le plateau du sud-est, relié à la rue
  de la gare est (la rue croise la voie ferrée).
- Captures : vues `aeroport` et `aerogare` (`CITYMAYOR_VIEWS`).
- **Pas encore** : zones d'approche dessinées dans le fantôme et la vue du
  bruit, pistes orientées librement, avions qui s'attendent au seuil,
  hélicoptères (fret aérien : lot T8).

## Lot T8 : fret (fait, règles 22)

Gare de fret, port de fret, terminal de fret aérien, et une petite économie
des biens. Code : `sim-core/src/freight.rs` (bilan des marchandises,
terminaux, trajets), `sim-core/src/world.rs` (commandes, budget, demande),
`render/src/trains.rs`, `render/src/boats.rs` et `render/src/planes.rs`
(trains, navires et avions de fret), `render/src/hud/transit.rs` (fiches).

- **Marchandises** (tonnes par jour) : chaque emploi d'usine produit
  120 kg, chaque emploi de commerce consomme 150 kg et chaque habitant
  4 kg. 60 % du plus petit des deux restent en ville ; le reste de la
  production part (exportations), le reste de la consommation arrive
  (importations).
- **Répartition** : le terminal aérien prend 5 % des échanges, dans la
  limite de sa capacité ; le port puis la gare de fret prennent le reste,
  dans la limite de la leur ; ce qui reste part en camion (20 t par
  camion) si une route sort de la carte. Sans route, ce qui reste est
  bloqué. Une ville sans route de sortie ni terminal vit en autarcie,
  comme avant : rien n'y est bloqué.
- **Terminaux** : des services du groupe Transports, `Command::SetFreight
  { terminal, trips }` règle les voyages par jour.
  - gare de fret (14 × 6 tuiles, 55 000 $) : une voie à quai comme une
    gare, sans arrêt de voyageurs ; trains de 1 000 t vers les bords de la
    carte par les voies, 2 voyages par jour par défaut, 6 au plus ;
  - port de fret (12 × 6, 120 000 $, posé au bord de l'eau) : navires de
    3 000 t vers le bord de la carte par l'eau, 1 voyage par jour, 3 au
    plus ;
  - terminal de fret aérien (14 × 7, 45 000 $) : avions de 80 t, 2 voyages
    par jour, 6 au plus ; il faut un aéroport régional ou international.
  - Frais de manutention à la tonne (0,40, 0,30 et 5 $), entretien du
    terminal (3 000, 6 000 et 2 000 $ par mois) et de chaque voyage
    quotidien (2 500, 5 000 et 1 500 $ par mois).
- **Demande** : la part des échanges qui passe par les terminaux relève la
  demande industrielle (jusqu'à +12 %) ; les exportations bloquées la
  baissent (jusqu'à −20 %), les importations bloquées baissent la demande
  commerciale (jusqu'à −20 %).
- **Progression** : port de fret au palier 10 (`Feature::Freight`),
  terminal aérien au palier 12, gare de fret au palier 13. Pas de nœud dans
  l'arbre.
- **Règles 22** : tout ce qui précède. Sous les règles 21, les terminaux ne
  se posent pas, `SetFreight` est refusée, et les parties se rejouent à
  l'identique (testé).
- **Interface** : fiche du terminal (état, voyages réglables, capacité,
  tonnes transportées, frais) et bilan des marchandises (production,
  consommation, exportations, importations, camions, marchandises
  bloquées) ; frais de fret au budget.
- **Rendu** : modélisés dans Blender d'après photos : une locomotive
  électrique et des wagons porte-conteneurs
  (`tools/blender/make_freight_train.py`), un porte-conteneurs de 100 m
  (`make_boats.py`), un long-courrier cargo sans hublots
  (`make_planes.py`). Un jour de fret se joue en 20 minutes pour les
  trains (13 wagons) et en 30 minutes pour les navires, qui restent
  10 minutes à quai sous les grues. À l'aéroport international, un vol sur
  quatre devient un vol cargo quand un terminal aérien travaille. Gare de
  fret (parc à conteneurs, portique sur rails au-dessus des voies), port
  de fret (grues de quai dont la flèche passe au-dessus de l'eau, piles de
  conteneurs, chariot cavalier) et terminal aérien (entrepôt, quais des
  camions, conteneurs aériens) dans `make_services.py`.
- **Démo** : une gare de fret à l'est de la gare est, sur la même voie ; un
  port de fret sur la rive ouest du fleuve, au nord ; un terminal de fret
  aérien en face de l'aéroport régional.
- Captures : vues `fret`, `port-fret` et `fret-aerien` (`CITYMAYOR_VIEWS`).
- **Pas encore** : camions du fret routier dans la circulation (les
  livraisons entre usines et commerces restent comme avant), avions cargo
  aux aéroports régionaux, chaînes de production (matières premières,
  produits finis).

## Ponts et bateaux (fait, règles 23)

Avant, les bateaux passaient au travers des ponts : le calcul des chemins
sur l'eau ne regardait que la profondeur, et les ponts n'ont que 7 m de
tirant d'air (le porte-conteneurs en mesure 30, le navire 25, le ferry
près de 10).

- **Simulation** (`World::rail_barriers`) : une voie ferrée hors tunnel
  qui passe au-dessus de l'eau coupe l'eau navigable. Les tuiles sous la
  voie ne sont plus navigables : lignes de ferry, navires et
  porte-conteneurs passent ailleurs, ou n'ont plus de sortie (« aucun pont
  ferroviaire ne doit la couper », dans la fiche du port). Les voies posées
  ou retirées refont la carte de navigation.
- **Rendu** (`render/src/lift.rs`) : là où le trajet d'un bateau en service
  croise un pont routier, le pont reçoit une travée levante, comme le pont
  Gustave-Flaubert à Rouen : un tablier sans pile de 56 m environ (plus
  long si le trajet croise le pont en biais), quatre pylônes en béton
  reliés par deux portiques, des salles des machines et des contrepoids.
  La travée sort du maillage de la voirie et monte de 27 m (34 m
  au-dessus de l'eau) en 20 s de jeu, pendant que les contrepoids
  descendent. Elle commence à monter 24 s avant qu'un bateau arrive à son
  aplomb (les horaires des bateaux sont connus d'avance), et les voitures
  s'arrêtent avant la travée dès 30 s avant, comme à un passage à niveau.
  Les piétons sur une travée levée ne sont pas dessinés. Les promenades des
  marinas (voiliers et vedettes) ne passent plus sous les ponts.
- Un test fait passer les bateaux de la démo pendant deux heures de jeu et
  vérifie qu'aucun ne passe sous une travée qui n'est pas en haut.
- **Démo** : le navire passe sous le boulevard et sous l'autoroute, le
  porte-conteneurs sous l'autoroute, les ferries sous le boulevard ; vues
  `pont-levant` et `pont-levant-2`. `CITYMAYOR_LIFTS=up` lève les
  travées, `CITYMAYOR_BOATS_AT=s` avance l'horloge des bateaux (captures).
- **Pas encore** : ponts levants sur les voies ferrées (les trains ne
  s'arrêtent pas), piétons qui attendent au bord de la travée, ponts
  routiers hauts (haubanés) choisis par le joueur.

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
