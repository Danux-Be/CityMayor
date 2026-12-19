# Routes, étape 2 : étude

But : un outil de route du niveau de Cities: Skylines II. On trace juste du
premier coup, on choisit la hauteur, on règle les carrefours, et la voirie
coûte et s'use. Six lots, dans l'ordre fixé le 2026-12-02 (R1 à R6).

## Ce que disent les sources

- **Outil.** Cinq modes : droit, courbe, continu, quadrillage et
  remplacement. Il y a aussi le mode parallèle, qui pose une route à côté
  d'une autre. Les accroches se règlent une à une : géométrie existante,
  guides, angles droits, longueurs, grille du zonage, courbes de niveau. Le
  tracé affiche des guides chiffrés : angle, longueur, pente et coût.
- **Hauteur.** Un réglage d'élévation (Page précédente / suivante) lève la
  route en viaduc ou la descend. Sous le sol, elle passe d'abord en
  tranchée, puis en tunnel. Les améliorations ajoutent murs de soutènement,
  quais, murs antibruit, arbres, pelouse et éclairage.
- **Remplacement.** Il change le type ou ajoute une amélioration sans
  détruire les bâtiments riverains. C'est payant.
- **Carrefours.** Un outil pose ou retire feux et stops, et supprime des
  passages piétons ou des mouvements tournants (interdictions de tourner).
- **Entretien.** Les routes s'usent avec le trafic. Le dépôt d'entretien
  les répare, et une route en bon état et éclairée a moins d'accidents.
- **Autoroutes.** Échangeurs préfabriqués (trèfle, losange, rond-point),
  voies d'accélération et de décélération.

## Ce que CityMayor a déjà

