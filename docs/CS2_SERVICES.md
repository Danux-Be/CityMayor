# Services publics : électricité, eau, pollution

Étude du 2026-12-07 : comment Cities: Skylines II (CS2) fait fonctionner ses
réseaux et ses services, ce que CityMayor a déjà, et un découpage en lots pour
l'étape 8 de la feuille de route.

## Ce qu'on a vu dans une heure de jeu

Vidéo « Cities: Skylines 2 - ONE HOUR OF GAMEPLAY » (Timeister, 2023), relue
image par image, une par minute, faute de sous-titres :

- 53 min : fiche d'une petite centrale à charbon (entretien, efficacité,
  employés, production d'électricité, stockage, pollution du sol, de l'air et
  sonore), fumée à la cheminée, pylônes au loin ;
- 50 min : économie en onglets (budget, emprunts, impôts, services,
  production) ;
- 2 et 51 min : arbre de développement par famille de services (santé :
  clinique, hôpital, crématorium, recherche) ;
- 54 à 59 min : icônes de problèmes au-dessus des bâtiments ;
- 17, 28, 49 min : vues d'information colorées sur la ville en blanc.

## Ce que disent les sources

| Sujet | CS2 |
|---|---|
| Transport du courant | Les routes portent des câbles basse tension ; les bâtiments s'y raccordent. Des lignes aériennes ou souterraines peuvent aussi être posées [1][3] |
| Deux tensions | Basse tension pour les bâtiments ; haute tension pour les grosses centrales et l'import/export, reliées par des **postes de transformation** [1][3] |
| Capacité | Câbles et lignes ont une capacité limitée : les câbles seuls ne transportent pas toute la production d'une grosse centrale [3] |
| Stockage | Batteries de secours ; le solaire ne produit pas la nuit et a une petite batterie [3] |
| Export | On vend le surplus par une ligne haute tension qui sort de la ville [4] |
| Eau | Elle passe aussi par les routes. Pompage dans l'eau de surface ou dans les **nappes** souterraines [1][5][6] |
| Égouts | Sortie d'égout vers l'eau libre, ou station d'épuration qui renvoie de l'eau propre dans le réseau [5] |
| Pollution de l'eau | Une sortie d'égout pollue l'eau de surface en aval ; une nappe sous de l'industrie se pollue ; on ne pompe pas une eau polluée [5][6] |
| Pollution de l'air | Suit le vent, se dilue, la pluie la réduit ; nuit à la santé des habitants proches [7] |
| Pollution du sol | Sous l'industrie et les bâtiments polluants, ne bouge pas, s'aggrave ; abîme la santé, les terres fertiles et les forêts [7] |
| Bruit | Les routes à arbres et les murs antibruit le réduisent ; les routes surélevées l'augmentent [7] |
| Valeur foncière | Les services n'agissent qu'indirectement, en répondant aux besoins des habitants (changement par rapport à CS1) [8] |
| Couverture | Plus de « couvrir la ville uniformément » : les services ont une **capacité** (un hôpital : 500 patients, 30 ambulances) et peuvent être limités à un quartier [8][9][10] |

Non trouvé : les formules exactes (consommation par habitant, débit des câbles,
diffusion de la pollution). Les sources datent surtout de la sortie (2023) ;
des correctifs ont changé la pollution depuis [7].

## Ce que CityMayor a déjà

- **55 bâtiments de services** posables (`sim-core/src/service.rs`), dont
  7 centrales, un poste de transformation, château d'eau, pompes (surface et
  nappe), station d'épuration et sortie d'égout ; avant le lot 1, aucun
  n'avait d'effet.
- **Nappes** (`Resource::Groundwater`) qui attendent le réseau d'eau.
- **Eau** par tuile (`water.rs`), saisons, température, pluie et neige
  (`climate.rs`).
- **Graphe routier** (nœuds, segments), qui peut porter câbles et tuyaux comme
  dans CS2.
- **Bonheur** (`Census::happiness_target`) prévu pour recevoir de nouveaux
  termes : services, pollution, bruit. **Budget** mensuel (`economy.rs`), sans
  entretien des services.
- **Simulation déterministe** en entiers : tout ce qui suit doit rester en
  `Fixed`, sans flottants, et tenir dans le budget par tick.

## Proposition : cinq lots

### Lot 1 : électricité
- Chaque centrale produit des MW : charbon, gaz, nucléaire et géothermie en
  continu ; solaire le jour seulement ; éolien selon le vent, tiré du climat.
- Chaque bâtiment consomme selon son genre, sa taille et ses occupants.
- Le courant circule par les routes : une centrale alimente la composante
  connexe du réseau routier où elle est posée.
- Si la demande dépasse la production, une partie des bâtiments est coupée,
  toujours la même pour un état donné (déterminisme).
