# Agrandissements des services

Étude du 2026-12-18. Un service posé a aujourd'hui des chiffres fixes,
définis par son genre : places d'une école, ambulances d'un hôpital, bennes
d'une décharge, débit d'une station de pompage, entretien. Quand la ville
grandit, la seule réponse est d'en poser un autre. Ce document propose des
**améliorations** à acheter sur un service existant, dit ce qu'elles
changent dans la simulation et au rendu, et dans quel ordre les faire.

## Ce que fait le jeu aujourd'hui

| Sujet | Code | Limite |
|---|---|---|
| Un service | `sim_core::Service { id, kind, plot }` | Rien de propre à l'instance |
| Capacités | `ServiceKind::school_places`, `ambulances`, `patients_per_day`, `garbage_trucks`, `landfill_capacity_kg`, `cases_per_day`, `jail_places`, `fire_trucks`, `water_peak_l`, `sewage_capacity_l`, `power_peak_kw`… (`const fn` par genre) | Même chiffre pour tous les services d'un genre |
| Flottes et dépôts | `transit::DEPOT_BUSES`, `TAXIS_PER_DEPOT`, `TRAMS_PER_DEPOT` ; `wear::DEPOT_M_PER_DAY` (mètres réparés par dépôt d'entretien) | Constantes globales |
| Entretien | `*_upkeep_cents` par genre et par famille, additionnés dans le budget et la fiche (`hud::service_card`) | Idem |
| Pose et démolition | `Command::BuildService`, `Command::RemoveService` (sans remboursement) | Pas d'action sur un service posé |
| Déblocage | arbre de développement (`Command::DevelopService`, 34 nœuds) | Seulement des genres entiers |
| Rendu | `civic.rs` (34 services procéduraux), `catalog.rs` (modèles Blender des grandes installations) | Un seul dessin par genre et par quartier |

Environ 60 appels lisent ces chiffres par genre (`s.kind.school_places()`,
`s.kind.ambulances()`…), dans `sim-core` et dans le HUD.

## Ce que fait Cities: Skylines II

Dans CS2, la plupart des bâtiments de services ont une liste
d'**améliorations** (ailes, garages, héliports, parkings, pompes
supplémentaires, panneaux solaires…). Chacune a un prix, ajoute de
l'entretien et change une ou deux grandeurs du service. Certaines se posent
sur la parcelle du service, d'autres l'agrandissent (cimetière, décharge,
champ solaire). On les ajoute depuis la fiche du bâtiment, et on voit
aussitôt la nouvelle aile.

C'est ce modèle que l'on reprend, plutôt que des niveaux à gravir comme dans
le premier Cities: Skylines : un module dit clairement ce qu'il apporte, se
voit sur le bâtiment, et le joueur choisit lequel acheter.

## Ce que l'on veut

- Une amélioration est un **module** nommé (aile, garage, cellules, pompe,
  bassin…) propre à un ou plusieurs genres de services. Un service a au plus
  un exemplaire de chaque module.
- Elle a un **prix**, un **entretien mensuel** et des **effets** sur des
  grandeurs qui existent déjà : places, véhicules, débit par jour,
  contenance, production. Pas de nouveau système de simulation dans cette
  étude.
- On l'achète depuis la **fiche du service**, qui montre ce qu'elle apporte
  avant l'achat (avant / après) et pourquoi elle est grisée (pas assez
  d'argent, palier, place). On peut la **démolir** : une part du prix est
  rendue selon son âge (voir « Décisions »).
- Elle se **voit** : nouvelle aile de l'école, portes de garage en plus,
  pompe dans la cour, conteneurs de batteries supplémentaires.
- La simulation reste **bit-exacte** : un service sans amélioration garde
  exactement ses chiffres d'aujourd'hui, et une partie ancienne rejouée
  donne le même résultat. Les améliorations arrivent avec une nouvelle
  version des règles (**règles 38**) ; avant, la commande est refusée
  (`Unavailable`).

## Deux sortes de modules

| Sorte | Exemple | Parcelle | Lots |
|---|---|---|---|
| **Aménagement** | aile d'école, garage, cellules, pompe, bassin, conteneurs | inchangée : le module prend la place libre de la parcelle | A1 à A4 |
| **Extension** | cimetière, décharge, champ solaire, aile de prison | agrandie vers l'arrière ou sur le côté : terrain libre, mise à plat et refus comme à la pose | A5 |

Les aménagements suffisent pour la plupart des services. Les extensions
touchent à la pose (place libre, terrassement, recouvrement par une route,
démolition) : elles viennent en dernier.