| Sujet | Aujourd'hui | Manque |
|---|---|---|
| Tracé | Droit (continue depuis l'arrivée), courbe en trois clics, rond-point en un clic | Mode continu lisse, quadrillage, parallèle, remplacement |
| Accroches | Nœuds à 7 m, axe d'une route (carrefour en T), bord de trottoir pour le zonage | Angles (15°, 90°), longueurs rondes, alignements, prolongements, guides affichés |
| Annulation | `History` (terrain, peinture, zonage), prévue pour les routes (`history.rs`) | Segments créés, démolis ou remplacés |
| Hauteur | Calculée au rendu (`profile.rs`) : pont au-dessus de 4,5 m, tunnel sous 6 m, tranchée sinon ; autoroutes au-dessus des rues | Hauteur voulue, dans la simulation et la sauvegarde ; murs, quais |
| Types | 10 au catalogue (chemin, rue, sens uniques, avenue, boulevards, autoroutes, bretelle) | Asymétriques, ruelle, impasse à raquette, stationnement, arbres, cyclable, voie de bus, antibruit |
| Carrefours | Régime choisi au rendu (priorité, stop, cédez, feux) d'après les routes ; horloge des feux et feux piétons | Choix du joueur, voies de tourne, interdictions ; effet dans la simulation du trafic |
| Autoroute | Traversante des grandes cartes, échangeurs en trèfle et losange (règles 24) | Échangeurs posables par le joueur, voies d'accélération |
| Économie | Entretien forfaitaire par segment (150 c), chantier qui dure | Coût au mètre selon le type, entretien au mètre, usure, dépôt d'entretien |

## Architecture proposée

- **Accroches et guides (R1).** Tout reste dans `city_ui::tools`, qui
  est déjà sans moteur. Une fonction `snap_road(world, from, cursor, options)`
  renvoie le point retenu et la liste des guides : angle, longueur,
  alignement. Le viewer dessine ces guides et le HUD affiche les chiffres.
  La simulation ne change pas.
- **Annulation des routes (R1).** Une variante `Change::Roads` porte les
  segments créés, démolis et remplacés, ainsi que les nœuds. Elle a ses
  deux bras dans `can_revert` / `revert`. On n'annule qu'une route sans
  bâtiment construit depuis le geste. Règles 28.
- **Remplacement (R1).** Une nouvelle commande `ReplaceRoad { segment, spec }`
  garde les nœuds et le tracé. Les parcelles se redécoupent, mais les
  bâtiments bâtis restent tant qu'ils tiennent dans l'emprise.
- **Hauteur (R2).** Une altitude voulue par nœud (`Option<Fixed>`, relative
  au sol) est stockée dans la simulation. `profile.rs` la respecte et ne
  garde son calcul automatique qu'entre deux nœuds sans consigne. Pont,
  tunnel et tranchée restent déduits, mais sont forcés quand le joueur
  l'exige. Murs de soutènement et quais sont modélisés dans Blender.
- **Catalogue (R4).** `RoadSpec` reçoit un profil en travers plus riche :
  voies par sens asymétriques, bande de stationnement, alignement d'arbres,
  piste cyclable, voie de bus et largeur de trottoir. Le catalogue passe à
  une vingtaine de types, plus des améliorations posées par remplacement.
- **Carrefours (R5).** Le régime de chaque entrée passe dans la
  simulation (`JunctionControl` par nœud et par bras, réglé par commande).
  Le rendu ne fait plus que le lire. Le trafic (A\*) compte le temps
  d'attente selon le régime. Les voies de tourne s'ajoutent au profil,
  avec un marquage en flèches.
- **Économie (R6).** Le coût au mètre selon le type (et la hauteur : pont,
  tunnel) est débité à la pose et rendu à l'annulation. L'entretien se
  compte au mètre. Une usure par segment suit la charge du trafic ; un
  dépôt d'entretien (service existant, famille voirie) la répare. La
  chaussée usée se voit (fissures, rapiéçages) et freine le trafic.

## Découpage en lots

| Lot | Contenu | Règles | On valide sur |
|---|---|---|---|
| R1 (fait) | Outil précis : accroches (angles, longueurs, alignements, prolongements), guides chiffrés, quadrillage, parallèle, remplacement, annulation des routes | 28 | Un quartier tracé au cordeau ; une rue remplacée sans démolir ; un geste annulé |
| R2 (fait) | Hauteur choisie : élévation au clavier, ponts et tunnels voulus, tranchées, murs de soutènement, quais | 29 | Un saut-de-mouton, un tunnel sous une colline, un quai le long du fleuve |
| R3 (fait) | Autoroutes : échangeurs préfabriqués posables (trèfle, losange, demi-trèfle), voies d'accélération et de décélération | 30 | Un échangeur posé sur l'autoroute traversante |
| R4 | Catalogue : asymétriques, ruelle, impasse à raquette, stationnement, arbres, trottoirs larges, cyclable, voie de bus, antibruit | 32-33 | Une rue de chaque type, vue de près |
| R5 | Carrefours réglables : feux, stops, cédez, passages piétons, voies de tourne, interdictions, effet sur le trafic | 34-35 | Un carrefour encombré dégagé par des feux et une voie de tourne |
| R6 | Économie : coût au mètre, entretien par type, usure, dépôt d'entretien | 36-37 | Budget de la démo comparé ; une avenue usée puis réparée |

Chaque lot qui change la simulation prend un numéro de règles. Les parties
enregistrées avant gardent leur comportement au rejeu.

## Lot R1 en détail

R1 se livre en trois parties :
- **R1a** : accroches et guides (interface seule) ;
- **R1b** : modes continu, quadrillage et parallèle ;
- **R1c** : remplacement et annulation des routes (règles 28).

- **Accroches**, activables une à une dans un menu près de la barre
  d'outils (Maj : les couper le temps du geste) :
  - nœuds existants et axe des routes (déjà là) ;
  - angle par pas de 15° par rapport au tronçon précédent ou à la route
    accrochée (90° marqué) ;
  - longueur par pas de 8 m (la tuile) ;
  - alignement sur le prolongement d'une route ou d'un nœud voisin ;
  - grille de 8 m alignée sur le quadrillage le plus proche.
- **Guides** : ligne pointillée d'alignement, arc d'angle avec sa valeur,
  longueur, pente et coût (estimé ; débité au lot R6) près du curseur.
- **Modes** :
  - continu : courbe lisse qui suit le curseur ;
  - quadrillage : un rectangle glissé, rues tous les N m ;
  - parallèle : copie décalée d'une route, à la distance choisie.
- **Remplacement** : un clic sur une route avec un autre type ; le tracé et
  les carrefours restent.
- **Annulation** (Ctrl+Z) : routes posées, démolies, remplacées ; refusée
  si un bâtiment s'est construit dessus depuis.

## Ce que fait R1a : accroches et guides

- Une route droite s'accroche à l'angle par pas de 15° (à 4° près). La
  référence est le tronçon précédent, la route d'où elle part, ou l'axe
  des x. La longueur s'accroche par pas de 8 m.
- **Alignement** : à 3 m près, l'arrivée se pose sur le prolongement ou
  la perpendiculaire d'un bout de route voisin (400 m alentour). Combiné à
  l'angle, c'est le croisement des deux.
- **Grille** (coupée par défaut) : le départ se pose sur les coins de
  tuile ; l'arrivée aussi quand l'angle est libre.
- Nœuds et routes proches gardent la priorité (carrefours).
- **Maj** enfoncée : tracé libre.
- Quatre boutons du sous-menu des routes allument ou coupent chaque
  accroche.
- Guides en blanc au-dessus du fantôme : arc de l'angle et tirets de
  l'alignement.
- L'infobulle affiche l'angle et la pente du terrain d'un bout à l'autre.
- Aucune règle de simulation ne change : la simulation reçoit des points
  déjà accrochés.

## Ce que fait R1b : modes continu, quadrillage et parallèle

- L'outil de route a cinq modes : droit, courbe, continu, quadrillage,
  parallèle.
- **Continu** : un clic par tronçon, chacun part dans l'axe du précédent.
  Depuis un bout de route, le premier part dans l'axe de cette route ;
  sinon il est droit.
- **Quadrillage** : un coin, puis le premier côté (avec les accroches),
  puis la profondeur, arrondie à l'écart choisi. Une commande par rue ;
  la simulation fait les carrefours aux croisements. 40 rues au plus.
- **Parallèle** : un clic à côté d'une route en pose une copie de ce
  côté, au type choisi, à l'écart choisi d'axe à axe. Elle est refusée si
  les emprises se touchent. Un tiret montre l'écart.
- Écarts proposés : 24, 48, 72 et 96 m.
- Aucune règle de simulation ne change.

## Ce que fait R1c : remplacement et annulation (règles 28)

- **Annulation** : poser, démolir ou remplacer une route, poser un
  rond-point ou un quadrillage, est un geste que Ctrl+Z (ou le bouton
  « Undo » du sous-menu des routes) défait. Un quadrillage entier est un
  seul geste (commande `BuildRoadGrid`).
- `Change::Roads` garde, pour chaque segment et chaque nœud touché, sa
  valeur avant et après (`RoadChange`, relevé par `RoadNetwork::mark` puis
  `changes_since`). Une rue coupée par un croisement retrouve son id.
- L'annulation est refusée si le réseau a bougé depuis sur ce que le geste
  a touché (rails de tram posés, autre geste), ou si un bâtiment commencé
  depuis est desservi par une route neuve du geste. Les bâtiments qu'une
  route neuve avait renversés ne reviennent pas.
- **Remplacement** : sixième mode de l'outil (« Replace »). Un clic sur une
  route lui donne le type choisi (commande `ReplaceRoad`) ; tracé, nœuds
  et carrefours restent. Les parcelles se redécoupent, les bâtiments qui
  tiennent restent. Refusé : même type, autoroute (avant ou après), anneau
  de rond-point, ou route plus large qui mordrait sur un service.
- Les bâtiments livrés tout de suite (sans chantier) sont datés, pour la
  règle d'annulation.
- Avant les règles 28 : pas d'annulation des routes, pas de remplacement,
  un quadrillage reste une commande par rue.

## Lot R2 en détail

R2 se livre en deux parties :
- **R2a** : hauteur voulue (simulation, outil, profil en long), règles 29 ;
- **R2b** : murs de soutènement, quais, piles et portails de tunnel (rendu).

## Ce que fait R2a : hauteur voulue (règles 29)

- Chaque nœud porte une hauteur voulue au-dessus du sol (`RoadNode::elevation`,
  de −20 à +20 m). Une route est interpolée entre ses deux nœuds ; une
  coupe (croisement, raccord en T) prend la hauteur du point coupé.
- **Outil** : Page précédente / suivante, ou les boutons « Raise » et
  « Lower » du sous-menu des routes, par pas de 2,5 m. Un bout posé sur un
  nœud existant garde sa hauteur : partir du bout d'une rue au sol avec une
  hauteur choisie fait une rampe. Une rampe trop raide (6 % pour une rue,
  4,5 % pour une autoroute, 9 % pour un chemin) est refusée. L'infobulle
  donne la hauteur.
- **Croisements** : à 5 m d'écart de hauteur ou plus, deux routes se
  croisent sans carrefour (saut-de-mouton), et un bout ne se raccorde pas
  en T au milieu d'une route d'une autre hauteur.
- **Riverains** : au-delà de 4 m au-dessus ou au-dessous du sol, une route
  ne dessert pas les parcelles. Sous 6 m, en tunnel, elle ne prend pas de
  place en surface et passe sous les services.
- **Rendu** : le profil en long vise le sol plus la hauteur voulue ; pont,
  tranchée et tunnel en découlent comme avant.
- La commande `BuildRoadAt` porte les deux hauteurs ; à hauteur nulle,
  l'outil envoie toujours `BuildCurve`. Avant les règles 29, la hauteur
  est ignorée.

## Ce que fait R2b : ouvrages (rendu)

Rien ne change dans la simulation : les parties se rejouent à l'identique.

- **Murs de soutènement** : une route posée avec une hauteur voulue (un
  bout au moins) est bordée de murs au lieu de talus. En remblai, le mur
  descend sous le terrain et porte un garde-corps plein au-delà de 1,2 m ;
  en déblai, il retient le sol et le dépasse de 0,5 m. Le terrain n'est
  plus remblayé sous ces routes, et la plateforme de déblai se réduit à
  1,5 m. Les routes au sol gardent leurs talus.
- **Quais** : là où le bord d'une route au sol donne sur l'eau, un
  parement de pierre descend sous la surface, avec un couronnement et un
  bollard tous les 16 m. Sous le niveau de la mer, le terrain n'est plus
  remblayé le long des routes.
- **Culées** : un voile en travers sous le bout du tablier, là où un pont
  quitte le sol.
- **Piles** : une pile qui tomberait sur une autre route au sol glisse le
  long du pont (jusqu'à 15 m) ; sinon, on s'en passe. Les viaducs du rail
  suivent la même règle.
- **Portails de tunnel** : déjà dessinés là où le tunnel débouche ; une
  rampe et son tunnel ne se fusionnent en un seul ruban que s'ils sont tous
  deux murés, pour que le portail tombe au bon endroit.
- **Test d'outils** : étapes 35b (vue sous le viaduc) et 36 à 39 (rampe à
  −7,5 m, tunnel, sortie).
- **Bâtiments sous un viaduc** : déjà réglé par le redécoupage des
  parcelles. Une parcelle dont la façade est traversée par une route, viaduc
  compris, perd son bâtiment. Vérifié d'aplomb dans le test d'outils : les
  immeubles longent le viaduc sans passer dessous.

## Lot R3 en détail

R3 se livre en deux parties :
- **R3a** : échangeurs posables (trèfle, losange, demi-trèfle), règles 30 ;
- **R3b** : voies d'accélération et de décélération.

## Ce que fait R3a : échangeurs posables (règles 30)

- **Géométrie partagée** : `sim_core::interchange` décrit les trois
  échangeurs dans un repère local (le long de l'autoroute, en travers).
  La génération des grandes cartes (`render/motorway.rs`) s'en sert aussi :
  ses plans sont restés identiques, commande pour commande.
- **Outil** : trois boutons dans le sous-menu des routes (« Cloverleaf
  interchange », « Diamond interchange », « Half-cloverleaf
  interchange »). Le curseur vise une chaussée d'autoroute ; l'outil
  cherche sa jumelle en sens inverse (8 à 40 m de côté), s'aligne sur
  elle et pose l'échangeur au milieu, quel que soit l'écart des chaussées.
  Le fantôme montre l'avenue et les bretelles, et l'infobulle donne leur
  longueur.
- **Refus** : pas d'autoroute sous le curseur, une seule chaussée, un
  virage sous les bretelles, ou un autre échangeur trop près. Les deux
  derniers dessinent l'échangeur en rouge.
- **Un seul geste** : la commande `BuildRoads` (journal `roads`) pose
  l'avenue puis les bretelles ; un Ctrl+Z retire le tout.
- **Simulation** : une bretelle coupe désormais une chaussée d'autoroute
  ou une rue pour s'y brancher en T. Avant les règles 30, elle restait à
  côté, comme toute route de la classe autoroute. L'avenue
  passe sous l'autoroute sans carrefour, comme sur les grandes cartes.
- **Test d'outils** : `CITYMAYOR_TOOLTEST=echangeurs` ouvre une carte plate
  de 1,6 km avec une autoroute à chaussées séparées. Elle pose les trois
  échangeurs, montre un refus trop près, puis annule le dernier ; deux vues
  d'aplomb montrent les voies d'accélération du losange (R3b), deux vues
  rapprochées ses musoirs.

## Ce que fait R3b : voies d'accélération et de décélération (règles 31)

- **Simulation** : sur une route de la classe autoroute (chaussée ou
  bretelle), on s'insère et on sort sans pénalité de carrefour. Les
  échangeurs coupent les chaussées à chaque bretelle : avant, le trafic qui
  restait sur l'autoroute payait 4 s par bretelle. Les rues gardent leur
  pénalité ; avant les règles 31, rien ne change.
- **Rendu** : au musoir d'une bretelle, la chaussée d'en face reçoit une
  voie en plus, côté bretelle : en amont d'une sortie (décélération), en
  aval d'une entrée (accélération). 150 m dont 60 m de biseau, raccourcie
  si le tronçon est court ; la bande d'arrêt, la glissière et le talus
  suivent la voie. La ligne de rive devient discontinue le long de la voie,
  et une nouvelle rive borde la voie. Côté bretelle, la voie s'évase
  jusqu'au bord de la bretelle, qui s'en détache : rive, glissière et talus
  rejoignent les siens, et sa ligne intérieure part de la rive de la
  chaussée en V (musoir).
- **Conduite** (rendu des véhicules) : une voiture qui va prendre une
  sortie se range d'avance dans la voie du côté de la bretelle. Au musoir,
  la courbe de raccord ne recule plus jusqu'à une bordure de carrefour qui
  n'existe pas : elle partait du milieu de la chaussée, d'où un coup de
  volant. Le test `cars_drive_every_interchange_movement` fait rouler une
  voiture sur les dix mouvements de chaque échangeur.
- **Vidéo de conduite** : `CITYMAYOR_DRIVE=dossier` (avec
  `CITYMAYOR_HOUR=11`) enregistre, à 30 i/s, une voiture suivie par
  mouvement sur la carte des trois échangeurs.

## Lot R4 en détail

R4 se livre en trois parties :
- **R4a** : profil en travers et catalogue (règles 32) ;
- **R4b** : effets en simulation (règles 33) ;
- **R4c** : impasses à raquette (rendu seul).

- **Profil en travers.** `RoadSpec` reçoit `features` (`RoadFeatures`,
  un jeu de drapeaux) : stationnement, arbres, trottoirs larges, piste
  cyclable, voie de bus, murs antibruit, ruelle. Le journal range les
  drapeaux dans le champ de la classe (`classe + drapeaux × 256`) : les
  anciennes parties se relisent sans changement. L'emprise
  (`RoadSpec::reach_m`, `roads::Profile`) les compte, du centre vers
  l'extérieur :
  - voies ;
  - stationnement (2,2 m) ;
  - piste cyclable (1,8 m) ;
  - bordure ;
  - trottoir (+2 m s'il est large), avec fosses d'arbres côté bordure.

  La voie de bus ne s'ajoute pas : c'est la voie de droite, peinte en
  rouge. Les murs antibruit (autoroutes) montent au bord des bandes
  d'arrêt. Une ruelle a des voies de 2,5 m, un trottoir de 1 m, et roule
  à 30 km/h.
- **Asymétriques.** Une rue à double sens peut avoir plus de voies dans
  un sens (avenue 2+1). Les voies se centrent sur l'axe, comme au sens
  unique.
- **Catalogue.** Une vingtaine de types, rangés par famille (chemins et
  rues, avenues, boulevards, autoroutes). Le menu des routes montre les
  familles, puis les types de la famille choisie. Les nouveaux types se
  débloquent avec les paliers de leur famille. On passe d'un type à
  l'autre avec le mode Remplacer (R1c), sans démolir.
- **Règles 32.** Avant les règles 32, une route avec des drapeaux est
  refusée. Après, l'emprise plus large redécoupe les parcelles comme
  pour tout autre type.
- **R4b (règles 33).** Effets en simulation :
  - les bus roulent à vitesse libre sur une voie de bus ;
  - le stationnement freine la rue (-10 km/h) et aide les commerces
    riverains ;
  - les arbres baissent un peu la pollution et le bruit, et montent la
    valeur du sol ;
  - les murs antibruit coupent le bruit de l'autoroute derrière eux ;
  - une piste cyclable retire une part des trajets courts en voiture.
- **R4c.** Une rue en impasse se termine en raquette (anneau de
  retournement planté au centre). Les voitures y font demi-tour.
- **On valide sur** : une carte « rues » avec une rue de chaque type,
  vue de près ; les parcelles riveraines suivent la nouvelle emprise.

## Ce que fait R4a : profil en travers et catalogue (règles 32)

- **Données** : `RoadSpec` porte `features` (`RoadFeatures`). Le journal
  range les drapeaux au-dessus de la classe : les anciennes parties se
  relisent sans changement. Avant les règles 32, une route posée perd ses
  drapeaux.
- **Catalogue** : 22 types, en quatre familles. Le menu des routes montre
  les familles, puis les types de la famille choisie. Les échangeurs
  restent avec les autoroutes. Nouveaux types :
  - ruelle ;
  - rues plantée, à stationnement, cyclable, commerçante (trottoirs larges
    et arbres) ;
  - avenue 2+1 (zone hachurée au centre, emprise symétrique) ;
  - avenues plantée avec stationnement, à voies de bus, cyclable ;
  - boulevard à voies de bus et pistes cyclables ;
  - autoroute et chaussée bordées de murs antibruit.

  Les paliers suivent la famille : rien ne change pour les dix types
  d'avant.
- **Emprise** : stationnement (2,2 m) et piste cyclable (1,8 m) entre les
  voies et la bordure, trottoir large (+2 m), ruelle (voies de 2,5 m,
  trottoir de 1 m). `RoadSpec::reach_m` et `roads::Profile` comptent
  pareil : les parcelles riveraines reculent d'autant.
- **Rendu** (`roads::cross_section`) :
  - places de stationnement tous les 5,5 m ;
  - piste verte bordée d'une ligne ;
  - voie de droite rouge pour les bus, avec un cadre tous les 40 m ;
  - arbres d'alignement tous les 9 m, entre lampadaires et bancs (nouvelle
    pièce `sol.arbre_rue_*` du kit Blender) ;
  - murs antibruit de 4 m au-delà des glissières, qui suivent les voies
    d'accélération.
- **Test d'outils** : `CITYMAYOR_TOOLTEST=rues` ouvre une carte avec une
  rue de chaque type, croisées par une avenue. Il photographie chaque type
  de près, puis les carrefours.

## Ce que fait R4b : effets du profil en travers (règles 33)

Le réseau porte un drapeau `profile_effects`, levé à partir des règles 33,
comme `free_merges` pour les règles 31 ; une partie plus ancienne rejoue
donc sa ville à l'identique.

- **Stationnement.** Les voitures y roulent 10 km/h moins vite (20 km/h
  au moins), et le bus aussi hors de sa voie (`traffic::car_kph`). Une
  case de commerce le long de la rue, ou voisine, gagne 0,05 de valeur.
- **Voie de bus.** Les voitures perdent une voie par sens, s'il leur en
  reste une : la saturation monte d'autant. Le bus y garde sa vitesse et
  n'attend pas aux carrefours (`BUS_JUNCTION_MS` ôté), donc ses lignes
  vont plus vite et attirent plus de voyageurs.
- **Piste cyclable.** Sur un trajet de moins de 4 km dont la moitié au
  moins suit des pistes, une part des automobilistes prend le vélo :
  30 % fois la part de piste. Les cyclistes ne chargent pas la route ;
  la légende du trafic les compte (`Traffic::cyclists`).
- **Arbres.** La case de la rue et ses voisines perdent un quart du bruit
  et gagnent 0,06 de valeur du sol.
- **Murs antibruit.** Le bruit d'une tuile d'autoroute murée ne passe
  qu'au quart chez les voisins ; la route elle-même reste bruyante.
- **Marques par tuile.** `RoadNetwork::feature_tiles` marque les tuiles
  (arbres, mur, stationnement) ; le monde la refait avec la charge du
  trafic, et le bruit comme la valeur du sol la lisent.
- **Tests.** `street_profiles_slow_cars_take_lanes_and_bring_bikes`
  (trafic) et `trees_and_noise_walls_quiet_the_street_from_rules_33`
  (monde).

## Ce que fait R4c : raquettes au bout des impasses

Rendu seul, sans règles nouvelles : une partie ancienne voit ses impasses
s'arrondir, sa simulation ne change pas.

- **Où.** Au bout d'une rue qui ne rejoint rien (nœud d'un seul bras) :
  rue ouverte, à double sens et trottoirs, au sol, sans murs, au moins
  deux fois plus longue que le rayon. Pas de raquette s'il passe une autre
  route à portée du cercle (`roads::cul_de_sacs`).
- **Forme.** Chaussée en disque de rayon `demi-largeur + 6 m` (9 m au
  moins), posé au-delà du bout de la rue et tangent à ses bords : la
  chaussée et les trottoirs se raccordent sans marche, et les parcelles
  riveraines ne sont pas touchées. Trottoir en couronne avec sa bordure,
  sauf à l'embouchure ; talus jusqu'au sol ; îlot central en pelouse
  bordée, planté d'un arbre de rue.
- **Sol.** Le sol est creusé sous la raquette comme sous l'îlot d'un
  rond-point (`RoadCarve`), à la hauteur du bout de la rue, avec une
  marge d’une diagonale de tuile (le sol est interpolé entre sommets).
- **Voitures.** Les trajets vont de parcelle à parcelle et ne
  s'engagent pas au-delà de la dernière : la raquette n'en voit pas
  passer, rien à changer dans leur conduite.
- **Test.** `dead_end_streets_get_a_turning_circle` ; le test d'outils
  `rues` ajoute deux vues : `r97-raquette` (de près) et `r98-raquettes`
  (le bout des rangées).

## Lot R5 en détail

R5 se livre en deux parties :
- **R5a** : régime réglable par carrefour et attente selon le régime
  (règles 34) ;
- **R5b** : voies de tourne et interdictions de tourner (règles 35). La
  zone hachurée de l'avenue 2+1 y devient une voie de tourne à gauche.
  R6 passe aux règles 36.

## Ce que fait R5a : carrefours réglables (règles 34)

- **Données.** Le réseau garde un réglage par nœud (`JunctionSetting`) :
  un régime (`JunctionMode`) et les passages piétons, allumés ou non.
  Les régimes :
  - automatique : la règle d'avant (feux dès qu'une avenue ou un
    boulevard s'y croise, sinon priorité à l'axe le plus droit) ;
  - feux sur toutes les entrées ;
  - stop sur toutes les entrées ;
  - priorité à l'axe le plus droit, même entre avenues.
  Seuls les réglages autres que l'automatique sont gardés.
