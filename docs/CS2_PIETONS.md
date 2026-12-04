# Les habitants et leurs déplacements

Étude du 2026-12-02 : comment Cities: Skylines II (CS2) fait vivre ses piétons,
ce que notre ville permet déjà, et une proposition. Les lots A à E sont en jeu.

## Ce qu'on sait de CS2

| Sujet | Ce que dit la source |
|---|---|
| Fabrication | Outil Popul8 de Didimo : un corps de base, curseurs de morphologie et d'origine, vêtements ajustés au corps [1] |
| Variété | Saisons, âges, métiers (pompiers, police, bureau, motards) ; une cinquantaine de modèles dans le premier jeu [1] |
| Affichage | Format allégé, plusieurs personnages par appel de dessin ; jusqu'à 10 000 à l'écran selon le fournisseur [1] |
| Animations citées | Jogging, égoportrait, événements de rue ; elles s'adaptent à la morphologie, enfants compris [1] |
| Niveaux de détail | Le studio a reconnu qu'il en manquait aux personnages à la sortie [2] |
| Choix du trajet | Quatre coûts : temps, confort, argent, comportement. Adolescents : argent ; adultes : temps ; seniors : confort [3] |
| Modes | La marche est comparée à la voiture (stationnement compris) et aux transports [3] |
| Évitement | Véhicules et piétons tiennent compte de tous leurs voisins ; pas de plafond fixe [3] |
| Motifs | Travail, école, courses, loisirs (choisis par gain et coût du trajet, selon la météo) [4] |
| Âges | Enfant, adolescent, adulte, senior, distincts à l'œil [4] |

Non trouvé : vitesse de marche, traversée hors passage, attente aux feux,
nombre de polygones, liste complète des animations. Les journaux du forum de
Paradox répondaient en erreur 500 : l'étude s'appuie sur les pages de
présentation. [1] est écrit par le vendeur de l'outil.

Vitesses réelles relevées dans des résumés d'études (articles complets non lus) :
15ᵉ centile ≈ 1,25 m/s de 14 à 64 ans et 0,97 m/s après 65 ans [5] ; moyennes
≈ 1,45 m/s chez les adolescents, 1,55 chez les jeunes adultes, 1,04 à 1,09 chez
les personnes âgées ou handicapées [6] ; ≈ 1,1 m/s de 6 à 10 ans [7].

## Les personnages faits

Seize habitants (`crates/render/assets/people`, 6,8 Mo) : dix adultes,
deux adolescents, deux enfants, deux seniors ; costume, tailleur, sport,
salopette, tenues de ville.

- 3 200, 1 000 puis 320 triangles ; squelette commun de 23 os.
- Couleur 512² et masque : haut et cheveux reteintables.
- Cinq mouvements en boucle : marche, course, attente, téléphone, assis.
- Vitesse de marche : 1,15 m/s (enfants), 1,00 à 1,05 (seniors), 1,35 à 1,45
  (autres). La vitesse choisie donne la foulée ; `personnages.json` la contient.

Le pied posé doit reculer à la vitesse du corps (jambes calculées par
cinématique inverse). Relu dans les fichiers exportés, 120 mesures par boucle :

| | Marche | Course |
|---|---|---|
| Glissement moyen au contact | 0,013 à 0,042 m/s | 0,029 à 0,087 m/s |
| Glissement au 95ᵉ centile | 0,05 à 0,22 m/s | 0,09 à 0,52 m/s |
| Oscillation du bassin | 2,8 à 5,9 cm | 3,1 à 5,0 cm |
| Pied sous le sol, au pire | 7,1 mm | 5,7 mm |
| Écart début-fin de boucle | 0,00 mm | 0,00 mm |

Défauts connus : la jupe est skinnée comme un pantalon (la cuisse perce en
marchant) ; doigts raides ; chez `adolescente` et `fille`, le pied ne descend pas
à moins de 2 mm du sol pendant 15 à 23 % de la marche ; niveau 2 grossier de près.

![Planche : les seize habitants, puis marche, course et position assise](personnages.jpg)

## Ce que dit notre ville