## Catalogue proposé

Les chiffres sont des points de départ, à régler lot par lot. Ils sont
exprimés par rapport au service de base.

| Famille | Service | Module | Effet | Sorte |
|---|---|---|---|---|
| Éducation | école primaire, lycée | Aile de classes | places +50 % | aménagement |
| | collège, université | Bâtiment d'enseignement | places +40 % | aménagement |
| Santé | dispensaire | Aile de consultations | patients par jour +50 % | aménagement |
| | dispensaire, hôpital | Garage d'ambulances | ambulances +2 / +5, patients au prorata | aménagement |
| | hôpital | Aile d'hospitalisation | patients par jour +50 % | aménagement |
| | crématorium | Four supplémentaire | défunts par jour +50 % | aménagement |
| | cimetière | Nouveau carré | tombes +100 % | extension |
| Pompiers | petite caserne, caserne | Travée de garage | camions +1 / +2 | aménagement |
| Police | commissariat, hôtel de police | Garage de patrouille | voitures +2 / +5, affaires au prorata | aménagement |
| | commissariat | Bloc de cellules | détention +50 % | aménagement |
| | prison | Aile de détention | détention +50 % | extension |
| Déchets | décharge, incinérateur, recyclage | Garage de bennes | bennes +2 / +4 | aménagement |
| | décharge | Nouvelle alvéole | contenance +100 % | extension |
| Eau | station de pompage, puits | Pompe supplémentaire | débit +50 % | aménagement |
| | station d'épuration | Bassin supplémentaire | traitement +50 % | aménagement |
| | château d'eau | Seconde cuve | débit +50 % | aménagement |
| Électricité | batteries | Rangée de conteneurs | stockage et puissance +50 % | aménagement |
| | centrales charbon et gaz | Filtres | pollution de l'air −30 % | aménagement |
| | champ solaire | Champ supplémentaire | production +50 % | extension |
| Transports | dépôts de bus, de taxis, de trams | Remise supplémentaire | flotte +50 % | aménagement |
| Voirie | entretien des routes | Garage d'engins | mètres réparés par jour +50 % | aménagement |

Ambulances, voitures de patrouille et bus scolaires ne sont que dessinés :
seul le débit par jour compte dans la simulation. Un garage ajoute donc des
véhicules **et** le débit au prorata de la flotte (deux ambulances de plus
sur quatre : +50 % de patients). Un garage de bus scolaires n'aurait aucun
effet : il attend que les trajets d'école en tiennent compte.

L'administration, les communications et les parcs n'ont pas d'amélioration
dans cette étude : leurs effets sont encore peu simulés.

Le prix et l'entretien d'un module valent **80 % de la part qu'il ajoute**
(une aile qui donne +50 % de places coûte 40 % du prix de l'école et ajoute
40 % de son entretien) : agrandir reste un peu moins cher que construire à
côté, mais pas gratuit.

Certains modules demandent un **palier** de progression ou un nœud de
l'arbre (les filtres des centrales, par exemple) : c'est fixé au lot A2,
avec la fiche.

## Ce que l'on change dans la simulation

- `Service` reçoit `modules: Modules`, une petite liste fixe (copiable) de
  modules construits, chacun avec son tick de construction et son prix
  payé ; vide pour tout service posé avant les règles 38.
- `enum ServiceModule` (`sim-core/src/module.rs`) décrit les modules (le nom
  `Upgrade` est déjà pris par les améliorations de l'arbre, comme les bus
  articulés) : genres concernés, prix, entretien,
  effets, sorte. Les tables restent en entiers (`Fixed`, pourcentages en
  millièmes), sans flottant.
- Les grandeurs par genre deviennent des méthodes de `Service` qui partent
  de la valeur du genre et appliquent les modules (`service.school_places()`
  au lieu de `service.kind.school_places()`). Les fonctions par genre
  restent pour le menu de pose et les vignettes. Les ~60 appels changent
  mécaniquement, et un test vérifie que les deux donnent la même chose sans
  module.
- Nouvelles commandes : `Command::BuildModule { service, module }` et
  `Command::RemoveModule { service, module }` (journal : `module-<nom>` et
  `remove-module-<nom>`). Refus : module étranger au
  genre, déjà construit, pas assez d'argent, palier non atteint, règles
  trop anciennes ; pour une extension, les refus de la pose (`Blocked`,
  `TooSteep`, `NotOwned`…).
- Événements `SimEvent::ModuleBuilt` et `ModuleRemoved` (toast, son), avec
  le prix payé ou la somme rendue. L'annulation générique (`Command::Undo`)
  ne couvre pas les services : la démolition et son remboursement en tiennent
  lieu.