- **Commande.** `SetJunction { at, mode, crossings }` règle le carrefour
  le plus proche, à 16 m au plus : trois bras au moins, hors anneau de
  rond-point. Ailleurs, ou avant les règles 34, elle est refusée
  (`RoadError::NoJunction`).
- **Attente.** Après chaque balayage du trafic, chaque entrée de
  carrefour reçoit une attente selon son régime et la saturation des
  routes (`RoadNetwork::refresh_waits`) :
  - axe prioritaire : 1 s ;
  - cédez-le-passage : de 3 à 11 s selon la charge de l'axe prioritaire ;
  - stop : de 6 à 16 s (stop partout : selon la charge des autres bras) ;
  - feux : de 9 à 12 s selon la charge propre de l'entrée.
  Les feux coûtent donc à vide, mais gagnent dès que le trafic croisé
  est chargé. L'itinéraire (A\*) et le choix entre voiture, marche, bus
  ou taxi comptent cette attente au bout de chaque tronçon parcouru
  (`traffic::leg_ms`). Les nœuds de simple continuité ne coûtent plus
  rien (avant : 4 s partout).
- **Rendu.** `roads::controls` lit le régime du nœud : panneaux, feux et
  lignes au sol suivent, et les véhicules s'y arrêtent comme avant. Les
  passages piétons s'éteignent avec le réglage. La voirie se redessine
  quand un réglage change (`junctions_key` dans la signature).
