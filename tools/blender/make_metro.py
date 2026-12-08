"""Rame de métro de CityMayor (Blender, sans interface), modélisée ici.

    blender -b --factory-startup --python tools/blender/make_metro.py -- \\
        crates/render/assets/vehicles

Mêmes outils et même format que `make_train.py` (caisse, bogies, roues,
atlas et masque) ; deux caisses :
  metro.glb / .jpg / _masque.jpg          tête (la queue est la tête
                                          retournée)
  metro_milieu.glb / .jpg / _masque.jpg   voiture du milieu
Caisse plus étroite et plus basse que le train, trois portes larges par
flanc, bandeau à la couleur de la ligne, pas de pantographe (troisième
rail). Quatre caisses par rame dans le jeu (`metro::SEATS`).
"""

import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import make_train as t  # noqa: E402

t.PROFILE = [(-1.25, 0.55), (-1.40, 0.95), (-1.40, 1.25), (-1.38, 2.55), (-1.28, 3.25), (-0.80, 3.60),
             (0.80, 3.60), (1.28, 3.25), (1.38, 2.55), (1.40, 1.25), (1.40, 0.95), (1.25, 0.55)]
t.HEAD_HALF, t.MIDDLE_HALF = 9.6, 9.4
t.BOGIE, t.AXLES = 6.4, 1.05
t.WHEEL_R = 0.40
t.HEAD_DOORS = [-5.2, -0.2, 4.8]
t.MIDDLE_DOORS = [-6.4, -0.65, 5.1]
t.PANTOGRAPH = False
t.LIVERY = False

os.makedirs(t.OUT, exist_ok=True)
t.export("head", "metro")
t.export("middle", "metro_milieu")