- Les sauvegardes rejouent le journal : la commande y est enregistrée, rien
  d'autre à sauver.

## Ce que l'on change au rendu

- **Services procéduraux** (`civic.rs`) : `Civic::of` reçoit les modules et
  les dessine avec ce qui existe déjà (ailes, `Garage` et ses portes,
  cellules de l'enceinte, pompes et cuves des ouvrages, conteneurs). La
  parcelle est la même : le générateur garde la place des modules
  possibles, pour qu'un ajout ne déplace pas tout le bâtiment.
- **Services du catalogue** (centrales, épuration, décharge, dépôts
  Blender) : les modules sont des annexes procédurales posées dans la part
  libre de la parcelle (bassins, filtres, conteneurs, garages).
- **Fantôme** : survoler un module dans la fiche montre le bâtiment avec ce
  module, en transparence, comme la pose d'un service.
- Mêmes budgets : 5 000 sommets de près, 400 de loin, modules compris.

## Lots

| Lot | Contenu | Règles |
|---|---|---|
| **A1** Socle (fait) | `ServiceModule`, `Service::modules`, commandes d'achat et de démolition, prix et entretien au budget, effets sur l'éducation, la santé, les pompiers, la police et les déchets ; tests bit-exacts sans module | 38 |
| **A2** Fiche (fait) | section « Upgrades » de la fiche : boutons, prix, entretien, avant / après, raisons du gris, paliers et nœuds de l'arbre, toasts ; textes anglais | — |
| **A3** Rendu procédural (fait) | modules dessinés sur les 34 services procéduraux, fantôme au survol | — |
| **A4** Réseaux et transports (fait) | pompes, bassins, cuves, batteries, filtres, remises des dépôts et engins de voirie (effets sur l'eau, l'électricité, la pollution, les flottes) ; annexes procédurales des services du catalogue | 39 |
| **A5** Extensions (fait) | parcelle agrandie (cimetière, décharge, champ solaire, prison) : place libre, terrassement, refus, démolition, rendu | 40 |
| **A6** Hélicoptères (fait) | appareil modélisé et animé ; hélistations, missions sans route | 41 |

A1 et A2 forment le premier ensemble jouable ; A3 rend les achats visibles.
A4 et A5 peuvent attendre ou changer d'ordre selon ce que la ville réclame
le plus.

## Ce que fait A1

- `sim-core/src/module.rs` : dix modules (aile de classes, bâtiment
  d'enseignement, aile de consultations, aile d'hospitalisation, garage
  d'ambulances, four de crématorium, travée de caserne, garage de
  patrouille, bloc de cellules, garage de bennes), leurs effets, leur prix,
  leur entretien et le barème de remboursement.
- `Service::modules` (au plus quatre) et les grandeurs par service
  (`school_places`, `patients_per_day`, `fire_trucks`, `cases_per_day`,
  `jail_places`, `collect_kg_day`, entretiens…), lues par l'éducation, la
  santé, les pompiers, la police, les déchets, le budget, la fiche et les
  véhicules.
- `Command::BuildModule` et `RemoveModule`, refus `ModuleError`, événements
  `ModuleBuilt` et `ModuleRemoved` dans le fil des messages, journal
  (`module-<nom>`, `remove-module-<nom>`), **règles 38**.
- La fiche du service liste ses modules ; elle compte aussi, désormais,
  l'entretien des écoles (oublié jusqu'ici).
- Tests : sans module, toutes les grandeurs restent celles du genre ; effets,
  prix et entretien ; un exemplaire par module ; barème de remboursement ;
  achat, refus, démolition et règles 37 de bout en bout.

## Ce que fait A2

- Fiche d'un service : un bouton « Add … » par module possible, « Demolish
  … » une fois construit (`update_module_controls`).
- Infobulle d'ajout : la grandeur avant et après (places, patients et
  ambulances, défunts, détention, camions, voitures et affaires, bennes et
  ramassage), le prix et l'entretien ajouté. Infobulle de démolition : la
  somme rendue, sa part du prix payé.
- Bouton grisé avec sa raison : palier non atteint, pas assez d'argent,
  règles trop anciennes ; un clic grisé l'écrit dans le fil des messages.
- **Paliers** : un module s'ouvre **deux paliers après son service**
  (`ServiceModule::milestone`), vérifié aussi par la simulation
  (`World::locked`).