- **Outil.** Le menu des ronds-points propose cinq boutons : quatre
  régimes et les passages piétons. Un anneau au sol montre le carrefour
  visé ; la bulle donne le réglage actuel et celui du clic.
- **Tests.** `junctions_are_set_from_rules_34_and_change_the_wait`
  (monde), régimes voulus dans `junction_controls_follow_the_roads` (rendu) ; le test
  d'outils `rues` ajoute `r95-stop-partout` et `r96-sans-passages`.

## Ce que fait R5b : voies de tourne et interdictions (règles 35)

- **Données.** `JunctionSetting` gagne deux réglages : voies de tourne
  (`turn_lanes`) et « interdit de tourner à gauche » (`no_left`). Le
  journal les garde dans le quatrième champ de « junction », devenu des
  drapeaux (passages piétons 1, voies de tourne 2, gauche interdite 4) :
  les sauvegardes des règles 34 se relisent telles quelles. Avant les
  règles 35, le monde efface ces deux réglages.
- **Mouvements.** Le réseau classe chaque passage d'un tronçon au
  suivant (`RoadNetwork::turn`) : tout droit, à droite, à gauche ou
  demi-tour, selon les directions des deux bouts au nœud. Le coût du
  mouvement (`movement_ms`) :
  - à gauche, attendre un trou dans le trafic d'en face (le bras le plus
    opposé) : de 2 à 8 s selon sa charge, de 1 à 5 s depuis une voie de
    tourne ;
  - à gauche là où c'est interdit : impossible ;
  - demi-tour : seulement au bout d'une impasse.
  Une voie de tourne tient sur une entrée qui a deux voies au moins, ou
  sur le sens léger d'une avenue 2+1, qui la prend dans sa zone hachurée.
  Sans voie de tourne (et sans interdiction), ceux qui tournent à gauche
  bloquent l'entrée : jusqu'à 3 s de plus selon sa charge.
