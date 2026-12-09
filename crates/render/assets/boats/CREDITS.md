# Boats

The boats are modeled from scratch by `tools/blender/make_boats.py`, with vertex colours (no texture):

- ferry: a 34 m passenger ferry with a bow ramp, two passenger decks, a wheelhouse and an open upper deck with benches;
- navire: a 92 m passenger ship (decks, funnel, lifeboats) that sails to the outside;
- voilier and voilier_voiles: a 10 m sailing boat, moored (sails furled) or under sail;
- vedette: an 8 m motor boat.

The hull below the waterline is flattened when drawn (the water is transparent). The passenger port, the marina and the ferry pier pontoon are part of `services.glb` (`tools/blender/make_services.py`).
