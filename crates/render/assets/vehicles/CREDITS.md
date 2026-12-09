# Vehicles

The vehicle models are derived from two packs by **comrade1280**, licensed under [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/):

- [Generic passenger car pack](https://sketchfab.com/3d-models/20f9af9b8a404d5cb022ac6fe87f21f5): citadine, compacte, berline, break, coupe, monospace, suv, tout_terrain, pickup, sportive
- [Generic civil service vehicles pack](https://sketchfab.com/3d-models/8ff2a13f30914932a70c7950cfa58465): taxi, fourgon, ambulance, police, pompiers (fire truck), benne (garbage truck), bus_scolaire, bus, voirie (road service truck), and the cab and chassis of camion

Changes made by `tools/blender/make_vehicles.py`: real-world scale, hidden faces, decals and dark headlight covers removed, wheels split out (dual rear wheels included), three levels of detail, one baked texture per vehicle with repaintable bodywork. autocar (coach) is the bus model stretched to 12.6 m with its body raised above new luggage holds. The box body of camion is new and uses [box_profile_metal_sheet](https://polyhaven.com/a/box_profile_metal_sheet) from Poly Haven (CC0).

The tram (tram, tram_milieu) is modeled from scratch by `tools/blender/make_tram.py`: a head car and a middle car with procedural textures; the tail of the three-car tram is the head car turned around.

The trains (train, train_milieu, intercite) are modeled from scratch by `tools/blender/make_train.py`: a driving car, a middle car and a streamlined intercity driving car, with procedural textures; the tail of each train is a driving car turned around.

The metro train (metro, metro_milieu) is modeled from scratch by `tools/blender/make_metro.py`, which reuses the tools of `make_train.py`: a lower, narrower body with three wide doors per side and no pantograph (third rail), with procedural textures; the tail is the head car turned around.

The freight train (fret_loco, wagon_conteneurs) is modeled from scratch by `tools/blender/make_freight_train.py`, which reuses the tools of `make_train.py`. It has an electric locomotive in the style of the Siemens Vectron, with a cab at each end, slatted side grilles and two pantographs. It also has a container flat wagon in the style of the Sgns type, with fish-belly side beams carrying a 40 ft and a 20 ft container. The textures are procedural, and the colours are plain, with no operator livery, name or logo. The reference photos come from Wikimedia Commons: "Vectron 193 289 Dresden Hbf.jpg" and "AAE Containerwagen Sgns.jpg".