- Test à l'écran : `CITYMAYOR_SERVICES=civic CITYMAYOR_MODULETEST=1`
  (hôpital inspecté, aile achetée, survols simulés, captures
  `citymayor-modules-*.png`).

## Découpage de A4

| Lot | Contenu |
|---|---|
| **A4a** Simulation (fait) | sept modules, règles 39 ; effets et fiche |
| **A4b** Rendu procédural (fait) | pompes, cuves, conteneurs, remises, garages d'engins dessinés sur les dépôts et les petits ouvrages |
| **A4c** Annexes du catalogue (fait) | filtres des centrales, bassins de l'épuration, garages de bennes et four du crématorium, sur les modèles Blender |

## Découpage de A6

| Lot | Contenu | Règles |
|---|---|---|
| **A6a** Appareil et vol (fait) | hélicoptère modélisé dans Blender (trois livrées, rotors qui tournent, seau des pompiers), sorties visuelles depuis les hélistations existantes (hôpital, base d'hélicoptères des pompiers) | — |
| **A6b** Simulation (fait) | hélistation achetable (police, caserne) ; missions sans route : évacuations sanitaires, largages sur les incendies, patrouilles ; les sorties suivent les missions | 41 |

## Ce que fait A6b

- **Appareils** (`sim-core/src/heli.rs`, règles 41) : l'hôpital en a un,
  la base d'hélicoptères des pompiers deux. Le module **Hélistation** en
  donne un au commissariat, à l'hôtel de police et à la caserne. Il coûte
  30 % du service, avec autant d'entretien en plus. La plate-forme est
  posée sur le toit du corps, au-dessus du faîte, côté opposé au mât.
- **Vol** : à vol d'oiseau, jusqu'à 4 km de l'hélistation. Le temps de vol
  compte une minute de mise en route, puis la distance à 42 m/s.
- **Feux** : un bombardier d'eau libre part quand il arrive avant le
  camion (ou qu'aucun camion ne vient). Sur place, il freine le feu de deux
  tiers et l'empêche de gagner les voisins. Seul, il l'éteint en deux fois
  le temps d'un camion. Il reste occupé jusqu'à son retour.
- **Santé** : chaque appareil de l'hôpital évacue 6 malades par jour parmi
  les logements qu'aucune ambulance n'atteint par la route, du plus proche
  au plus loin.
- **Police** : chaque appareil traite 12 affaires par jour hors de portée
  des patrouilles, dans la place qui reste en cellule.
- **Sorties** : chaque mission est notée (`World::sorties`). Le rendu y
  envoie un appareil libre du service. À partir des règles 41, il n'y a
  plus de vols au hasard.
- Avant les règles 41, rien ne change : les parties se rejouent à
  l'identique.

## Ce que fait A6a

- **Modèle** (`tools/blender/make_helicopters.py`) : bimoteur léger de
  secours, silhouette générique et sans marque. Il a une cabine vitrée
  bombée, un capot moteur à grilles et tuyères, une poutre fine, un rotor
  de queue caréné dans la dérive, un stabilisateur à plaques et des patins
  à traverses arquées. Le fuselage est un loft de sections en
  super-ellipse. Pare-brise, vitres de menton, vitres des portes, livrée et
  joints sont des pièces posées exactement sur la peau, à bords nets.
  Trois livrées inventées :
  - santé : blanc, bas rouge, filet jaune, treuil ;
  - police : blanc, bas bleu nuit, filet bleu clair, boule caméra et phare ;
  - pompiers : rouge, filet blanc, saumon jaune, crochet.

  Le rotor principal (quatre pales vrillées, extrémités en flèche), les pales
  du rotor de queue et le seau sous élingue sont des fichiers à part,
  origine sur leur axe.
- **Vol** (`crates/render/src/helicopters.rs`) : un appareil par
  hélistation, soit l'hôpital (toit de la barre haute) et la base des
  pompiers (deux aires au sol). Une sortie enchaîne :
  1. mise en route du rotor ;
  2. montée verticale à 9 m et virage sur place vers la cible ;
  3. transit nez bas, en trapèze de vitesse jusqu'à 42 m/s ; montée à 140 m
     au-dessus du plus haut sol du trajet ;
  4. arrondi cabré, puis vol stationnaire à 55 m en balayant le cap ;
  5. retour, posé nez vers la rue au milieu du « H », arrêt du rotor.

  Les sorties se suivent après 40 à 100 s au sol, vers les autres services
  de la ville. Le seau pend sous le bombardier d'eau en vol. Les rotors
  tournent sans effet stroboscopique à l'envers : leur pas par image est
  borné.
- Présentation seulement : la simulation ne change pas (pas de règles).
  Les cibles deviennent de vraies missions en A6b.
- `CITYMAYOR_HELICOS=fire|medical` suit un appareil à chaque étape d'une
  sortie (captures).

## Découpage de A5

| Lot | Contenu | Règles |
|---|---|---|
| **A5a** Simulation (fait) | quatre extensions, emprise accolée au fond sinon sur un côté, mise à plat, refus, effets, routes et bâtiments tenus hors de l'extension | 40 |
| **A5b** Rendu (fait) | dessin des extensions (carré de tombes, alvéole, panneaux, aile de détention) et de leur sol, fantôme de l'emprise | — |
| **A5c** Conflits (fait) | poser une route ou un bâtiment sur une extension, ou agrandir sur eux : proposer de démolir ou d'annuler | — |

## Ce que fait A5c

- **Route sur une extension** : quand un tracé (route droite, courbe,
  continue, parallèle, rond-point) ne touche que des extensions, il est
  refusé à part (`error-extension-under-road`) et le clic ouvre un panneau :
  « Demolish and build » démolit les extensions (remboursées selon leur âge)
  puis pose la route, « Cancel » (ou Échap) ne fait rien. Sur une parcelle
  d'origine, le refus reste sec. `World::extensions_in_the_way` donne les
  extensions touchées ; `ToolController::conflict` garde la route à poser.
- **Extension sans place** : un clic sur le bouton grisé (`NoRoom`) ouvre
  le même panneau quand seules des routes et des bâtiments gênent le fond
  (`World::extension_obstacles` : terrain possible, aucun autre service) :
  démolir ces routes (`BulldozeRoad`) et ces bâtiments (`BulldozeRect`),
  puis poser l'extension au fond.
- Le quadrillage, l'échangeur et le remplacement d'une route gardent le
  refus sec (plusieurs tronçons à la fois).
- `CITYMAYOR_CONFLICTTEST=1` ouvre le panneau une fois, pour la première
  extension de la carte (capture).

## Ce que fait A5b

- `civic::push_extension` dessine une extension dans le repère de la
  parcelle de son service (`extension_area`), qu'elle soit au fond ou sur
  un côté ; le côté qui touche le service reste ouvert.
- **Nouveau carré** : pelouse, mur bas de pierre sur les trois côtés libres,
  allées de gravier en croix, quatre quartiers de tombes (dalle et stèle,
  gris variés ; au plus ~160 tombes, le pas s'élargit), quatre arbres au
  carrefour.
- **Nouvelle alvéole** : terre, talus enherbés, fosse bâchée, déchets déjà
  déposés côté service, compacteur jaune, grillage.
- **Champ supplémentaire** : rangées de panneaux inclinés (`Layer::Solar`)
  par tronçons de 18 m sur pieds, onduleur, grillage.
- **Aile de détention** : l'enceinte de la prison est prolongée jusqu'à son
  ancien mur, deux miradors aux coins neufs, une barre de cellules (aile à
  fentes de la prison) et une cour goudronnée.
- De loin : le sol, les murs, la bâche, les panneaux et les volumes.
- Fantôme : survoler le bouton montre l'emprise que l'achat prendrait
  (`World::plan_extension`), ou celle de l'extension à démolir.
- Un test dessine chaque extension au fond et des deux côtés : tout reste
  dans l'emprise (l'enceinte de la prison rejoint son mur sur la parcelle),
  au plus 5 000 sommets de près et 600 de loin.
- `CITYMAYOR_MODULES=all` met la carte aux règles actuelles une fois les
  services posés : la carte de tous les services, gardée à d'anciennes
  règles, n'achetait aucun module (ni ceux de A4c, vérifiés depuis).

## Ce que fait A5a

- Quatre modules, achetables à partir des **règles 40** :

  | Module | Service | Effet | Emprise au fond |
  |---|---|---|---|
  | Nouveau carré (`new_section`) | cimetière | tombes +100 % | la parcelle entière |
  | Nouvelle alvéole (`new_cell`) | décharge | contenance +100 % | la parcelle entière |
  | Champ supplémentaire (`extra_field`) | champ solaire | production +50 % | la moitié de la profondeur |
  | Aile de détention (`detention_wing`) | prison | détention +50 % | la moitié de la profondeur |

- L'emprise (`BuiltModule::plot`) est accolée au fond de la parcelle, de
  même largeur. Si le fond est pris, elle passe à gauche, puis à droite :
  toute la profondeur du service, la même surface.
- Elle suit les règles de la pose d'un service (`World::plan_extension`,
  qui partage `plan_ground` avec `plan_service`) : dans le territoire, hors
  de l'eau, libre de routes, de bâtiments et de services, mise à plat au
  niveau du service, sans trop de terrassement. Refus : `NoRoom` (ni le fond
  ni les côtés), `NotOwned`, `Water`, `TooSteep`.
- Toutes les emprises du service comptent (`Service::plots`, `covers`,
  `overlaps`) : une route qui passerait dessus est refusée (`UnderRoad`), les
  parcelles à bâtir s'en écartent, le relief y reste verrouillé.
- Démolir l'extension libère la place (remboursement selon l'âge, comme les
  autres modules).