Démo, après un balayage complet du trafic (509 trajets, 8 841 véhicules à
l'heure de pointe, 14 274 habitants). Longueur par la route, segments entiers :

| Distance | ≤ 250 m | ≤ 400 m | ≤ 800 m | ≤ 1 200 m |
|---|---|---|---|---|
| Part des trajets | 12 % | 36 % | 85 % | 98 % |

Médiane : 504 m. Or la simulation mettait d'office 60 % des habitants en
voiture et ne représentait pas les autres (corrigé au lot C). **Dans une ville
aussi compacte, la marche devrait être le premier mode.** La démo est petite :
à refaire sur une ville de 8 km.

Échelle de temps : un jour dure 7 200 ticks, soit 360 s à vitesse 1. À 1,4 m/s,
800 m prennent 571 s : plus d'une journée de jeu. Un piéton à allure réelle ne
peut donc pas suivre l'horloge. Comme pour les voitures, il faut un
**échantillon visible**, réglé par l'heure, et des trajets comptés en masse.

Traversées (largeur de chaussée ÷ vitesse) :

| Rue | Chaussée | Adulte 1,4 m/s | Senior 1,0 m/s |
|---|---|---|---|
| Rue | 6,5 m | 5 s | 7 s |
| Avenue | 14,0 m | 10 s | 14 s |
| Boulevard | 18,6 m | 13 s | 19 s |
| Grand boulevard | 25,6 m | 18 s | 26 s |

Les boulevards ont un terre-plein : traversée en deux temps. 7,6 km de rues sur
9,4 ont un trottoir (2 à 3 m) ; chemins et autoroutes n'en ont pas. Les passages
piétons sont dessinés aux carrefours (`EndCap::crossing`), mais rien ne les
utilise, et les feux ne changent pas encore.

## Proposition

**1. Réseau piéton** (rendu). Un graphe tiré de la voirie : un bord par côté de
trottoir, une traversée par passage, un coin par angle de carrefour, une porte
par bâtiment (bord du trottoir devant la parcelle). Même source que
`LaneNetwork`, donc toujours d'accord avec le dessin.

**2. Choix du mode** (simulation, entiers, déterministe). Pour chaque trajet,
marche ou voiture selon le coût, comme CS2 : temps à pied contre temps en
voiture plus stationnement. Remplace les 60 % fixes ; la charge des routes
baisse en ville compacte, donc **les saturations affichées changeront**.

**3. Foule visible**. Échantillon des trajets à pied et des courtes sorties,
plafonné par préréglage (comme `vehicles`), densité selon `activity(hour)` et la
météo. Marche à droite du trottoir, dépassement par décalage latéral, évitement
des voisins proches, attente au bord. Vitesse propre à chacun, à ± 10 %.

**4. Traversées**. Aux passages seulement ; un piéton engagé fait céder les
voitures (véhicule virtuel dans leur modèle de conduite). Avec feux : dépend du
lot « feux et priorités » du trafic.

**5. Dessin**. Un squelette par personne serait trop cher pour une foule.
Une texture d'os suffit : 23 os × 123 images × 3 texels × 16 personnes ≈ 136 000
texels, 1 Mo en RGBA16F. Le vertex shader pose la personne d'après son étiquette
(`MeshTag` : modèle, mouvement, phase, teinte), comme `vehicle.wesl`. Bascules
de détail à caler sur les véhicules.

Budget visé, à mesurer : 1 000 piétons, soit environ 0,5 M de triangles si la
plupart sont aux niveaux 1 et 2.

| Lot | Contenu | Dépend de |
|---|---|---|
| A (fait) | Réseau piéton, dessin par texture d'os, foule visible le long des trottoirs | — |
| B (fait) | Traversées aux passages, voitures qui cèdent | A |
| C (fait) | Choix du mode dans la simulation, vue « piétons » | A |
| D (fait) | Feux piétons | B, lot trafic 3 |
| E (fait) | Arrêts, bancs, loisirs, saisons (manteaux) | A |

### Lot A, tel que fait

- `pedestrians.rs` : les trottoirs dessinés, mis bout à bout (un îlot = une
  boucle), portes des parcelles, trajets de 35 à 600 m de porte à porte. Sans
  traversée, chacun reste sur son îlot.
- Foule : 6 % des habitants à l'heure de pointe, plafond 150 / 400 / 800 /
  1 500 selon le préréglage, 40 % de moins les jours de pluie.
- Dessin : texture d'os (69 texels par image de mouvement, position assise non
  chargée), `person.wesl`, ombres comprises. Transitions entre mouvements sans
  fondu.
- Coût : 0,28 ms de calcul par pas pour 986 piétons ; construction des trottoirs
  ≈ 2 ms. Écart d'image non mesurable (20,7 à 20,9 ms sans, 20,5 à 20,8 ms avec),
  mais la mesure semble plafonnée à 48 i/s : le coût graphique reste à mesurer.
- Le zoom s'arrête à 25 m : les visages ne se voient jamais de près en jeu.

### Lot B, tel que fait

