# Planes

The planes are modeled from scratch by `tools/blender/make_planes.py` (vertex colours, no texture). Their silhouettes and proportions follow reference photos from Wikimedia Commons. The livery is invented (white, a teal cheatline, a navy fin); no airline livery, logo, name or registration is copied:

- tourisme: a 9 m four-seat high-wing light plane in the style of the Cessna 172, with a strut-braced wing, a fixed tricycle gear with wheel fairings and a two-blade propeller;
- regional: a 27 m high-wing twin turboprop in the style of the ATR 72, with a T-tail, six-blade propellers, main gear sponsons and a row of oval windows;
- long_courrier: a 61 m wide-body twinjet in the style of the Airbus A330, with swept wings and winglets, two high-bypass engines on pylons, a six-wheel main gear and a long row of windows;
- cargo: the same airframe as a freighter in the style of the Airbus A330-200F, with no windows, a single forward door, a large main-deck cargo door on the left side and the nose-gear fairing under the nose. It uses the same invented livery.

Reference photos (Wikimedia Commons):

- "N12774 Cessna 172M side.jpg" and a Cessna 172N parked at Emerald Airport;
- "YU-ASE Air Serbia ATR 72-600 at Zagreb Airport - side.jpg" and "UNI Air ATR 72-600 B-17005 Taxiing at Taipei Songshan.jpg";
- "Air China Airbus A330 Side View.jpg" and "AirAsia X Airbus A330 9M-XXQ Perth 2024 (02).jpg";
- "Leipzig Halle Airport European Air Transport Leipzig DHL Airbus A330-243F D-ALMA (DSC04687).jpg" (shape only).

Each model has its nose along +X and its origin on the ground under the main gear. The airfield, the regional airport and the international airport (runways, taxiways, aprons, terminals, towers, hangars, jet bridges) are part of `services.glb` (`tools/blender/make_services.py`).