- Effets : `Service::graves`, `landfill_capacity_kg`, `power_peak_kw`
  (production, fiche), détention par `Gain::Jail`.

## Ce que fait A4c

- Chaque module d'un service du catalogue a une place fixe
  (`civic::catalog_place`) là où le modèle Blender laisse le sol libre ;
  un test projette les triangles du modèle et vérifie qu'aucun n'y entre.
- Dessins : garage de bennes à portes vertes, aire et benne (décharge,
  incinérateur) ; four et seconde cheminée de brique (crématorium) ;
  bassin rectangulaire, eau sombre et pont racleur (épuration) ; bâtiment
  de filtres et ses gaines (centrales à charbon et à gaz).
- Aucun arbre du modèle sur ces places ; fantôme au survol de la fiche.
- `CITYMAYOR_MODULES=all` vaut aussi pour la carte de tous les services.
- Les extensions de parcelle (cimetière, décharge, champ solaire, prison)
  restent au lot A5.

## Ce que fait A4b

- Dépôts de bus et de trams : la halle rétrécit de deux travées, que la
  remise supplémentaire occupe (même toit, mêmes portes ; voies de tram
  devant les portes, un bus ou une rame sortie).
- Dépôt de taxis : second carport derrière les bureaux, taxis garés.
- Entretien des routes : une travée à portes orange à droite de la remise,
  un camion devant.