- Passages : un par zébra dessiné (bras de carrefour à trois branches ou plus,
  hors autoroutes), qui relie les deux trottoirs en face. 83 dans la ville de
  démonstration.
- Trajets : de porte à porte, d'un îlot à l'autre, par le plus court chemin
  (Dijkstra sur les bouts de passages ; une traversée compte sa largeur plus
  12 m, pour ne pas traverser pour rien). Sinon, comme au lot A, sur l'îlot.
- Au bord : le piéton se range côté chaussée, attend, et s'engage quand aucune
  voiture n'est sur le passage ni trop près pour s'arrêter en douceur. Il
  renonce après 60 s.
- Voitures : elles s'arrêtent 80 cm avant les bandes tant qu'un piéton est sur
  leur voie ou l'atteindra avant qu'elles soient passées. Une voiture lancée et
  sans file devant elle peut passer devant un piéton encore loin ; arrêtée ou
  dans une file, elle attend qu'il ait franchi sa voie.
- Politesse : un piéton qui attend depuis 5 s fait s'arrêter les voitures qui
  le peuvent sans freiner fort. Une voiture arrêtée au bord depuis 6 s passe à
  son tour : personne ne s'engage devant elle.
- On ne s'arrête pas sur un passage : sans place derrière lui pour tout le
  véhicule, on attend avant. Ni apparition ni arrêt de fin de trajet dessus.
- Mesures (ville de démonstration, 150 s simulées) :

  | Heure | Traversées | Contacts voiture-piéton | Distance des voitures |
  |---|---|---|---|
  | 8 h | 818 | 0 (28 681 sans priorité) | −40 % |
  | 14 h | 501 | 0 | −36 % |
  | 21 h | 242 | 0 | −23 % |

  La moitié des départs se fait en moins d'une seconde d'attente, 90 % en
  moins de 21 s. Calcul par pas (release) : circulation 0,40 → 0,63 ms, foule
  0,27 → 0,30 ms pour 785 piétons. Image inchangée (20,7 ms).
- Limites : les carrefours à feux ne règlent pas encore les piétons (lot D),
  d'où le gros coût pour les voitures aux heures chargées ; la foule reste
  dessinée, la simulation ne compte toujours pas la marche (lot C). Un
  piéton traverse en ligne droite, sans contourner un autre piéton en face.

### Lot C, tel que fait

- Simulation (`sim-core/src/traffic.rs`, règles 3) : les 60 % d'habitants
  qui vont travailler choisissent leur mode trajet par trajet. À pied à
  1,4 m/s, par la même rue que la voiture ; en voiture, le parcours plus 4 min
  pour aller à la voiture et se garer. La part qui marche suit l'avance de la
  voiture (entiers, déterministe) :

  | Avance de la voiture | ≤ −5 min | 0 | 4 min | 8 min | 15 min | ≥ 25 min |
  |---|---|---|---|---|---|---|
  | Part à pied | 95 % | 75 % | 40 % | 15 % | 3 % | 0 % |

  Soit environ 65 % à pied à 500 m et 27 % à 1 km.
- Seuls les autres roulent : la charge des routes baisse. Chaque rue compte
  aussi ses piétons (`Traffic::walk_load`, `Traffic::modes`).
- Vue « piétons » : la rue la plus fréquentée de chaque tuile, jusqu'à 400
  actifs à pied par heure de pointe.
- Foule visible : 26 % des actifs à pied (la même part que les voitures),
  plus 2 % des habitants en promenade, au lieu de 6 % des habitants.
- Anciennes parties (règles 1 et 2) : tout le monde roule, comme avant ; la
  foule garde ses 6 %.
- Ville de démonstration : 7 190 actifs à pied, 2 966 en voiture (71 % de
  marche) ; routes saturées 7 → 0, chargées à 75 % ou plus 12 → 0. Les
  voitures visibles à l'heure de pointe passent d'environ 1 200 (plafond) à
  770.
- Limites : les trajets ne sont que domicile-travail ; ni vélo ni transports
  en commun ; la marche ne tient pas compte du relief ni des passages ; la
  foule visible ne suit pas les trajets de la simulation un par un.

### Lot D, tel que fait

- Chaque passage d'un bras à feux connaît le groupe et la graine de ses feux.
  La circulation, qui tient l'horloge (celle des feux dessinés), y publie le
  temps de « vert piéton » restant : le rouge des voitures de ce bras.
- Un piéton n'y part que s'il lui reste assez de vert pour finir la
  traversée (plus une seconde). Il n'y demande pas la courtoisie des
  voitures : il attend son tour. Les voitures qui tournent vers ce bras
  cèdent toujours à ceux qui sont engagés.