- Effets d'une coupure : le bâtiment ne se construit plus, perd en bonheur,
  et finit abandonné après un délai.
- Entretien des centrales au budget.
- Vue « Électricité » : production, consommation, bâtiments coupés.

#### Ce qui a été fait (règles 4)
- `sim-core/src/power.rs` : un bilan par composante connexe des routes
  ouvertes, recalculé toutes les 100 ticks (20 après une commande ou un
  bâtiment terminé).
- Production maximale : petite centrale à charbon 25 MW, charbon 80 MW, gaz
  60 MW, nucléaire 400 MW, géothermie 40 MW, solaire 20 MW (de 20 % à 6 h à
  100 % de 9 h à 16 h, rien la nuit), éolienne 4 MW (vent de 20 à 120 %,
  tiré de l'heure par un hachage, sans toucher au hasard du monde).
- Consommation : 1 kW par habitant, 1 kW par emploi de commerce, 2 kW par
  emploi d'industrie, 2 kW par tuile de service.
- Manque : les services d'abord, puis les bâtiments dans l'ordre des tuiles ;
  les mêmes sont coupés à chaque partie.
- Effets : un logement sans courant ne reçoit plus d'habitants ; le bonheur
  perd jusqu'à 0,35 × la part d'habitants sans courant (sans passer sous
  0,30) ; l'entretien des centrales s'ajoute au budget (ligne « Power plant
  upkeep »).
- Vue « Électricité » : vert alimenté, rouge coupé ; la légende donne les MW
  demandés et produits.
- Pas encore fait : l'abandon après une longue coupure (avec les niveaux de
  bâtiments), et la ligne de courant sur la fiche d'un bâtiment (lot 5).
- Les anciennes sauvegardes (règles 1 à 3) se rejouent sans électricité ; la
  ville de démo d'alors, sans centrale.

### Lot 2 : eau et égouts
- Pompes : en surface sur une tuile d'eau, ou sur une nappe. Le château d'eau
  sert de réserve.
- Consommation par bâtiment ; l'eau usée part vers une sortie d'égout ou une
  station d'épuration, par les routes elles aussi.
- Une sortie d'égout pollue l'eau en aval ; une pompe dans une eau polluée
  rend les habitants malades.
- Vues « Eau » et « Égouts ».

#### Ce qui a été fait (règles 5)
- `sim-core/src/waterworks.rs` : un bilan par partie connexe des routes
  ouvertes, au même rythme que l'électricité.
- Captages (par jour) : château d'eau 1 000 m³, pompe à nappe 4 000 m³ (selon
  la richesse de la nappe ; pleine sur une carte sans ressources), station de
  pompage 12 000 m³ (eau de surface). Station d'épuration 10 000 m³, sortie
  d'égout 8 000 m³.
- Station de pompage et sortie d'égout : à 24 m au plus de l'eau, sinon la
  pose est refusée (« Must be built next to a river or lake »).
- Les pompes et la station d'épuration ont besoin de courant.
- Consommation par jour : 150 l par habitant, 50 l par emploi de commerce,
  120 l par emploi d'industrie, 100 l par case de service ; chaque bâtiment
  rejette autant aux égouts. Les eaux usées sont traitées d'abord, rejetées
  ensuite.
- Pollution : une sortie d'égout qui rejette pollue les stations de pompage
  à moins de 800 m dont l'eau est au même niveau ou plus bas (en aval) ;
  l'eau propre est servie d'abord, la polluée ensuite.
- Effets : un logement sans eau ne reçoit plus d'habitants ; le bonheur
  perd jusqu'à 0,30 sans eau, 0,20 avec une eau polluée et 0,15 sans égouts
  (sans passer sous 0,30, électricité comprise) ; l'entretien s'ajoute au
  budget (ligne « Power and water upkeep »).
- Vues « Eau » (vert propre, jaune polluée, rouge à sec) et « Égouts » ; la
  légende donne les volumes.
- Pas encore fait : la santé (eau polluée → maladies), l'épuisement des
  nappes, le château d'eau comme réserve, l'eau polluée visible sur la
  rivière (avec le lot 3).
- Les anciennes sauvegardes (règles 1 à 4) se rejouent sans eau ; la ville de
  démo d'alors, sans pompes ni station d'épuration.

### Lot 3 : pollution
- Air : émise par l'industrie et les centrales, poussée par le vent, lavée par
  la pluie.
- Sol : sous l'industrie et la décharge ; détruit les terres fertiles.
- Bruit : trafic (charge des routes, déjà calculée), réduit par les arbres.
- Effets sur la santé, le bonheur et la valeur foncière, avec une vue pour
  chaque type.

#### Ce qui a été fait (règles 6)
- `sim-core/src/pollution.rs` : air et sol par cases de 64 m (8 × 8 tuiles),
  en millièmes ; bilan toutes les 100 ticks.
