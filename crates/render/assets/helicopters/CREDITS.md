# Helicopters

The helicopters are modeled from scratch by `tools/blender/make_helicopters.py` (vertex colours, no texture). The airframe is a generic light twin-engine emergency helicopter: a bulged glazed cabin, an engine deck with intakes and exhausts, a slim tail boom, a shrouded tail rotor in the fin, a horizontal stabiliser with endplates and a skid gear. No reference model, manufacturer, operator livery, logo, name or registration is copied. The three liveries are invented:

- helico_sante: white, a red lower body and a yellow cheatline, a rescue hoist;
- helico_police: white, a navy lower body and a light blue cheatline, a camera ball and a searchlight;
- helico_pompiers: red, a white cheatline and a yellow fin tip, a cargo hook.

The moving parts are separate files with their origin on their axis: helico_rotor (four-blade main rotor), helico_queue (tail rotor blades) and helico_seau (water bucket under its sling). Each airframe has its nose along +X and its origin on the ground under the mast.
