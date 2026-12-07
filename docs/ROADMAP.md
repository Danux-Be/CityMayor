# Feuille de route produit

## Exigences (fixées le 2026-11-26)

1. Jeu prévu pour l'i18n, avec des fichiers de langue séparés (`locales/`).
2. Anglais uniquement dans un premier temps.
3. Jeu le plus complet possible.
4. Bâtiments avec plusieurs stades de construction.
5. Blender pour modéliser les bâtiments quand il le faut.
6. Routes de divers types : chantiers, une et deux voies, sens unique ou double sens, avenues, autoroutes…
7. Ronds-points.
8. Textures les plus détaillées possible.
9. Niveau d'un jeu commercial actuel (référence : Cities: Skylines 2).

## Étapes

| # | Étape | Contenu | État |
|---|---|---|---|
| 1 | i18n | `city-i18n` (Fluent), `locales/en`, clés de message dans `sim-core`, tests de complétude | fait |
| 2 | Routes | catalogue de types (chemin, rue 2 voies, sens unique 1 et 2 voies, avenue 4 voies, boulevard à terre-plein, autoroute 2×2 et 2×3 avec bretelles), chantier de route (route en construction, coût, durée) | fait (sauf coût de construction et échangeurs dénivelés) |
| 3 | Ronds-points | nœud giratoire dans le graphe (sens de circulation, priorité), géométrie et marquages, outil de pose | fait (sauf outil de pose, qui vient avec le HUD) |
| 4 | Construction des bâtiments | stades dans `sim-core` (terrain préparé → fondations → gros œuvre → finitions → occupé), progression déterministe, rendu de chaque stade (palissade, fondations, échafaudages, grue) modélisé dans Blender | fait |
| 5 | HUD et outils | barre d'outils, zonage au pinceau, tracé de routes courbes, démolition, panneaux (budget, demande, infos), vitesse du temps ; tous les textes traduits | fait (budget avec impôts réglables, panneau d'infos, vues zonage / valeur foncière / desserte ; les autres vues arriveront avec leurs systèmes) |
| 6 | Rendu commercial | textures 2K avec normales et rugosité en jeu, plus de modèles de bâtiments par niveau de richesse, nuit et fenêtres éclairées, eau réfléchissante, occlusion ambiante | fait : cycle jour/nuit, fenêtres et lampadaires allumés, eau, occlusion ambiante, halo, SMAA (PR #9) ; relief et rugosité modélisés par couche, styles selon la richesse (villa, béton préfabriqué, moderne) (PR #10) |
| 6b | Niveaux de détail des bâtiments | version lointaine allégée de chaque carré de ville (échafaudages, grues, palissades, engins simplifiés), bascule selon le préréglage | fait : 11× moins de sommets au loin, +31 % d'images/s sur le tour (PR #11) |
| 6c | Catalogue de bâtiments | 153 bâtiments Blender en 12 familles et 62 bâtiments d'angle (résidentiel, mixte, commerce, bureaux, industrie, stockage), parcelles voisines réunies au rendu, étude de Cities: Skylines II (`docs/CS2_BATIMENTS.md`) | fait (reste : profondeurs déclinées) |
| 6d | Bâtiments de services | 55 modèles Blender en 12 familles (éducation, santé, pompiers, police, administration, communications, électricité, eau, déchets, transports, voirie, parcs), pose au bord des routes, parcelle mise à plat, coût, démolition | fait pour les modèles et la pose (restent : effets, entretien, agrandissements, rails, port, aéroport) |
| 6e | Habitants | personnages animés, foule sur les trottoirs, traversées, part de la marche | en partie : 16 personnages (3 niveaux de détail, 5 mouvements), étude des déplacements (`docs/CS2_PIETONS.md`), foule sur les trottoirs (lot A), traversées aux passages et voitures qui cèdent (lot B), choix du mode dans la simulation et vue Piétons (lot C), feux piétons sur l'horloge des feux (lot D) ; arrêts, bancs, loisirs à faire |
| 7 | Trafic | A* déterministe, véhicules animés, feux et priorités, overlay de trafic | en partie : trajets domicile-travail, A* déterministe, charge des routes, vue Trafic (lot 1) ; véhicules animés (lot 2) ; feux, stops, cédez-le-passage et axes prioritaires respectés (lot 3 : feux dessinés et conduite sur la même horloge de jeu, arrêt complet au stop, créneau de 3 s devant un prioritaire, pas d'entrée dans un carrefour sans place pour en sortir) ; collisions (lot 4 : trajectoires prévues et priorités aux carrefours, aucun véhicule n'en traverse un autre, voir `docs/CS2_VEHICULES.md`) ; feux à cycle fixe, pas de voies de tourne dédiées |
| 7b | Terrain | 7 lots : terrassement, génération réaliste, nouvelle partie, cartes plus grandes, eau, ressources et climat, rendu des sols | fait : lot 1 (monter, baisser, niveler, adoucir, pente ; aperçu, courbes de niveau, coût, verrous, annulation générique, `World::altitude_at`) ; lot 2 fait (érosion à deux échelles, affluents, falaises et plages aux méandres, 60 % constructibles garantis ; nouvelles parties seulement) ; lot 3 fait (écran « Nouvelle partie » : 5 types de carte, graine, aperçu et statistiques ; littoral et archipel) ; lot 4 fait (cartes de 8 × 8 km en 256 parcelles de 512 m à acheter, 16 au départ ; génération accélérée, ébauche immédiate au menu ; vues du sol limitées à la fenêtre visible) ; lot 5 fait (grandes cartes : affluents en pente et lacs perchés, eau par tuile, crues annoncées avec dégâts, barrages et retenues, vue des zones inondables ; le fleuve et la mer restent à 0 m) ; lot 6 fait (grandes cartes : terres fertiles, minerai, pétrole et nappes avec leurs vues, redevances des usines sur gisement ; saisons, température, pluie et neige, déneigement au budget ; les gisements ne s'épuisent pas et les nappes attendent le réseau d'eau) ; lot 7 fait (huit couches avec relief, mélange par hauteur, roche sur trois axes, fin des bandes vues d'aplomb ; peinture du sol gratuite et annulable ; biomes tempéré, boréal et méditerranéen sur les grandes cartes ; ≈ 1,5 ms par image de plus) |
| 8 | Services et économie | électricité, eau, police, santé, éducation, pollution, niveaux de bâtiments, budget détaillé | en cours : étude et lots dans `docs/CS2_SERVICES.md` ; lot 1 électricité fait (`sim-core/src/power.rs`, règles 4) ; lot 2 eau et égouts fait (`sim-core/src/waterworks.rs`, règles 5) ; lot 3 pollution fait (`sim-core/src/pollution.rs`, règles 6) ; lot 4 haute tension et échanges fait (`sim-core/src/transmission.rs`, règles 7) ; reste 5 fiches et alertes |
| 9 | Production | sauvegarde/chargement, options (langue, graphismes), menus, sons | en partie : écran du studio, menu principal, chargement, menu pause, sauvegardes par rejeu du journal et réglages faits ; sons et sauvegarde par instantané à venir |