- Air : usines (4 ‰ par emploi, au plus 300 ‰, portée 2 cases), petite
  centrale à charbon 900 ‰ (6 cases), centrale à charbon 1 000 ‰ (8), gaz
  400 ‰ (4), géothermie 100 ‰ (3), incinérateur 700 ‰ (6), décharge 300 ‰
  (4), recyclage 100 ‰ (2) ; nucléaire, solaire et éolien propres. Le
  panache est décalé sous le vent du jour (8 directions, déduites du jour),
  décroît avec le carré de la distance ; les panaches se cumulent avec une
  saturation douce (s / (1 + s) : deux sources pleines font deux tiers) ; la pluie en lave la moitié, un parc en filtre
  un quart (sa case et les voisines).
- Sol : chaque mois, + 150 ‰ sous une décharge, 40 ‰ sous une centrale à
  charbon, 30 ‰ sous un incinérateur, jusqu'à 30 ‰ sous une usine (moitié
  dans les cases voisines) ; − 10 ‰ par mois ailleurs.
- Bruit, par tuile : la charge de la route la plus proche (deux tuiles au
  plus, décroissante), + 0,3 par usine voisine ; moitié moins sur une tuile
  peinte « sol de forêt » ou près d'un parc.
- Effets : exposition d'un habitant = air + (sol + bruit) / 2 ; le bonheur
  perd jusqu'à 0,25 (moyenne des habitants, plancher gardé) ; la valeur
  foncière perd jusqu'à 0,4 ; un sol pollué à plus de 300 ‰ gâte la nappe
  (eau polluée d'une pompe à nappe ou d'un château d'eau) et les terres
  fertiles (richesse × (1 − sol)).
- Vues « Air pollution », « Ground pollution » et « Noise ».
- Réglage sur la ville de démo : exposition moyenne 0,16 au départ et 0,15
  au sixième mois (air 0,06 à 0,10, sol 0 à 0,08, bruit 0,13) ; 10 à 12 %
  des habitants au-dessus de 0,5, tous à moins de 130 m d'une rangée
  d'usines ; bonheur 0,57 au départ contre 0,61 sans pollution.
- Pas encore fait : la santé (maladies, hôpitaux), la mort des forêts, la
  pollution visible sur l'eau, les murs antibruit et les routes à arbres.
- Les anciennes sauvegardes (règles 1 à 5) se rejouent sans pollution.

### Lot 4 : haute tension et échanges
- Lignes haute tension posées à la main (pylônes Blender) et postes de
  transformation ; capacité des câbles sous les routes.
- Batteries.
- Vente du surplus et achat du manque par une ligne qui sort de la carte.

#### Ce qui a été fait (règles 7)
- `sim-core/src/transmission.rs` : outil « Power line », un clic par
  pylône (la ligne repart du dernier) ; portées de 16 m à 2 km, pylône tous
  les 60 m au plus ; 4 $ le mètre, 0,08 $ par mètre et par mois. Une
  extrémité à moins de 12 m d'une autre s'y soude ; à moins de 32 m du bord,
  elle est ramenée sur le bord (raccordement extérieur). Démolition au
  bulldozer (sur l'axe de la ligne, après routes, barrages et services).
- Une extrémité s'accroche à une installation électrique (centrale, poste
  de transformation, batterie) si elle tombe sur son emprise ou à moins de
  12 m. Les lignes reliées (bout à bout, ou par la même installation) font
  un réseau haute tension.
- Bilan, à chaque passe électrique : les quartiers (parties connexes des
  routes) font leur compte comme au lot 1 ; puis
  1. une batterie (nouveau service, 4 × 3 cases, 15 000 $, 1 000 $ par
     mois ; 40 MWh, 10 MW) comble le manque de son quartier ;
  2. sur chaque réseau haute tension, un quartier qui manque reçoit, par
     ses postes de transformation (60 MW chacun : la capacité des câbles
     sous les routes), d'abord la production des centrales accrochées sans
     route, puis le surplus des autres quartiers (qui cèdent par leurs
     transformateurs, ou par leurs centrales accrochées), puis l'extérieur
     (100 MW par ligne qui sort de la carte) ;
  3. le surplus restant charge les batteries de son quartier ;
  4. ce qui reste encore se vend à l'extérieur.
- Budget : « Electricity sold » (50 $ par MW tenu un mois) et « Electricity
  bought » (150 $ par MW et par mois, le double d'une centrale au gaz), sur
  la puissance moyenne du mois ; l'entretien des lignes s'ajoute à celui des
  services.
- Rendu : pylône en treillis (Blender, `make_services.py`, avec la
  batterie), câbles en chaînette. `CITYMAYOR_LINES=1` (avec
  `CITYMAYOR_TOUR`) tire une ligne de la centrale de la démo vers le bord
  ouest et la photographie.
- Pas encore fait : les lignes ne gênent ni les constructions ni les arbres
  (aucune emprise au sol) ; pas de lignes souterraines ni de câbles moyenne
  tension posés à la main ; la fiche d'une ligne ou d'une batterie (charge,
  flux) viendra avec le lot 5.
- Les anciennes sauvegardes (règles 1 à 6) ignorent les lignes et les
  batteries.

### Lot 5 : fiches et alertes
- Fiche de chaque service, comme à 53 min dans la vidéo : entretien,
  production, consommation, pollution émise.
- Icônes de problèmes au-dessus des bâtiments (pas de courant, pas d'eau,
  pollution) et liste des alertes.

#### Ce qui a été fait
- `sim-core/src/alerts.rs` : problèmes d'un bâtiment livré (sans courant,
  sans eau, eau polluée, sans égouts, exposition d'au moins 0,5 pour un
  logement), d'un service (sans courant s'il en consomme), et alertes de la
  ville : bâtiments à problème (habitants et bâtiments touchés, le plus
  peuplé pour y aller), pénurie de courant, d'eau, égouts non traités,
  déficit du mois. Rien n'est mémorisé : tout se lit sur l'état du monde.