- Puits : second local de pompage à gauche, conduite bleue jusqu'au local.
- Station de pompage : second local derrière le premier.
- Château d'eau : cuve cylindrique au sol dans le coin du fond.
- Batteries : quatre conteneurs en long derrière le local.
- Le test des combinaisons couvre aussi ces modules (équipements, piste
  du portail et carports compris dans les emprises à éviter).

## Ce que fait A4a

| Module | Services | Effet |
|---|---|---|
| Pompe supplémentaire | puits, station de pompage | débit d'eau +50 % |
| Bassin de décantation | station d'épuration | traitement +50 % |
| Seconde cuve | château d'eau | débit +50 % |
| Rangée de conteneurs | batteries | stockage et puissance +50 % |
| Filtres | centrales à charbon et à gaz | pollution de l'air −30 % |
| Remise supplémentaire | dépôts de bus, de taxis, de trams | flotte +50 % |
| Garage d'engins | entretien des routes | mètres réparés +50 % |

- **Règles 39** (`NETWORK_MODULE_RULES`) : avant, l'achat est refusé et le
  bouton n'apparaît pas.
- **Grandeurs** : `Service::water_peak_l`, `sewage_capacity_l`,
  `battery_capacity_kwh` et `battery_power_kw` (chaque batterie garde sa
  capacité), `air_emission`, `depot_buses`, `depot_taxis`, `depot_trams`,
  `repair_m_per_day`. Sans module, elles valent celles d'aujourd'hui.
- **Entretien** : électricité et eau grandissent comme les autres familles ;
  les remises comptent avec les transports, le garage d'engins avec le dépôt.
  La fiche montre désormais aussi l'entretien des dépôts.
- **Fiche** : avant/après pour le débit, le traitement, le stockage et la
  puissance, la pollution à la source, la flotte et les mètres réparés.

## Ce que fait A3

- `Civic::of` réserve la place de **chaque** module possible
  (`Annex::reserves`) ; arbres, parkings et cours l'évitent. Un achat
  ajoute le volume sans rien déplacer.
- Places retenues :
  - primaire : aile de classes fermant le fond de la cour ;
  - lycée : aile de classes à côté du gymnase ;
  - collège : bâtiment d'enseignement à côté du gymnase, galerie vitrée
    sur poteaux au-dessus de la cour ;
  - université : bâtiment d'enseignement au fond à droite, galerie au sol
    vers la bibliothèque ;
  - dispensaire et commissariat : aile basse derrière à gauche
    (consultations ; cellules aveugles à fentes), garage sur rue à droite
    du corps, rétréci pour lui ;
  - hôpital : seconde barre de chambres (5 niveaux) derrière à gauche,
    garage d'ambulances sur rue à côté des urgences ;
  - petite caserne et caserne : une ou deux travées de portes rouges à
    gauche de la remise ;
  - hôtel de police : garage de patrouille au fond de la cour ;
  - recyclage : garage de bennes derrière les bureaux.
