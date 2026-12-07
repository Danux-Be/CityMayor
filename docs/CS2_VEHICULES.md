# Les véhicules ne se traversent plus

Étude du 2026-12-07 : comment Cities: Skylines (CS1, CS2) et SimCity 4 (SC4)
font circuler leurs véhicules, ce qui clochait chez nous, et ce que fait le lot
« collisions » (`crates/render/src/vehicles.rs`).

## Ce qu'on sait des jeux de référence

| Jeu | Ce que disent les sources |
|---|---|
| SimCity 4 | Pas d'agents : les trajets domicile-travail sont calculés (plus court ou plus rapide chemin) et la congestion est un effet de capacité statistique. Les voitures visibles ne sont qu'un décor qui ne se gêne pas [1][2] |
| CS1 | Chaque véhicule suit une voie ; aux carrefours, il réserve son passage et regarde les véhicules proches de sa trajectoire. Des véhicules restent bloqués en charge forte ; le jeu finit par les faire disparaître (« despawn »). Le mod TM:PE laisse entrer un véhicule qui ne peut plus s'arrêter, pour qu'il ne s'immobilise pas au milieu du carrefour [3][4] |
| CS2 | « Chaque agent tient compte de tous les agents proches, à tout moment » ; changements de voie autour des obstacles ; répartition entre les voies selon les files aux feux [5] |
| CS2 (joueurs) | Changement de voie tardif au nœud le plus proche du carrefour ; véhicules qui attendent au carrefour avant de changer de voie [6] |

Non trouvé : le code réel des réservations de CS1 (`CheckOtherVehicles`
n'apparaît dans aucune source lisible) ni le détail des règles de CS2. Les
sources sont surtout des forums et des pages de présentation.

## Ce qui clochait chez nous

L'audit (contours au sol, 300 s de pointe sur la ville de démo, 20 images/s)
trouvait sur main 348 paires qui se chevauchaient (7 422 contacts sur 6 000
images) : 190 entre deux raccords d'un carrefour, 46 entre un raccord et une
voie, 63 aux changements de voie, 29 au stationnement, 19 aux apparitions. La conduite ne voyait que le véhicule de devant dans sa file,
plus quelques règles grossières par carrefour.

## Ce que fait le lot

1. **Trajectoires prévues.** Chaque véhicule proche d'un carrefour (ou dedans)
   projette ce qu'il va occuper (essieu avant tous les 1,5 m, sur une portée
   qui dépend de sa vitesse). Un véhicule retenu à sa ligne (rouge, orange où
   il peut s'arrêter, stop pas encore marqué) projette jusqu'à la ligne
   seulement.
2. **Contacts.** Pour deux trajectoires, on cherche où le pare-chocs de l'un
   entre dans le couloir de l'autre (deux demi-largeurs + 30 cm + débord en
   virage, l'essieu arrière coupant la courbe). Les niveaux différents (ponts)
   ne se coupent pas.
3. **Qui passe.** Dans l'ordre : celui dont le corps barre déjà la route de
   l'autre ; celui qui est déjà dans la zone ; celui qui est dans le carrefour
   avant celui qui arrive ; celui qui ne peut plus freiner ; la priorité (axe
   prioritaire ou vert > stop, cédez ou rouge) ; le tout-droit avant le
   tourne-à-gauche ; enfin le créneau (1,5 s). Après 12 s d'attente, un
   conducteur force le passage (les autres, pas engagés, s'arrêtent).
4. **Cycles.** Ces décisions deux à deux peuvent tourner en rond (A cède à B,
   B à C, C à A) : on cherche les cycles et on libère celui qui a le plus de
   droits.
5. **Attente à la ligne.** On ne s'engage pas dans un carrefour pour s'y
   arrêter : celui qui doit céder s'arrête à sa ligne.
6. **Changements de voie.** Pendant le glissement, le véhicule compte dans
   les deux voies, et regarde devant dans les deux.
7. **Garde-fou.** Après chaque pas, si le nouveau contour d'un véhicule touche
   un voisin qu'il ne touchait pas, le pas est annulé (arrêt sur place, retour
   dans sa voie). C'est un filet : il ne sert presque plus.
8. **Apparitions.** Un véhicule n'apparaît pas sur un autre, ni juste devant
   un véhicule lancé.

![File à un feu : chacun attend derrière la ligne, sans chevauchement](media/vehicles-queue.jpg)

## Mesures (ville de démo, 100 s de pointe, 60 images/s)

| | main | ce lot |
|---|---|---|
| Contacts entre contours (audit 300 s) | 7 422 (348 paires) | **0** |
| Pas annulés par le garde-fou | — | 1 |
| Coût | 0,41 ms/image | 0,93 ms/image |
| Distance parcourue | 144 000 m | 98 000 m |
| Retirés après 45 s de blocage | 11 | 26 |
| Arrêtés depuis 15 s à t = 100 s | 157 | 179 |

Le débit baisse d'un tiers : sur main, les véhicules passaient les uns à
travers les autres. Les blocages qui restent sont surtout des files derrière
un véhicule qui cède (comme dans CS1 en charge forte).

## Lots suivants

- Débit : voies de tourne-à-gauche dédiées, phases de feux par mouvement,
  feux adaptés à la charge.
- Choix de voie à l'approche selon les files (CS2), changement de voie plus
  tôt.
- Ronds-points (insertion par créneau, déjà prête dans la couche des
  conflits).
- Ne plus retirer un véhicule bloqué : le réacheminer.

## Sources

1. Hacker News, discussion sur le trafic de SC4 (commentaires) :
   https://news.ycombinator.com/item?id=41449372
2. Human Transit, « Is Sim City 4 Still Making Us Stupid? » :
   https://humantransit.org/?p=22882
3. Wiki de TM:PE, « Nodes, Segments, Lanes » :
   https://github.com/CitiesSkylinesMods/TMPE/wiki/Nodes,-Segments,-Lanes
4. Forum Steam de TM:PE (véhicules bloqués aux carrefours) :
   https://steamcommunity.com/workshop/filedetails/discussion/1637663252/3113655160551907397
5. Paradox, présentation de l'IA du trafic de CS2 :
   https://www.paradoxinteractive.com/games/cities-skylines-ii/features/traffic-ai
6. Forum Steam de CS2 (changements de voie) :
   https://steamcommunity.com/app/949230/discussions/0/4406291330030559509
