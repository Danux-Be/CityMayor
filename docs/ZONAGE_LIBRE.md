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

Refus : hors du territoire, polygone qui se recoupe ou de moins de 3 sommets.
Les tuiles sous un bâtiment ou un service ne changent pas. Une zone peut
enjamber une rue : ce sont les parcelles qui l'évitent.

## Les parcelles

Elles partent **des rues**, car un bâtiment sans accès ne sert à rien. Pour
chaque côté de chaque route :

1. **Mesurer la profondeur zonée** tous les 2 m, perpendiculairement à la
   rue : jusqu'au bord de la zone, à une autre emprise (route, rail, service)
   ou à la moitié de l'îlot si la rue d'en face est zonée aussi.
2. **Couper en bandes** là où la zone change, où la profondeur saute, ou à un
   carrefour.
3. **Découper chaque bande en façades** de largeur variable, tirée d'une
   graine (route, côté, rang) ; le reste se répartit, sans parcelle résiduelle.
4. **Former la parcelle** : un quadrilatère calé sur la rue, rétréci s'il le
   faut pour rester dans la zone.

| Zone | Façade | Profondeur |
|---|---|---|
| Résidentielle | 12 à 28 m | 16 à 32 m |
| Commerciale | 12 à 36 m | 16 à 40 m |
| Industrielle | 24 à 64 m | 24 à 64 m |

Les valeurs sont un point de départ à régler en jeu. Une façade d'au moins
12 m garantit une tuile porteuse par parcelle (la diagonale d'une tuile fait
11,3 m). Le cœur d'un grand îlot reste un jardin : pour y bâtir, on y trace
une rue.

### Ce qui est bâti ne bouge plus

C'est le point délicat. Aujourd'hui `LotLayer` se recalcule en entier à chaque
route, sans risque puisque la grille de 8 m change peu. Avec des largeurs
variables, une rue ajoutée redécouperait des parcelles déjà bâties. Donc :

- une parcelle **bâtie est figée** : elle est reprise telle quelle, et le
  découpage se fait autour ;
- si sa route est coupée en deux par un carrefour, elle se rattache au
  tronçon qui passe devant sa façade ;
- si sa route disparaît, elle perd sa desserte, comme aujourd'hui ;
- seules les routes **touchées** par un tracé ou un zonage sont redécoupées.
  C'est aussi ce qui évite de refaire venir le gel corrigé en #82.

### Capacité

Un bâtiment vaut aujourd'hui une tuile (64 m²). Sa capacité suivra la
**surface de plancher** : emprise × étages, divisée par une surface par
habitant ou par emploi. Le réglage vise la même population par mètre de rue
qu'aujourd'hui, pour ne pas dérégler le budget, les paliers et les services.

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

## Lots

| Lot | Contenu | On valide sur |
|---|---|---|
| Z1 | Masque de 2 m, `ZoneShape`, polygone et pinceau, affichage | Une zone tracée le long d'une rue courbe |
| Z2 | Parcelles variables, parcelles bâties figées, découpage local | Un îlot en biais ; une rue ajoutée dans un quartier bâti |
| Z3 | Capacité à la surface, équilibrage, scénarios convertis | Population et budget de la démo comparés à la 0.0.7 |
| B1 | Volumes et toits procéduraux | Captures de quartiers |
| B2 | Façades et kit de pièces Blender | Captures de près |
| B3 | Styles de quartier, chantiers, montée de niveau | Une ville qui grandit |
| B4 | Mélange avec le catalogue, performances | Images par seconde, pose d'une route |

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
| Bâtiments déplacés ou perdus après une route | Parcelles figées, et un test qui ajoute et retire des routes au hasard |
| Le gel à la pose revient | Découpage local ; mesure avec `CITYMAYOR_ROADTEST=1` |
| Économie déréglée | Le lot Z3 compare la démo avant et après |
