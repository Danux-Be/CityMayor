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
  d'argent, palier, place). On peut la **démolir** ; comme pour un service,
  rien n'est remboursé.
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
| | école primaire, lycée | Garage de bus scolaires | bus +2 | aménagement |
| | collège, université | Bâtiment d'enseignement | places +40 % | aménagement |
| Santé | dispensaire | Aile de consultations | patients par jour +50 % | aménagement |
| | dispensaire, hôpital | Garage d'ambulances | ambulances +2 / +5 | aménagement |
| | hôpital | Aile d'hospitalisation | patients par jour +50 % | aménagement |
| | crématorium | Four supplémentaire | défunts par jour +50 % | aménagement |
| | cimetière | Nouveau carré | tombes +100 % | extension |
| Pompiers | petite caserne, caserne | Travée de garage | camions +1 / +2 | aménagement |
| Police | commissariat, hôtel de police | Garage de patrouille | voitures +2 / +5 | aménagement |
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

L'administration, les communications et les parcs n'ont pas d'amélioration
dans cette étude : leurs effets sont encore peu simulés.

L'entretien d'un module vaut à peu près la même part de l'entretien du
service que ce qu'il ajoute (une aile qui donne +50 % de places coûte
environ +40 % d'entretien) : agrandir reste un peu moins cher que
construire à côté, mais pas gratuit. Son prix suit la même règle par
rapport au prix du service.

Certains modules demandent un **palier** de progression ou un nœud de
l'arbre (les filtres des centrales, par exemple) : c'est fixé au lot A2,
avec la fiche.

## Ce que l'on change dans la simulation

- `Service` reçoit `upgrades: Upgrades`, un petit ensemble de bits (un par
  module) ; vide pour tout service posé avant les règles 38.
- `enum Upgrade` décrit les modules : genres concernés, prix, entretien,
  effets, sorte. Les tables restent en entiers (`Fixed`, pourcentages en
  millièmes), sans flottant.
- Les grandeurs par genre deviennent des méthodes de `Service` qui partent
  de la valeur du genre et appliquent les modules (`service.school_places()`
  au lieu de `service.kind.school_places()`). Les fonctions par genre
  restent pour le menu de pose et les vignettes. Les ~60 appels changent
  mécaniquement, et un test vérifie que les deux donnent la même chose sans
  module.
- Nouvelles commandes : `Command::UpgradeService { id, upgrade }` et
  `Command::RemoveUpgrade { id, upgrade }`. Refus : module étranger au
  genre, déjà construit, pas assez d'argent, palier non atteint, règles
  trop anciennes ; pour une extension, les refus de la pose (`Blocked`,
  `TooSteep`, `NotOwned`…).
- Événements `SimEvent::ServiceUpgraded` et `ServiceUpgradeRemoved` (toast,
  son). L'annulation générique (`Command::Undo`) couvre l'achat.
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
| **A1** Socle | `Upgrade`, `Service::upgrades`, commandes d'achat et de démolition, prix et entretien au budget, effets sur l'éducation, la santé, les pompiers, la police et les déchets ; tests bit-exacts sans module | 38 |
| **A2** Fiche | section « Upgrades » de la fiche : boutons, prix, entretien, avant / après, raisons du gris, paliers et nœuds de l'arbre, toasts ; textes anglais | — |
| **A3** Rendu procédural | modules dessinés sur les 34 services procéduraux, fantôme au survol | — |
| **A4** Réseaux et transports | pompes, bassins, cuves, batteries, filtres, remises des dépôts et engins de voirie (effets sur l'eau, l'électricité, la pollution, les flottes) ; annexes procédurales des services du catalogue | 39 |
| **A5** Extensions | parcelle agrandie (cimetière, décharge, champ solaire, prison) : place libre, terrassement, refus, démolition, rendu | 40 |

A1 et A2 forment le premier ensemble jouable ; A3 rend les achats visibles.
A4 et A5 peuvent attendre ou changer d'ordre selon ce que la ville réclame
le plus.

## Questions ouvertes

- **Remboursement** : aucun à la démolition d'un module, comme pour un
  service. Une part (la moitié ?) serait plus douce, mais il faudrait le
  faire aussi pour les services.
- **Extensions** : agrandir une parcelle déjà entourée de routes ou de
  bâtiments sera souvent refusé. On peut aussi proposer de démolir ce qui
  gêne, mais ce serait un outil à part.
- **Héliports** (hôpital, police, pompiers) : ils demandent des véhicules
  volants dans la simulation. Ils restent hors de cette étude.