- Garages : portes blanches (ambulances), bleues (police), vertes
  (bennes), aire bétonnée et un véhicule garé.
- De loin, un module n'est qu'un volume et son toit.
- Survol d'un bouton de module dans la fiche : fantôme du module à sa
  place, vert, rouge s'il est grisé ou pour une démolition.
- Test : toutes les combinaisons de modules de chaque service tiennent
  dans la parcelle et les budgets (5 000 / 400 sommets), sans chevaucher
  le bâtiment ni une autre réserve. `CITYMAYOR_MODULES=all` sur la carte
  civique achète tous les modules.
- Services du catalogue (crématorium, décharge, incinérateur) : leur
  modèle remplit la parcelle ; leurs annexes viennent avec les extensions
  (A5).

## Décisions (2026-12-18)

- **Remboursement d'un module démoli**, selon son âge :

  | Démoli | Rendu | Perte |
  |---|---|---|
  | dans le mois de sa construction | 90 % | 10 % |
  | dans l'année (12 mois de jeu) | 70 % | 30 % |
  | chaque année de plus | −10 points (60 %, 50 %…) | jusqu'à 100 % |

  À partir de sept ans, plus rien n'est rendu. Démolir le service entier ne rend
  toujours rien, modules compris.
- **Conflits d'extension** (lot A5) : quand une route ou un bâtiment est
  posé sur la parcelle d'une extension, le jeu ne refuse pas sèchement. Il
  propose au joueur de **démolir l'extension** (au remboursement ci-dessus)
  ou d'**annuler** la pose de la route ou du bâtiment. Le même choix est
  proposé dans l'autre sens : agrandir sur une route ou un bâtiment propose
  de les démolir ou d'annuler l'extension.
- **Hélicoptères** (hôpital, police, pompiers) : plus tard, dans un lot à
  part (A6), avec des véhicules volants dans la simulation. Le rendu garde
  dès maintenant la place de leurs hélistations.

## Génération procédurale

Tout module doit se dessiner sans modèle Blender, dans chaque quartier, sur
chaque taille de parcelle, et dans **toutes les combinaisons** de modules
d'un même service. Le bâtiment de base ne bouge pas quand on ajoute ou
retire un module : un achat ajoute un volume, il ne redessine pas le reste.

### Principes

- **Réserves** : `Civic::of` calcule une fois, pour le genre et la
  parcelle, l'emplacement de **chaque** module possible (une emprise
  réservée par module). Les cours, parkings, arbres et équipements de base
  évitent ces réserves ; tant que le module n'est pas construit, sa réserve
  reste du sol ordinaire de la parcelle (pelouse, gravier, enrobé) avec ses
  arbres en moins. L'ordre des tirages ne dépend pas des modules
  construits : même graine, même bâtiment.
- **Peau du quartier** : une aile ou un garage prend la peau, les fenêtres
  creusées, le toit et le socle du corps principal (`massing::Block`,
  `Garage`, `HallRoof`) ; un équipement technique (pompe, bassin, filtre,
  conteneur) garde ses couleurs d'ouvrage, comme au lot S5.
- **Raccords** : une aile touche le corps par un joint en retrait (pas de
  murs qui se chevauchent) ; une galerie ou un couloir vitré relie un
  volume détaché. Les portes de garage donnent sur une aire bétonnée reliée
  à la rue.
- **Budgets** : 5 000 sommets de près, 400 de loin, **tous modules
  compris**. De loin, un module n'est qu'un volume et son toit.
- **Fantôme** : le survol d'un module dans la fiche dessine le service avec
  ce module, en transparence ; la réserve se colore si le module est
  impossible.
- **Vignettes et menu** : le menu montre le service de base ; la fiche
  montre une petite icône par module.
- **Tests** : pour chaque genre, chaque quartier et **chaque sous-ensemble**
  de ses modules (au plus 2⁴ = 16 combinaisons), le bâtiment tient dans sa
  parcelle et dans les budgets, et les réserves ne se chevauchent pas.

### Services procéduraux (`civic.rs`)