- Fiches (clic sans outil) : un service montre son type, son état (s'il
  consomme), son entretien, sa production (centrales : maintenant / au
  maximum), sa consommation, la capacité d'un transformateur, la charge
  d'une batterie, l'eau pompée et la qualité du captage, les égouts traités,
  la fumée (part et portée) et la pollution du sol ; une ligne haute tension,
  sa longueur, son entretien et ses deux bouts ; un bâtiment, en plus,
  courant, eau, égouts et exposition.
- Bouton « Alerts » (et leur nombre) dans la barre du haut : la liste, et
  « Show next » centre la caméra sur le bâtiment de l'alerte suivante et
  ouvre sa fiche. Relevé toutes les 20 ticks.
- Icônes au-dessus des 300 bâtiments à problème les plus proches (moins de
  1,4 km) : éclair, goutte, goutte brune, flèches de recyclage, cône ;
  pictogrammes des services, tournés vers la caméra.
- Correction (règles 7) : un bâtiment vide n'est alimenté que si son
  quartier a vraiment du courant, ou un transformateur relié à une source ;
  avant, un quartier sans production mais avec un service passait pour
  alimenté et ses logements se remplissaient puis se vidaient.
- `CITYMAYOR_PANEL=alerts` (avec `CITYMAYOR_TOUR` : vue « alerte ») et
  `CITYMAYOR_PANEL=service` (fiche de la centrale) pour les captures.

## Services à capacité (lots 6 à 10)

Les services suivants ont une **capacité** (bennes, lits, voitures, places)
et des **véhicules** qui roulent dans la circulation visible. Leurs modèles
viennent du pack « Generic civil service vehicles » de comrade1280 (déjà
utilisé pour le taxi, le fourgon et la dépanneuse) : ambulance, voiture de
police, camion de pompiers, benne à ordures, bus scolaire, bus et camion de
voirie.

| Lot | Contenu | Véhicule |
|---|---|---|
| 6 | Déchets : production, collecte par la route, décharge qui se remplit, incinération et recyclage | benne |
| 7 | Santé : cliniques et hôpitaux à capacité, malades soignés ou non ; décès, cimetière et crématorium | ambulance |
| 8 | Police : criminalité selon le bonheur et la densité, postes à capacité, patrouilles | voiture de police |
| 9 | Pompiers : risque d'incendie, départs de feu, intervention selon le temps de route, bâtiments détruits | camion de pompiers |
| 10 | Éducation : écoles à capacité, niveau d'études, emplois qualifiés | bus scolaire |

Le bus et le camion de voirie serviront aux transports en commun et à
l'entretien des routes. Puis viendra la progression (paliers, arbre de
développement), qui débloquera tout cela petit à petit.

### Lot 6 : déchets (fait, règles 8)

- `sim-core/src/garbage.rs` : un habitant produit 1,2 kg par jour, un
  emploi de commerce 0,6 kg, un emploi industriel 1,5 kg ; tout s'entasse
  chez le bâtiment.
- Décharge (6 bennes, 60 t/jour, 6 000 t de contenance), usine
  d'incinération (14 bennes, 140 t/jour) et centre de recyclage (8 bennes,
  80 t/jour). Les deux derniers ont besoin de courant. Une benne ramasse
  10 t par jour.
- Une tournée toutes les 300 ticks : chaque installation ramasse d'abord
  les bâtiments les plus proches en temps de route (Dijkstra sur le graphe
  orienté), jusqu'à 8 min de route, dans la limite de ses bennes. Une
  décharge pleine ne reçoit plus rien (alerte « Full landfills »).