- **Itinéraire.** À partir des règles 35, l'A\* suit les tronçons
  parcourus (segment et sens), plus les nœuds, pour compter chaque
  mouvement (`traffic::route_by_legs`). Interdire la gauche fait faire
  un détour : par le carrefour suivant, ou par un demi-tour au bout d'une
  impasse.
- **Rendu.** Deux flèches de tourne-à-gauche au sol sur la voie entrante
  la plus au centre ; sur une avenue 2+1, la zone hachurée s'arrête à
  35 m du carrefour et devient une poche, ouverte en tirets côté voies,
  avec sa flèche. Le panneau « interdit de tourner à gauche » (quatrième
  case de l'atlas `30_panneaux`, dos en aluminium pris dans le coin) se
  pose sous le stop ou le cédez-le-passage, sinon sur son propre poteau.
- **Outil.** Deux boutons de plus dans le menu des carrefours : voies de
  tourne et gauche interdite, chacun allume ou éteint le réglage. La
  bulle donne les deux réglages, avant et après le clic.
- **Tests.** `turn_lanes_and_left_turn_bans_from_rules_35` (monde :
  classement des virages, attentes, détour, règles 34 inchangées) ; le
  test d'outils `rues` ajoute `r92-gauche-interdite`,
  `r93-voies-de-tourne` et `r94-poche-2-1`.

## Lot R6 en détail

R6 se livre en deux parties :
- **R6a** : prix au mètre et entretien au mètre (règles 36) ;
- **R6b** : usure selon le trafic, dépôt d'entretien, chaussée usée
  visible et plus lente (règles 37).

## Ce que fait R6a : prix et entretien au mètre (règles 36)

- **Prix au mètre.** `RoadSpec::cents_per_m` : selon la classe (chemin
  3 $, rue 6 $, avenue 10 $, boulevard 14 $, autoroute 24 $), plus 2 $ par
  voie et le profil en travers (arbres 2 $, stationnement 1 $, vélo 1,50 $,
  bus 1 $, trottoirs larges 1,50 $, murs antibruit 8 $, ruelle −2 $). Une
  rue à deux voies coûte 10 $ le mètre.
- **Pont, tunnel.** `World::road_price_cents` regarde huit points le long
  de la route : au-dessus de 4 m de hauteur voulue, ou au-dessus de
  l'eau, le mètre coûte trois fois plus (pont) ; au-dessous de −4 m,
  quatre fois plus (tunnel).
- **Pose.** Chaque geste sur les routes (`road_gesture`) se paie : la
  valeur des segments après le geste, moins celle d'avant. Démolir ou
  déclasser ne rembourse rien ; prolonger ou couper une route ne coûte
  que le neuf. Sans l'argent, le geste est défait et refusé
  (`RoadError::InsufficientFunds`). L'annulation rend le prix payé.
- **Entretien.** Le budget du mois compte 1 % du prix de chaque route
  (`ROAD_UPKEEP_DIVISOR`), au lieu de 1,50 $ par segment.
- **Routes de la carte.** L'autoroute des cartes, la démo et les cartes
  de test sont posées sans payer (`SimConfig::road_prices`, commande
  `SetRoadPrices`, comme `SetRoadConstruction`).
- **Outil.** La bulle de pose donne le prix estimé, en rouge s'il dépasse
  les fonds. Elle reste dans l'écran, quelle que soit sa largeur.
- **Tests.** `roads_are_paid_by_the_metre_from_rules_36` (prix au sol et
  en pont, entretien, annulation, refus faute d'argent, règles 35
  inchangées).

## Ce que fait R6b : usure et dépôts d'entretien (règles 37)

- **Usure.** Le réseau garde l'usure de chaque segment, en millionièmes
  (`RoadNetwork::wear_ppm`). Toutes les 600 ticks (`wear::RoadWear`),
  chaque segment vieillit de 0,04 % par jour et s'use de 0,6 % par jour à
  pleine charge de trafic : une rue chargée est hors d'usage en un peu
  plus de cinq mois, une rue vide en sept ans.
- **Effets.** À partir de mi-usure, la chaussée ralentit les voitures et
  les bus, jusqu'à 30 % hors d'usage (`traffic::car_kph`) : les
  itinéraires l'évitent. La fiche d'une route donne son état et ce qu'il
  coûte en vitesse.
- **Coupes et remplacements.** Une route coupée par une autre garde son
  usure dans ses morceaux ; une route neuve, ou remplacée par un autre
  type, est à neuf.
- **Dépôts.** Le dépôt d'entretien des routes (service existant) répare,
  par la route jusqu'à 3 km, les segments usés à plus de 25 %, les plus
  usés d'abord, dans la limite de 2 km de chaussée par jour (il garde
  jusqu'à 4 km d'avance pour un long tronçon). Sans électricité, il ne
  sort pas. Il coûte 2 500 $ par mois.
