# Bâtiments de services procéduraux

Étude du 2026-12-16. Les immeubles des zones sont procéduraux depuis le
zonage libre (lots B1 à B4) : ils épousent leur parcelle et prennent le
caractère de leur quartier. Les services, eux, restent des modèles Blender
figés. Ce document dit ce que l'on change, ce que l'on garde, et dans quel
ordre.

## Ce que fait le jeu aujourd'hui

| Étape | Code | Limite |
|---|---|---|
| Poser | `Command::BuildService` : une parcelle de `ServiceKind::size` tuiles, face à la route | Taille fixe par genre |
| Dessiner | `urban::push_service`, `catalog::ServiceDesign` : un modèle de `services.glb` (`tools/blender/make_services.py`), près et loin | Le même bâtiment partout, quel que soit le quartier |
| Fantôme, vignettes, démolition | `urban::service_model` | Même modèle |

Une mairie de brique au milieu des pierres de taille, ou la même école dans
chaque quartier, détonnent à côté des immeubles procéduraux.

## Ce que l'on veut

- Les bâtiments **civiques et les dépôts** se construisent comme les
  immeubles : des volumes (`massing::Block`), une peau tirée du **quartier**
  (brique, pierre, enduit, moderne), des toits et un habillage. Deux mairies
  de deux quartiers diffèrent, mais restent reconnaissables.
- Chaque **programme** garde sa signature : portique et horloge de la
  mairie, cour et préau de l'école, portes rouges de la caserne, tour et
  hélistation de l'hôpital, grandes halles des dépôts. Le pictogramme du
  service (`Layer::ServiceSigns`) reste sur la façade.
- Le dessin ne dépend que du **genre**, de la **parcelle** et de
  l'**identifiant** du service : rien à sauvegarder, rien dans la
  simulation, pas de version de règles. Une partie ancienne prend le nouveau
  dessin.
- Le fantôme, les vignettes du menu et la cible de démolition passent par
  le même générateur (`service_model`).
- Mêmes budgets que le catalogue : 5 000 sommets de près, 400 de loin.

## Ce que l'on garde au catalogue

Les ouvrages dont la forme fait le sens : centrales (charbon, gaz,
nucléaire, géothermie, solaire), éolienne, station d'épuration, décharge,
incinérateur, tour de télécommunications, mât radio, tour de guet,
aéroports, ports, fret, marina, gare, parcs, cimetière, crématorium.

Le lot S5 devait leur ajouter des clôtures et des annexes. Mesurés, ces
modèles remplissent pourtant toute leur parcelle, jusqu'à moins d'un mètre
de la rue, et la moitié ont déjà leur grillage ; ils sont presque
entièrement peints en couleurs unies, si bien qu'un bardage de quartier
n'y changerait rien. S5 refait donc à la place les petits ouvrages, qui
tiennent au quartier : château d'eau, station de pompage, puits de
captage, poste de transformation, batteries, sortie d'égout.

## Les programmes

| Programme | Services | Composition |
|---|---|---|
| Hall civique | Mairie, aide sociale, banque centrale, poste | Corps symétrique sur rue, avant-corps à portique (colonnes, fronton, marches), horloge ou campanile pour la mairie, mâts à drapeaux, parvis |
| École | École, lycée, collège, université | Ailes en L ou en U autour d'une cour, préau, terrain de sport ; campus de plusieurs corps autour d'une pelouse pour l'université |
| Soins | Cabinet médical, hôpital | Hôpital : socle et barre haute, auvent des urgences, hélistation sur le toit, croix ; cabinet : deux niveaux et auvent |
| Secours | Petite et grande caserne, base d'hélicoptères, commissariat, hôtel de police, prison, abri d'urgence | Remise à grandes portes (rouges pour les pompiers), tour de séchage des tuyaux, cour de stationnement, enceinte et miradors pour la prison |
| Dépôts et halles | Dépôts de bus, de taxis, de trams, entretien des routes et des parcs, tri postal, recyclage, parking, parking automatique, gare routière, station de métro | Halle à sheds ou à voûte, portes et quais, cour peinte, bureaux en tête ; édicule pour le métro |

## Lots

