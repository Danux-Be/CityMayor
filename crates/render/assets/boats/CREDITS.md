# Boats

The boats are modeled from scratch by `tools/blender/make_boats.py` (vertex colours, no texture). Their silhouettes and proportions follow reference photos from Wikimedia Commons; no livery, logo or name is copied:

- ferry: a 34 m harbour ferry in the style of the Hamburg harbour ferries (HADAG type 2000). It has a low hull with a heavy black fender, a fully glazed saloon, an open sun deck with a glass railing and benches, and a raised wheelhouse aft with forward-leaning windows;
- navire: a 92 m coastal passenger ship in the style of the Norwegian coastal ships. It has a black hull with a red band and a row of windows, white decks with regular windows, terraces stepping down aft, orange lifeboats on davits, a raked black funnel, a bridge with wings and radar masts;
- voilier and voilier_voiles: a 10 m cruising sloop with a low coachroof and a fractional rig, moored (main in its lazy bag, genoa furled) or under sail (cambered main and genoa with a UV strip);
- vedette: an 8 m bowrider with a navy band, a wraparound windscreen, cream upholstery, a folded bimini and a large outboard;
- porte_conteneurs: a 100 m feeder container ship. It has a blue hull with red antifouling, a white breakwater at the bow, red hatch coamings, bays of 20 ft and 40 ft containers stacked in rows and tiers, and a white accommodation house aft with a bridge, a radar mast and a funnel. The container colours are plain, with no company name or logo.

Reference photos (Wikimedia Commons):

- "Hadag Kehrwieder 2024.jpg";
- "Hadag-Fähre HAFENCITY im Kutterhafen Finkenwerder (1).jpg";
- "0611 PO Polarlys departing from Geiranger - starboard bow - V-P.jpg" and "0613 Polarlys departing from Geiranger - starboard side aft - V-P.jpg";
- "Sloop under full sail, close reaching, showing its fractional rig.jpg";
- "Interboot 2023, Friedrichshafen (P1120800).jpg";
- "Feeder ship Aura.jpg" and "Sven-D (IMO 9302243).jpg".

The hull below the waterline is flattened when drawn (the water is transparent). The passenger port, the marina and the ferry pier pontoon are part of `services.glb` (`tools/blender/make_services.py`). Running `make_boats.py` in an open Blender lays the six boats out side by side without exporting; `tools/blender/preview_boats.py` renders a contact sheet of the exported files.