- **Rendu.** Fissures à partir de 35 % d'usure, rapiéçages et fissures
  plus serrées à partir de 65 %, tirés par segment (la même route se
  dessine toujours pareil). La voirie se redessine quand un stade change
  (`wear_key` dans la signature).
- **Tests.** `roads_wear_with_age_and_traffic` et
  `depots_repair_the_most_worn_roads_in_range` (module `wear`),
  `roads_wear_from_rules_37_and_cut_pieces_keep_their_wear` (monde) ; la
  carte « rues » use la rue (rangée 2) et l'avenue (rangée 9) pour les
  captures `r03` et `r10`.

## Ce que fait R7 : ronds-points raccordés et réglables (règles 42)

- **Défaut corrigé.** Avant les règles 42, un rond-point posé sur un
  carrefour ajoutait son anneau sans toucher aux routes : elles
  traversaient l'îlot, sans branche sur l'anneau.
- **Raccordement** (`RoadNetwork::place_roundabout`). Chaque route au sol
  qui croise le cercle de l'axe y est coupée (dichotomie sur la courbe).
  Ses bouts intérieurs disparaissent, avec le carrefour remplacé, et son
  bout extérieur devient un nœud de l'anneau.
  - Des nœuds de remplissage aux multiples de 45°, sauf à moins de 25°
    d'une branche, gardent chaque arc sous 90°.
  - Chaque arc est une cubique de poignée `4/3·tan(Δθ/4)·r`, calculée par
    demi-angles et racines carrées en virgule fixe (déterministe).
  - Les nœuds sont ordonnés par pseudo-angle, sans trigonométrie.
  - Ponts et tunnels passent sans être touchés.
  - Refus (`error-road-roundabout-blocked`) : un autre rond-point trop
    proche, une voie rapide au sol, ou deux branches à moins de 6 m. Un
    refus ne laisse aucune route coupée.