| Programme | Service | Module | Réserve | Dessin |
|---|---|---|---|---|
| École | primaire, lycée | Aile de classes | dans le prolongement du corps, côté opposé au préau | volume d'un ou deux niveaux de la peau du quartier, rangées de fenêtres de classe, joint en retrait |
| | primaire, lycée | Garage de bus scolaires | fond de cour, contre la clôture latérale | `Garage` de deux portes, aire et bus jaunes garés de près |
| | collège, université | Bâtiment d'enseignement | autre côté du parvis, ou au fond du campus | corps détaché à cour intérieure ou en barre, relié par une galerie vitrée |
| Soins | dispensaire | Aile de consultations | côté du corps opposé à l'entrée des ambulances | aile basse d'un niveau, auvent d'entrée vitré |
| | dispensaire, hôpital | Garage d'ambulances | côté des urgences | `Garage` à portes blanches et bande rouge, ambulances garées |
| | hôpital | Aile d'hospitalisation | derrière le socle, parallèle à la barre haute | seconde barre de 4 à 6 niveaux, rangées de fenêtres de chambres, passerelle |
| | hôpital (A6) | Hélistation | toit de la barre haute | plate-forme et marquage « H » ; réservée dès A3 |
| Secours | petite caserne, caserne | Travée de garage | dans le prolongement des portes rouges | une ou deux portes rouges de plus sous le même toit, aire élargie |
| | commissariat, hôtel de police | Garage de patrouille | côté ou fond de parcelle | `Garage` bleu foncé, voitures de patrouille garées |
| | commissariat | Bloc de cellules | derrière le corps | volume aveugle à fenêtres étroites et barreaudées, cour grillagée |
| | prison | Aile de détention (A5) | parcelle agrandie, dans l'enceinte prolongée | barre de cellules, cour de promenade, mur d'enceinte et miradors repoussés |
| | caserne, police (A6) | Hélistation | toit ou aire au sol | plate-forme et marquage ; réservée dès A3 |
| Dépôts | dépôts de bus, de taxis, de trams (A4) | Remise supplémentaire | prolongement de la halle vers le fond ou le côté | travées de halle de plus (même toit : sheds, deux pans, voûte ou plat), portes, véhicules |
| | entretien des routes (A4) | Garage d'engins | côté de la cour | `Garage` à portes orange, engins garés, tas de sel ou de sable |
| Ouvrages | station de pompage, puits (A4) | Pompe supplémentaire | dans la clôture, près du local | second local ou tête de puits, conduites bleues jusqu'au local |
| | château d'eau (A4) | Seconde cuve | à côté de la tour | seconde tour plus basse, ou réservoir cylindrique au sol |
| | batteries (A4) | Rangée de conteneurs | rangée suivante dans la clôture | conteneurs blancs à grilles, câbles |

### Services du catalogue (modèles Blender)

Les grandes installations gardent leur modèle ; leurs modules sont des
**annexes procédurales** posées dans la part libre de leur parcelle (le
modèle remplit souvent sa parcelle : la réserve se prend alors sur une
extension, au lot A5).

| Service | Module | Dessin |
|---|---|---|
| station d'épuration | Bassin supplémentaire | bassin circulaire ou rectangulaire, eau sombre, passerelle et pont racleur |
| centrales charbon et gaz | Filtres | bâtiment d'épuration des fumées, gaine jusqu'à la cheminée |
| décharge, incinérateur, recyclage | Garage de bennes | `Garage` à portes vertes, bennes garées |
| crématorium | Four supplémentaire | petit volume accolé et seconde cheminée |
| dépôts du catalogue | Remise supplémentaire | halle procédurale accolée, même couleur de bardage |

### Extensions (lot A5)

| Service | Extension | Dessin |
|---|---|---|
| cimetière | Nouveau carré | allées, rangées de tombes, haies, arbres, mur et portail prolongés |
| décharge | Nouvelle alvéole | fosse bâchée, talus, piste, clôture prolongée |
| champ solaire | Champ supplémentaire | rangées de panneaux (`Layer::Solar`), onduleurs, clôture prolongée |
| prison | Aile de détention | voir plus haut |

La parcelle agrandie est une seconde emprise accolée au fond (ou sur le
côté quand le fond est pris), mise à plat comme à la pose. Le dessin de
l'extension prolonge clôtures, murs et allées de la parcelle d'origine.

## Lots ajoutés

| Lot | Contenu | Règles |
|---|---|---|
| **A6** Hélicoptères | hélistations de l'hôpital, de la police et des pompiers ; hélicoptères dans la simulation (couverture rapide sans route) et animés ; découpé en A6a (appareil et vol, fait) et A6b (simulation, règles 41) | 41 |