| Lot | Contenu | On valide sur |
|---|---|---|
| S1 | Générateur (`civic.rs`) et halls civiques : mairie, aide sociale, banque, poste (fait) | La carte « services » : les quatre dans deux quartiers |
| S2 | Écoles : ailes, cour, préau, terrain ; campus universitaire (fait) | Les quatre écoles, de près et de loin |
| S3 | Soins et secours (fait) | Hôpital, casernes, police, prison |
| S4 | Dépôts et halles (fait) | Les onze dépôts et halles |
| S5 | Petits ouvrages : château d'eau, pompes, transformateur, batteries, sortie d'égout (fait) | Les six, de près et de loin |

## Points d'attention

- **Quartier.** `District::at(centre de la parcelle)` choisit la peau ; la
  graine est l'identifiant du service (le fantôme prend le quartier du
  curseur, avec une graine fixe).
- **Parcelle.** Les services ont un sol plat au niveau de la rue
  (`service_floor`) : pas de terrassement à reprendre.
- **Arbres.** Les arbres plantés par les modèles (`ServiceDesign::trees`)
  sont remplacés par ceux du générateur, aux mêmes règles d'arbres
  (`tree_allowed`).

## Ce que fait S1

- `crates/render/src/civic.rs` : `Program::of` dit quels services sont
  procéduraux, `Civic::of(genre, parcelle)` compose le bâtiment, `push` le
  dessine avec son sol, `push_building` sans le sol (fantôme), `trees` donne
  ses arbres. `urban::push_service`, `service_model` et
  `service_tree_spots` passent par lui avant le catalogue.
- Halls : corps sur rue de deux ou trois niveaux en retrait d'un parvis,
  avant-corps central en travées entières, fenêtres creusées sur rue.
  Quartiers anciens : toit en croupe aux tuiles ou à l'ardoise du quartier,
  corniche, fronton ; perron, portique à colonnes et estrade pour la mairie
  et la banque. Moderne : toit plat, avant-corps vitré, marquise.
- Mairie : ailes arrière en U, beffroi à quatre horloges, trois mâts.
  Banque : aile arrière centrale. Poste : marquise jaune, cour de service.
  Aide sociale : marquise orange.
- Pictogramme du service sur un caisson au-dessus de l'entrée ; bancs et
  jardinières du kit sur le parvis.
- Vérification : `CITYMAYOR_TOUR=1 CITYMAYOR_SERVICES=civic` pose les quatre
  halls dans chacun des quatre quartiers (`scene::civic_parade`) et prend
  une vue de chacun. Vignettes du menu régénérées
  (`tools/ui/make_thumbnails.sh`).
- Test : `halls_fit_their_parcel_and_budget_in_every_district` (budgets de
  près et de loin, rien hors de la parcelle, quatre quartiers vus).

## Ce que fait S2

- `Program::School` : école, lycée, collège, université.
- École : corps sur rue de deux niveaux, ailes en U d'un niveau autour
  d'une cour goudronnée, terrain de basket peint et ses paniers, préau sur
  poteaux contre le corps sur rue, marquise bleue.
- Lycée et collège : le corps sur rue prend les trois cinquièmes de la
  façade, une aile et un gymnase (soubassement de brique ou bardage,
  bandeau vitré) entourent la cour, et le terrain de sport court sur toute
  la profondeur à côté, avec sa piste, ses lignes et ses buts. Marquises
  verte et rouge.
- Université : corps sur rue à perron et portique (quartiers anciens),
  deux pavillons latéraux détachés, bibliothèque au fond sous le toit du
  quartier, avec un beffroi à horloges ; pelouse au milieu, allées en
  croix, arbres aux coins.
- Les arbres évitent désormais la cour, le terrain et les bâtiments.
- Carte `CITYMAYOR_SERVICES=civic` : une rangée par quartier et par
  famille, et une vue de dos de chaque bâtiment.

## Ce que fait S3