- Un bâtiment qui garde plus de 2 jours de déchets déborde : problème
  « Garbage piling up » (icône de recyclage verte), et ses habitants sont
  moins heureux (jusqu'à −0,15).
- Vue « Garbage » (ramassé → déborde), avec le bilan de la ville ; fiches :
  bennes, collecte du jour, remplissage de la décharge ; déchets en attente
  sur la fiche d'un bâtiment. Entretien au budget (« Utility upkeep »).
- Les sept véhicules de service sont exportés (`tools/blender/make_vehicles.py`,
  roues jumelées reconnues) ; seule la benne roule pour l'instant : de jour,
  de l'installation vers les bâtiments qu'elle dessert et retour, autant
  que de bennes occupées. Itinéraire par `traffic::route_between`.
- La démo a une décharge au bout du chemin de la centrale.
- Pas encore : l'incinération ne produit pas d'électricité, le recyclage ne
  produit pas de matières ; on ne vide pas une décharge pleine ; les bennes
  ne s'arrêtent pas devant chaque bâtiment.

### Lot 7 : santé et services funéraires (fait, règles 9)

- `sim-core/src/health.rs` : chaque jour, 1 % des habitants tombent malades,
  plus avec la pollution (jusqu'à +3 %), l'eau polluée (+1,5 %) et les
  déchets qui débordent (+1 %). Sans soins, un malade guérit seul (15 % par
  jour) ou meurt (4 %) ; on meurt aussi de vieillesse (0,05 % par jour).
  Tirages entiers et reproductibles : la partie entière, plus une personne
  avec la probabilité du reste, tirée d'un hachage du tick et du logement.
- Clinique (4 ambulances, 100 patients par jour) et hôpital (15, 500) :
  ils soignent d'abord les malades les plus proches par la route, jusqu'à
  10 min ; il leur faut du courant.
- Le défunt quitte son logement (d'autres habitants viennent) et attend un
  corbillard : cimetière (4 corbillards, 60 par jour, 3 000 tombes, qui se
  remplit) ou crématorium (3, 80 par jour, avec du courant).
- Problèmes « Many sick » (au moins 5 % de malades, croix) et « Deceased
  waiting » (plus d'un jour, temple) : bonheur −0,20 et −0,15 ; alerte
  « Full cemeteries ». Vue « Health » avec le bilan de la ville ; fiches :
  ambulances ou corbillards, patients ou défunts du jour, tombes ; sur un
  logement, ses malades et les soins les plus proches.
- Desserte par la route commune aux déchets et à la santé :
  `sim-core/src/coverage.rs`.
- Rendu : les ambulances roulent jour et nuit vers les logements qui ont
  des malades, les corbillards (fourgon peint en noir) de jour ; autant que
  de véhicules occupés.
- Démo : un hôpital au sud de la rue est et un cimetière à l'ouest.
- Pas encore : pas d'hélicoptère, pas d'épidémie, l'âge des habitants
  n'est pas suivi (la vieillesse est un taux).

### Lot 8 : police et prisons (fait, règles 10)

- `sim-core/src/police.rs` : chaque jour, 0,3 % des habitants (et des
  employés, comptés pour un quart) commettent un délit, jusqu'à +1 % dans
  une ville malheureuse et +1 % au chômage. L'affaire reste ouverte au
  bâtiment ; les vieilles affaires s'oublient (2 % par jour).
- Poste de police (4 voitures, 80 affaires par jour, 60 cellules) et
  commissariat central (15, 400, 200) : ils résolvent d'abord les affaires
  les plus proches par la route (8 min au plus) ; il leur faut du courant.
  Chaque affaire fait un détenu : sans prison, les cellules en libèrent la
  moitié par jour ; un poste plein n'arrête plus personne.
- Prison (2 000 places, libère 10 % par jour) : elle reprend les détenus
  des postes.
- Problème « Unsafe » (affaires ouvertes ≥ 5 % des occupants, une au
  moins ; bouclier) : bonheur −0,20 ; alerte « Full jails ». Vue « Crime »
  avec le bilan ; fiches : voitures, affaires du jour, cellules ou
  détenus ; sur un bâtiment, sa sûreté et le poste le plus proche.
- Rendu : voitures de police jour et nuit vers les bâtiments qui ont des
  affaires, deux au moins en patrouille.
- Démo : un commissariat central à l'est et une prison au nord.
- Pas encore : pas d'hélicoptère, pas de quartiers à risque (le délit ne
  dépend pas du lieu), pas d'effet sur la valeur foncière.

### Lot 9 : incendies et pompiers (fait, règles 11)

- `sim-core/src/fire.rs`, tournée toutes les 20 ticks (4 min de jeu).
- **Départs de feu** : par bâtiment livré et par jour, 0,08 % pour un
  logement, 0,15 % pour un commerce, 0,4 % pour une usine, jusqu'à 4 fois
  plus pour les grands (une fois de plus par tranche de 50 places). Deux
  fois moins à portée d'une caserne (prévention), moitié moins sous la pluie
  ou la neige, moitié plus au-dessus de 25 °C sans pluie.
- **Feu** : sans pompiers, un bâtiment brûle entièrement en 1 000 ticks
  (3 h 20 de jeu, 50 s à l'écran). Brûlé à 30 %, il gagne chaque voisin
  (parcelles qui se touchent presque : centres à moins de la somme des
  demi-côtés plus 3 m) à 1 % par tournée, tant que les pompiers ne sont pas
  là.
- **Casernes** : caserne de quartier (2 camions) et caserne (5) ; pas besoin
  de courant. Les feux les plus anciens d'abord, la caserne la plus proche
  par la route qui a un camion libre (10 min au plus). Le camion arrive au
  bout de son temps de route (12 s de jeu par tick), éteint en 150 ticks
  (le feu avance quatre fois moins vite pendant ce temps), puis rentre ; il
  est occupé de son départ à son retour.
- Un bâtiment entièrement brûlé est retiré (`BuildingBurnedDown`) : ses
  habitants partent, la parcelle reste zonée et se reconstruit. Les autres
  services oublient son état (malades, déchets, affaires) à leur tournée.
- Problème « On fire » (flamme, en tête des problèmes, son icône au-dessus
  de la fumée). Vue « Fire » : en feu ou sans caserne à portée en rouge,
  caserne proche transparente ; bilan : feux en cours, du jour, bâtiments
  détruits, camions dehors. Fiches : camions dehors et feux éteints du jour
  pour une caserne ; pour un bâtiment, en feu (part brûlée, pompiers sur
  place) ou temps d'arrivée des camions. Entretien au budget.
- Rendu : flammes (cœur opaque et halo), fumée noire qui monte et
  s'élargit, vapeur blanche quand les pompiers arrosent, lueur orange la
  nuit (`render/src/flames.rs`, 24 feux au plus, les plus proches). Les
  camions de pompiers partent en priorité vers les feux où leur caserne en
  a envoyé.
- Démo : une caserne au milieu de la rue nord, qui couvre toute la ville.
  Sur deux jours de jeu : 3 feux, aucun bâtiment perdu ; sans la caserne,
  9 feux et 9 bâtiments détruits, 3 feux à la fois au plus.
- Visite : `CITYMAYOR_FIRE=1` (caserne, feu allumé exprès par la vue
  « incendie », camion suivi), `CITYMAYOR_OVERLAY=fire`,
  `CITYMAYOR_PANEL=fire`.
- Pas encore : hélicoptères, tours de guet (feux de forêt) et abris
  d'urgence n'ont pas d'effet ; pas de ruines (le bâtiment disparaît) ; le
  camion de la circulation visible roule à la vitesse des autres véhicules,
  donc arrive bien après l'extinction simulée.

### Lot 10 : éducation (fait, règles 12)

- `sim-core/src/education.rs`, tournée toutes les 300 ticks (1 h de jeu).
- **Élèves** : chaque logement compte des élèves de primaire (8 % de ses
  habitants), de secondaire (5 %) et du supérieur (5 %). Le reste de la
  division est arrondi une fois pour toutes par logement (hachage de sa
  case) : un logement de 4 habitants a un écolier une fois sur trois, et
  toujours le même.
- **Écoles** : école primaire (1 200 places, 4 bus), lycée (1 800, 6 bus),
  haute école (2 500), université (6 000). Sans courant, pas de classe.
- **Inscriptions** : par niveau, les élèves les plus proches par la route
  d'abord, toutes écoles confondues, jusqu'à 15 min de route et dans la
  limite des places. La distance tient compte de la place du logement le
  long de sa rue (`Reach::compute_along`) : une école pleine refuse les
  plus éloignés.
- **Sans école** : un logement dont un écolier ou un lycéen n'est pas
  inscrit est signalé (problème « No school », chapeau de diplômé) ; ses
  habitants perdent jusqu'à 0,15 de bonheur. Le supérieur ne fait pas de
  plainte, mais il compte dans le niveau d'études.
- **Niveau d'études** : par niveau, la part des élèves inscrits, lissée de
  10 % par jour vers sa cible (les élèves d'aujourd'hui sont les actifs de
  demain) ; pondéré 40 % primaire, 35 % secondaire, 25 % supérieur. Une
  ville entièrement instruite gagne 25 % d'impôts en plus (ligne
  « Skilled workforce » du budget).
- Vue « Education » : part des élèves sans école, par logement ; bilan :
  élèves et places du primaire et du secondaire, niveau d'études. Fiches :
  élèves et bus d'une école ; pour un logement, ses élèves par niveau et
  leur école, ou combien n'en ont pas. Entretien au budget (1 500 à
  12 000 € par mois).
- Rendu : bus scolaires de 7 h à 8 h 45 (surtout vers l'école) et de
  15 h 30 à 17 h 15 (surtout vers les logements), un pour 50 élèves, vers
  les logements dont les enfants vont à cette école. Aux mêmes heures, près
  de la moitié des piétons sont des écoliers (quelques parents) ou des
  lycéens qui vont à pied à leur école ou en reviennent. Écoliers et
  lycéens portent un cartable (modélisé dans `tools/blender/make_people.py`).
- Démo : deux écoles primaires (une par rive) et un lycée ; tous les élèves
  de primaire et de secondaire sont inscrits. Avec une seule école
  primaire, 44 % des habitants avaient un enfant sans école.
- Visite : `CITYMAYOR_EDUCATION=1` (école, entrée à l'heure de classe, bus
  suivi, lycée), `CITYMAYOR_OVERLAY=education`, `CITYMAYOR_PANEL=school`.
- Pas encore : le niveau d'études ne change pas les bâtiments (niveaux 2 et
  3) ni le type d'emplois ; pas de diplômés qui vieillissent ; bibliothèques
  et campus sans effet.

## Lot 11 : progression par paliers (fait, règles 13)

Dans CS2, des points d'expansion (XP) font franchir 20 paliers, du
« Tiny Village » à la « Megalopolis » ; chacun verse de l'argent, des points
de développement et des permis de terrain, et débloque zones, services,
politiques et outils [11][12]. Les points viennent de la croissance de la
population et du bonheur (16 fois par jour de jeu), et tout de suite de la
pose de services, de bâtiments remarquables et de routes [11]. Les seuils
exacts ne sont pas publiés : les nôtres sont à nous.

- `sim-core/src/progression.rs` : une passe tous les seizièmes de jour
  (450 ticks). Points gagnés :
  - un par habitant au-delà du record de population ;
  - au-dessus de 40 % de bonheur, `habitants × (bonheur − 40 %) / 64`
    millièmes de point par passe (5 000 habitants à 50 % : ≈ 125 points par
    jour ; à 70 % : ≈ 375) ;
  - un par tranche de 50 m de route au-delà du record de longueur ;
  - le premier bâtiment de chaque service : 10 points, plus un par 1 000 $
    de son coût (une seule fois par genre).
  Démolir puis reconstruire ne rapporte rien (records).
- 20 paliers après la fondation, de 100 à 115 000 points (Hamlet, Small
  Village… Megalopolis) ; primes de 5 000 $ à 500 000 $ ; permis de
  parcelles cumulés de 1 à 50 (les 16 parcelles de départ en plus). Une
  ville de démo de 28 700 habitants serait au palier 14.
- Déblocages (`ServiceKind::milestone`, `road_milestone`, `Feature`) :
  - fondation : chemin, rue, sens unique d'une voie ; petite centrale à
    charbon, éolienne, transformateur ; château d'eau, pompes, sortie
    d'égout ; zonage, terrassement, peinture ;
  - 1 : achat de parcelles, sens unique à deux voies, clinique, cimetière,
    décharge ;
  - 2 : impôts, ronds-points, avenue, écoles primaire et secondaire, petite
    caserne ;
  - 3 : lignes haute tension, poste de police, petit parc, aire de jeux ;
  - 4 à 15 : le reste du catalogue (boulevard au 4, hôpital et barrages au
    6, autoroutes, haute école et centrale au gaz au 8, grand boulevard et
    hôtel de ville au 9, université au 11, centrale nucléaire au 15).
- Une commande verrouillée est refusée par la simulation
  (`CommandError::Locked { milestone }`, « Unlocks at milestone 3 »), donc
  aussi au rejeu ; l'achat d'une parcelle sans permis aussi
  (`LandError::NoPermit`).
- Qui a des paliers : les grandes cartes neuves. Le scénario active les
  paliers (`Command::SetProgression`) après son autoroute de départ, qui ne
  rapporte rien. « Everything unlocked » sur l'écran de nouvelle partie
  (scénario suffixé `:free`), la démo, les scénarios de test et les parties
  d'avant les règles 13 ont tout dès le départ.
- Interface : bloc « Milestone » dans la barre du haut (nom et jauge des
  points), qui ouvre le panneau des paliers (points, permis, paliers
  suivants avec seuil et prime, déblocages du prochain) ; boutons des outils
  verrouillés grisés, avec le palier dans l'infobulle et dans le fil au clic ;
  bandeau « Milestone reached » avec la prime et les déblocages.
- Captures : `CITYMAYOR_PANEL=progression`, `CITYMAYOR_BANNER=2` (bandeau
  du palier 2 permanent), `CITYMAYOR_MENU=services` ou `roads` (sous-menu
  ouvert), avec `CITYMAYOR_NEWGAME=valley:3:1024`.
- Pas encore : pas de densités de zones à débloquer (le zonage n'a qu'une
  densité) ; ni politiques ni emprunts ; le premier bâtiment d'un genre
  reste acquis même s'il est annulé (au plus ≈ 2 000 points sur toute la
  partie).

## Lot 12 : arbre de développement (fait, règles 14)

Dans CS2, les paliers donnent des points de développement à dépenser dans
un arbre par famille de services : le premier étage vient avec la famille,
les suivants coûtent de plus en plus de points, et certaines branches
demandent le nœud d'avant [11].

- `ServiceKind::node` : 22 bâtiments de base (un ou plusieurs par famille :
  écoles primaire et secondaire, clinique, cimetière, petite caserne, poste
  de police, aide sociale, bureau de poste, antenne radio, petite centrale
  à charbon, éolienne, transformateur, eau et égouts de base, décharge,
  dépôt et gare de bus, entretien des routes, petit parc, aire de jeux)
  viennent avec leur palier. Les 34 autres sont des nœuds de 1 à 8 points,
  dont 8 avec un parent (université après haute école, prison après
  quartier général, nucléaire après centrale au gaz, métro après tram…).
- Points : `MILESTONE_POINTS`, de 1 à 10 par palier, 110 en tout ; l'arbre
  entier en coûte 107. Il faut donc choisir pendant presque toute la
  partie (palier 9 : 25 points pour une vingtaine de nœuds ouverts).
- Un nœud s'achète (`Command::DevelopService`) si son palier
  (`ServiceKind::milestone`, lot 11) est atteint, son parent acheté et les
  points suffisants ; sinon `CommandError::Tree(TreeError)`. Poser un
  service pas encore acheté est refusé (`CommandError::Undeveloped`).
- Règles 13 : paliers sans arbre (les parties du lot 11 se rejouent à
  l'identique) ; sans paliers, rien à acheter.
- Interface : bouton « Development » dans la barre du haut (points
  disponibles), qui ouvre l'arbre : une ligne par famille, un bouton par
  nœud avec son prix (bleu : acheté ; grisé : palier, parent ou points qui
  manquent, expliqués dans l'infobulle). Un service à acheter est grisé dans
  le menu des services ; un clic ouvre l'arbre. Le panneau des paliers et
  le bandeau montrent les points gagnés. Échap ferme l'arbre.
- Captures : `CITYMAYOR_PANEL=development`, `CITYMAYOR_XP=7200` (points
  d'expansion offerts au départ, hors journal).
- Pas encore : pas d'améliorations de bâtiments (extensions) ni de
  politiques dans l'arbre ; on ne revend pas un nœud.

## Sources

1. Paradox, « Electricity & Water » (CS2) :
   https://www.paradoxinteractive.com/games/cities-skylines-ii/features/electricity-water
2. Colossal Order, journal de développement nº 6, électricité et eau :
   https://colossalorder.fi/news/development-diary-6-electricity-water/
3. Neowin, résumé du journal sur l'électricité et l'eau :
   https://www.neowin.net/news/cities-skylines-2-has-big-electricity-and-water-management-upgrades/
4. Shacknews, exporter l'électricité :
   https://shacknews.com/article/137560/export-electricity-cities-skylines-2
5. Stealth Optional, pollution de l'eau :
   https://stealthoptional.com/guides/cities-skylines-2-water-pollution/
6. GamesRadar, guide de la pollution :
   https://www.gamesradar.com/cities-skylines-2-pollution-guide
7. gameplay.tips, guide de la pollution ; PC Gamer, correctif sur la
   pollution :
   https://gameplay.tips/guides/cities-skylines-ii-pollution-guide.html ,
   https://pcgamer.com/games/city-builder/the-latest-cities-skylines-2-patch-addresses-homelessness-and-pollution-issues-in-an-already-fraught-election-year
8. Paradox, « City Services, Districts & Policies » (CS2) :
   https://www.paradoxinteractive.com/games/cities-skylines-ii/features/city-services-districts-policies
9. PCGamesN, quartiers de CS2 :
   https://www.pcgamesn.com/cities-skylines-2/districts
10. Bloxodes, bâtiments de services de CS2 :
    https://bloxodes.com/wiki/cities-skylines-ii/service-buildings
11. Colossal Order, « Development Diary #10: Game Progression » (CS2) :
    https://colossalorder.fi/news/development-diary-10-game-progression/
12. Dexerto, paliers de CS2 et leurs déblocages :
    https://www.dexerto.com/gaming/cities-skylines-2-milestones-explained-all-rewards-2348210/