- **Réglages.**
  - Rayon de 8 à 48 m : cinq tailles proposées (Ø 20 à 80 m), ou taille
    libre (clic au centre, puis au bord, rayon arrondi au mètre). Le
    rayon ne descend pas sous la demi-largeur de la chaussée plus un îlot
    de 3 m.
  - Une à trois voies (`roundabout_spec`, rue à 40 km/h).
  - Îlot (`RoundaboutIsland`, 8e champ du journal) : pelouse, massifs
    fleuris, bosquet, fontaine, monument (obélisque), îlot franchissable
    (dôme pavé peint, bordure basse).
- **Outil.**
  - Un clic à moins de 16 m d'un carrefour centre le rond-point dessus ;
    près d'une route, sur son axe.
  - Le fantôme est le rond-point posé sur une copie du réseau, tel qu'il
    sera raccordé. Refusé, l'anneau seul s'affiche en rouge.
  - La bulle donne le diamètre extérieur, la longueur de l'anneau et les
    voies.
- **Règles 41 et avant** : l'anneau seul, comme avant.
- **Tests.**
  - Module `roundabout_tests` du monde :
    - carrefour en croix (quatre branches, l'anneau suit le cercle à 1 %,
      un itinéraire passe par l'anneau) ;
    - routes de biais et rue qui finit dans le cercle ;
    - refus ;
    - annulation ;
    - règles 41.
  - `a_roundabout_centres_on_a_junction_and_takes_a_free_size` (outil).
  - Test d'outils `CITYMAYOR_TOOLTEST=ronds-points` : un rond-point par
    îlot, posé sur une carte de carrefours, un refus, puis chacun de près.

## Points d'attention

- **Déterminisme.** Accroches et guides sont dans l'interface. La
  simulation ne reçoit que des points déjà accrochés, comme aujourd'hui.
- **Performances.** Le remplacement et l'annulation déclenchent la même
  reconstruction qu'une pose : le lot B4b l'a ramenée à une image de 60 ms.
  Le redécoupage local des parcelles en serait la suite.
- **Hauteur et sauvegardes.** Une altitude voulue dans la simulation
  change les tracés ; les parties en règles 28 et avant gardent le calcul
  automatique.

## Sources

- [Paradox : outils de route de Cities: Skylines II](https://paradoxinteractive.com/games/cities-skylines-ii/features/road-tools)
- [Journal de développement 1 : outils de route](https://admin-forum.paradoxplaza.com/forum/developer-diary/development-diary-1-road-tools.1590300/page-7)
- [Paradox : services, quartiers et politiques](https://www.paradoxinteractive.com/games/cities-skylines-ii/features/city-services-districts-policies)
- [Guide des routes (gameplay.tips)](https://gameplay.tips/guides/cities-skylines-ii-roads-guide.html)
- [Élever et remplacer les routes (VideoGamer)](https://www.videogamer.com/guides/cities-skylines-2-raise-upgrade-roads)