- `Program::Care` (cabinet médical, hôpital) et `Program::Rescue`
  (casernes, base d'hélicoptères, commissariat, hôtel de police, prison,
  abri d'urgence).
- Cabinet médical : corps sur rue à marquise verte et croix, parking
  derrière.
- Hôpital : socle de deux niveaux sur toute la façade, barre haute de six
  à huit niveaux au fond du socle, croix en façade et hélistation sur son
  toit ; aile de soins et parking derrière ; auvent rouge des urgences au
  bout de la façade, relié à la rue par une allée goudronnée.
- Casernes : remise à grandes portes rouges et linteau sombre à gauche,
  bureaux à droite, aire bétonnée devant les portes, tour de séchage des
  tuyaux derrière les bureaux, cour de service au fond.
- Base d'hélicoptères : bureaux sur rue, hangar à deux portes au fond, deux
  hélistations sur une aire bétonnée.
- Commissariat et hôtel de police : bandeau bleu au-dessus du
  rez-de-chaussée, marquise bleue, antenne sur le toit, parking derrière ;
  l'hôtel de police a un perron et un portique dans les quartiers anciens,
  des ailes en U et son parking dans la cour.
- Prison : bâtiment d'accueil sur rue, enceinte de six mètres et miradors
  vitrés aux coins, bâtiments de cellules en T et deux cours de promenade.
- Abri d'urgence : bureaux à toit plat, halle de stockage aux portes
  orange, sirène sur le toit, parking derrière.
- Hôpital, hôtel de police, prison, base d'hélicoptères et abri ont un toit
  plat dans tous les quartiers ; les autres prennent le toit du quartier.

## Ce que fait S4

- `Program::Depot` : dépôts de bus, de taxis et de trams, entretien des
  routes et des parcs, tri postal, recyclage, parking à niveaux, parking
  automatique, gare routière, station de métro.
- Bureaux en tête sur rue (peau et toit du quartier, marquise de la
  couleur du service), halle à droite jusqu'au fond. Halle de brique
  industrielle à sheds vitrés dans le quartier de brique, enduite à deux
  pans dans la pierre et l'enduit, bardée à toit plat dans le moderne.
- Dépôt de bus : baies ouvertes, deux bus qui sortent, remisage peint
  derrière les bureaux. Dépôt de trams : halle à voûte, voies au sol
  jusqu'à la rue, rames à moitié sorties.
- Gare routière : quais surélevés sous un grand abri, cars à quai.
  Dépôt de taxis : carport et deux rangées de taxis.
- Entretien des routes : portes orange, camion, dôme à sel. Entretien des
  parcs : portes vertes, camion, serre.
- Tri postal : longue façade de quais jaunes et camions à quai.
  Recyclage : halle ouverte, cases à matériaux et leurs tas colorés.
- Parking à niveaux : dalles en bandeau sur un cœur sombre, cage
  d'escalier vitrée, voitures sur le toit. Parking automatique : tour
  bardée à fente vitrée.
- Station de métro : parvis pavé, édicule vitré, escalier à ciel ouvert et
  son garde-corps, totem.
- Les véhicules garés sont de simples volumes, dessinés de près seulement.

## Ce que fait S5

- `Program::Works` : château d'eau, station de pompage, puits de captage,
  poste de transformation, batteries, sortie d'égout.
- Chacun a un local technique à la peau et au toit du quartier, avec sa
  porte et son pictogramme. Une clôture à poteaux et lisses entoure la
  parcelle, avec un portail sur rue.
- La cour est en gravier gris mêlé de terre : plaques de terre tassée
  devant la porte, à l'entrée et çà et là ; une piste de terre va du
  portail au local, creusée de deux ornières sombres avec une bande
  herbeuse au milieu ; des touffes de mauvaises herbes poussent au pied de
  la clôture, du local et entre les ornières (de près seulement).
- Château d'eau : fût et évasement dans la pierre du quartier, cuve claire
  à bandeau sombre, toit conique du quartier, pictogramme sur la cuve.
- Station de pompage : salle des pompes de deux niveaux, réservoir enterré
  sous un tertre gazonné, cheminées d'aération, conduites bleues.
- Puits de captage : trois têtes de puits et leurs conduites jusqu'au
  local.
- Poste de transformation : transformateurs à radiateurs et traversées,
  câbles jusqu'au portique d'arrivée.
- Batteries : rangées de conteneurs blancs à grilles de ventilation.
- Sortie d'égout : conduite du local au canal bétonné, tête de rejet, eau
  sombre.
- Carte `CITYMAYOR_SERVICES=civic` : 416 tuiles, une rangée d'ouvrages par
  quartier.