- Feux piétons dessinés à chaque bout du passage, caisson à deux optiques
  (rouge en haut, vert en bas) tourné vers l'autre rive ; le vert clignote
  ses 5 dernières secondes. Le côté droit des conducteurs porte le caisson
  sur le mât du feu tricolore.
- Mesure (heure de pointe, 150 s, ville de démonstration) : 0 contact,
  0 image de piéton sur la chaussée d'un bras dont les voitures ont le vert
  depuis plus de 2 s (sur 41 847 aux feux). Les voitures roulent 170 km
  contre 200 km sans piétons, soit −15 % au lieu de −38 % avant les feux
  piétons.
- Limites : optiques rondes, sans pictogramme de bonhomme ; pas de bouton
  d'appel ni de phase piétonne dédiée (le vert piéton est le rouge des
  voitures du bras) ; les passages sans feux restent à la courtoisie.

### Lot E, tel que fait

- Bancs : un tous les 64 m de rue, en alternance d'un côté à l'autre, entre
  deux lampadaires ; au bord de la chaussée, dossier vers elle, face aux
  façades (`roads::bench`, siège à 43 cm). Ni sur les ponts ni dans les
  tunnels. 100 bancs dans la ville de démonstration.
- On s'y assoit (mouvement « assis » des modèles, chargé) en chemin, sur la
  dernière étape du trajet, de 25 s à 100 s : 60 % des seniors, 25 % des
  adultes et adolescents, jamais les enfants (leurs pieds ne toucheraient
  pas le sol) ; ni la nuit ni sous la pluie, quatre fois moins l'hiver. Une
  place par personne. Au chargement, une partie de la foule est déjà assise.
- Vitrines : de 9 h à 20 h, 30 % s'arrêtent 4 à 12 s devant le premier
  commerce de leur chemin, face à la façade. Restent les pauses d'avant
  (téléphone, attente).
- Loisirs : de 9 h à 20 h 30, un quart des sorties va au parc ou en revient
  (une entrée par parc, au milieu de sa façade ; parcs pondérés par leur
  surface ; 8 % sous la pluie) ; 20 % des adultes et adolescents y vont en
  courant. La ville de démonstration n'a pas de parc : sans parc, rien ne
  change.
- Manteaux : une coque du haut du corps (bassin, dos, bras, haut des
  cuisses), gonflée de 2,2 cm, tirée de chaque modèle au chargement et
  marquée par ses coordonnées de texture. Le shader la montre quand
  l'étiquette porte une couleur (7 teintes), la réduit à un point sinon.
  L'hiver (`SeasonLook::winter`), 90 % des marcheurs en portent un ; jamais
  les coureurs. Coût : 8 à 12 % de triangles en plus par modèle (la tête
  porte la moitié des sommets).
- Mesure (ville de démonstration, 15 h, 150 s) : 778 piétons, 18 places
  occupées tour à tour, 14 478 images assises, 2 038 devant une vitrine.
- Vérification : `CITYMAYOR_BENCHES=n` (avec `CITYMAYOR_TOUR`) photographie
  n bancs de près ; `CITYMAYOR_SEASON=winter` habille aussi la foule.
- Limites : on s'assoit et se relève d'un coup (pas de mouvement de
  transition) ; le manteau s'arrête aux hanches (une veste plutôt qu'un
  long manteau), sans bonnet ni écharpe ; personne ne marche dans les
  parcs (on entre, on disparaît) ; pas d'arrêts de bus, faute de bus.

![Lot E : assis sur un banc, manteaux d'hiver](pietons-lot-e.jpg)

## Sources

1. https://www.gamedeveloper.com/programming/populating-the-city-builder-of-the-future-a-deep-dive-into-character-diversity-in-cities-skylines-ii
2. https://www.pcgamer.com/cities-skyline-2-dev-says-yes-our-characters-have-teeth-no-the-characters-teeth-are-not-affecting-performance (résumé de recherche)
3. https://www.paradoxinteractive.com/games/cities-skylines-ii/features/traffic-ai
4. https://www.paradoxinteractive.com/games/cities-skylines-ii/features/citizen-simulation-lifepath
5. https://pure.psu.edu/en/publications/field-studies-of-pedestrian-walking-speed-and-start-up-time/ (résumé)
6. https://doaj.org/article/1f7f3986f69a483ead503194d1b46231 (résumé)
7. https://discovery-pp.ucl.ac.uk/145191/1/Fujiyama_WalkingSpeed.pdf (résumé de recherche)
