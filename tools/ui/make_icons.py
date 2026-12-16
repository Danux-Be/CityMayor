#!/usr/bin/env python3
"""Icônes de l'interface de CityMayor : dessins originaux, en traits.

Chaque icône est un petit SVG de 48 × 48 (traits blancs arrondis de 3 px,
quelques aplats) ; `make_icons.sh` les assemble en un atlas PNG de cases
de 96 px, teinté ensuite par l'interface. L'ordre de `ICONS` est celui de
`crates/render/src/icons.rs` (à garder en phase : le test de l'atlas compare
les noms).
"""

import sys
from pathlib import Path

S = 'stroke="white" stroke-width="3.4" stroke-linecap="round" stroke-linejoin="round" fill="none"'
T = 'stroke="white" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round" fill="none"'
F = 'fill="white"'
H = 'fill="white" fill-opacity="0.35"'


def p(d, style=S):
    return f'<path d="{d}" {style}/>'


def c(x, y, r, style=S):
    return f'<circle cx="{x}" cy="{y}" r="{r}" {style}/>'


def r(x, y, w, h, rx=2, style=S):
    return f'<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="{rx}" {style}/>'


def house(x, y, s=1.0, style=S):
    """Maison : toit et corps, coin bas gauche en (x, y)."""
    w, h = 16 * s, 11 * s
    return p(f"M{x} {y} v{-h} l{w / 2} {-7 * s} l{w / 2} {7 * s} v{h} z", style)


ICONS = {
    # --- barre d'outils
    "roads": p("M14 42 L20 6 M34 42 L28 6") + p("M24 10 v5 M24 21 v6 M24 33 v6", T),
    "roundabout": c(24, 24, 8) + p("M24 4 v8 M24 36 v8 M4 24 h8 M36 24 h8") + p("M30 18 l2 -4 l2 4", T),
    "zoning": r(6, 6, 16, 16, 2, H) + r(26, 6, 16, 16) + r(6, 26, 16, 16) + r(26, 26, 16, 16, 2, H),
    "services": p("M24 5 l17 8 v3 h-34 v-3 z") + p("M11 20 v15 M19 20 v15 M29 20 v15 M37 20 v15") + p("M6 40 h36"),
    "bulldoze": p("M6 34 h22 v-10 h-8 l-4 -8 h-8 v18") + c(11, 38, 4) + c(23, 38, 4) + p("M28 30 l8 -12 l6 4 l-2 14 h-6"),
    "terrain": p("M3 40 L17 16 L25 28 L31 20 L45 40 Z") + p("M14 21 l3 3 l3 -3", T),
    "paint": p("M30 6 l12 12 l-16 16 l-12 -12 z") + p("M14 22 c-6 4 -10 10 -8 20 c8 2 14 -2 18 -8") + c(36, 38, 3, F),
    "land": p("M6 12 l12 -4 l12 4 l12 -4 v28 l-12 4 l-12 -4 l-12 4 z") + p("M18 8 v28 M30 12 v28", T),
    "dam": p("M6 10 h8 l4 30 h-12") + p("M22 16 c4 -3 8 3 12 0 s8 3 10 0 M22 26 c4 -3 8 3 12 0 s8 3 10 0 M22 36 c4 -3 8 3 12 0 s8 3 10 0", T),
    "power_line": p("M24 4 L14 44 M24 4 L34 44 M17 30 h14 M19 20 h10 M10 12 h28") + p("M10 12 v4 M38 12 v4", T),
    "transport": r(9, 6, 30, 30, 6) + p("M9 22 h30") + c(16, 29, 2, F) + c(32, 29, 2, F) + p("M14 36 v6 M34 36 v6") + p("M18 11 h12", T),
    "info_views": p("M4 24 c6 -10 14 -14 20 -14 s14 4 20 14 c-6 10 -14 14 -20 14 s-14 -4 -20 -14 z") + c(24, 24, 7) + c(24, 24, 2, F),
    # --- barre du haut
    "population": c(17, 15, 6) + p("M5 40 c0 -10 6 -14 12 -14 s12 4 12 14") + c(33, 17, 5, T) + p("M33 26 c6 0 10 4 10 13", T),
    "funds": c(24, 24, 18) + p("M30 16 c-2 -3 -12 -4 -12 2 c0 6 13 4 13 10 c0 6 -11 5 -13 2 M24 11 v4 M24 33 v4"),
    "date": r(6, 9, 36, 33, 4) + p("M6 18 h36 M15 5 v8 M33 5 v8") + r(13, 24, 6, 5, 1, F) + r(21, 24, 6, 5, 1, H) + r(29, 24, 6, 5, 1, H),
    "weather": c(18, 18, 7) + p("M18 4 v3 M6 18 h3 M9 9 l2 2 M27 9 l-2 2") + p("M18 40 h18 a7 7 0 0 0 0 -14 a9 9 0 0 0 -17 2 a6 6 0 0 0 -1 12 z"),
    "development": p("M24 4 l5.6 12 l13 1.6 l-9.6 9 l2.6 13 l-11.6 -6.4 l-11.6 6.4 l2.6 -13 l-9.6 -9 l13 -1.6 z"),
    "milestone": p("M12 44 V6") + p("M12 8 h24 l-5 7 l5 7 h-24", S) + p("M12 8 h24 l-5 7 l5 7 h-24 z", H),
    "demand": p("M8 40 V24 M20 40 V12 M32 40 V20") + p("M40 40 V30", T) + p("M4 42 h40", T),
    "alerts": p("M24 5 L44 40 H4 Z") + p("M24 18 v10") + c(24, 34, 2, F),
    "budget": p("M6 14 h32 a4 4 0 0 1 4 4 v20 a4 4 0 0 1 -4 4 h-28 a4 4 0 0 1 -4 -4 z M6 14 l26 -8 l3 8") + r(30, 23, 12, 10, 3) + c(36, 28, 2, F),
    "pause": r(13, 10, 7, 28, 2, F) + r(28, 10, 7, 28, 2, F),
    "play": p("M15 9 L37 24 L15 39 Z", F),
    "fast": p("M7 11 L24 24 L7 37 Z M25 11 L42 24 L25 37 Z", F),
    "fastest": p("M3 12 L16 24 L3 36 Z M17 12 L30 24 L17 36 Z M31 12 L44 24 L31 36 Z", F),
    "close": p("M14 14 L34 34 M34 14 L14 34"),
    "lock": r(11, 21, 26, 21, 4) + p("M17 21 v-6 a7 7 0 0 1 14 0 v6") + c(24, 31, 2.5, F),
    "check": p("M10 25 l9 9 l19 -20"),
    "points": c(24, 24, 18) + p("M24 13 l3.2 6.8 l7.4 0.9 l-5.4 5.1 l1.4 7.3 l-6.6 -3.6 l-6.6 3.6 l1.4 -7.3 l-5.4 -5.1 l7.4 -0.9 z", F),
    "menu": p("M8 13 h32 M8 24 h32 M8 35 h32"),
    "sound": p("M6 19 h8 l10 -9 v28 l-10 -9 h-8 z") + p("M31 17 c3 4 3 10 0 14 M36 12 c6 7 6 17 0 24"),
    "camera": r(5, 14, 38, 26, 5) + c(24, 27, 8) + p("M16 14 l4 -6 h8 l4 6"),
    "next": p("M18 10 L32 24 L18 38"),
    "previous": p("M30 10 L16 24 L30 38"),
    "plus": p("M24 10 v28 M10 24 h28"),
    "minus": p("M10 24 h28"),
    "undo": p("M14 18 h16 a10 10 0 0 1 0 20 h-12") + p("M20 10 l-8 8 l8 8"),
    # --- routes
    "straight": p("M8 40 L40 8") + c(8, 40, 3, F) + c(40, 8, 3, F),
    "curved": p("M8 40 C8 18 30 40 40 8") + c(8, 40, 3, F) + c(40, 8, 3, F),
    "road_gravel": p("M14 44 L20 4 M34 44 L28 4") + c(22, 14, 1.5, F) + c(27, 22, 1.5, F) + c(21, 30, 1.5, F) + c(26, 38, 1.5, F),
    "road_street": p("M12 44 L18 4 M36 44 L30 4") + p("M24 8 v6 M24 20 v7 M24 33 v8", T),
    "road_one_way": p("M12 44 L18 4 M36 44 L30 4") + p("M24 36 V14 M18 20 l6 -7 l6 7"),
    "road_avenue": p("M6 44 L14 4 M42 44 L34 4") + p("M23 4 L22 44 M25 4 L26 44", T) + p("M15 30 v6 M33 30 v6", T),
    "road_boulevard": p("M4 44 L12 4 M44 44 L36 4") + p("M20 44 L22 4 h4 L28 44 z", H) + c(24, 14, 2.5, F) + c(24, 30, 3, F),
    "road_highway": p("M4 44 L12 4 M44 44 L36 4 M21 44 L23 4 M27 44 L25 4") + p("M12 20 v6 M36 20 v6", T),
    "road_ramp": p("M8 44 L14 4") + p("M20 44 C20 28 30 22 40 8") + p("M36 8 h5 v5", T),
    "roundabout_small": c(24, 24, 6) + p("M24 4 v12 M24 32 v12 M4 24 h12 M32 24 h12"),
    "roundabout_large": c(24, 24, 12) + c(24, 24, 5, H) + p("M24 2 v10 M24 36 v10 M2 24 h10 M36 24 h10"),
    "interchange_cloverleaf": p("M2 20 h44 M2 28 h44 M24 2 v44") + c(14, 10, 5, T) + c(34, 10, 5, T) + c(14, 38, 5, T) + c(34, 38, 5, T),
    "interchange_diamond": p("M2 20 h44 M2 28 h44 M24 2 v44") + p("M4 20 C12 20 16 10 24 10 C32 10 36 20 44 20 M4 28 C12 28 16 38 24 38 C32 38 36 28 44 28", T),
    "interchange_parclo": p("M2 20 h44 M2 28 h44 M24 2 v44") + c(14, 10, 5, T) + c(34, 38, 5, T) + p("M6 20 C10 16 16 12 24 12 M42 28 C38 32 32 36 24 36", T),
    # --- zones
    "zone_residential": house(8, 40, 1.0) + house(26, 40, 0.9, T) + p("M14 40 v-7 h4 v7"),
    "zone_commercial": p("M6 18 l4 -10 h28 l4 10 z") + p("M6 18 c0 4 9 4 9 0 c0 4 9 4 9 0 c0 4 9 4 9 0 c0 4 9 4 9 0") + p("M9 22 v18 h30 v-18") + r(14, 28, 9, 12, 1, H),
    "zone_industrial": p("M4 42 V24 l10 -6 v6 l10 -6 v6 l10 -6 V42 Z") + p("M36 42 V8 h6 v34") + p("M38 4 c2 -2 5 0 6 -2", T),
    "polygon": p("M10 12 L34 6 L42 30 L22 42 L6 30 Z") + c(10, 12, 3, F) + c(34, 6, 3, F) + c(42, 30, 3, F) + c(22, 42, 3, F) + c(6, 30, 3, F),
    "zone_none": r(8, 8, 32, 32, 3) + p("M8 40 L40 8"),
    # --- familles de services
    "education": p("M4 18 L24 9 L44 18 L24 27 Z") + p("M12 22 v10 c6 6 18 6 24 0 v-10") + p("M44 18 v12", T),
    "health": r(6, 6, 36, 36, 8) + p("M24 14 v20 M14 24 h20", 'stroke="white" stroke-width="5" stroke-linecap="round" fill="none"'),
    "fire": p("M24 44 c-10 0 -15 -7 -15 -14 c0 -8 6 -11 6 -19 c5 3 7 7 7 11 c2 -4 3 -9 1 -16 c9 4 17 14 17 24 c0 7 -6 14 -16 14 z") + p("M24 44 c-4 0 -6 -3 -6 -6 c0 -4 4 -6 4 -10 c4 3 8 6 8 10 c0 3 -2 6 -6 6 z", H),
    "police": p("M24 4 L40 10 V22 C40 33 32 40 24 44 C16 40 8 33 8 22 V10 Z") + p("M24 14 l2.6 5.4 l5.8 0.8 l-4.2 4 l1 5.8 l-5.2 -2.8 l-5.2 2.8 l1 -5.8 l-4.2 -4 l5.8 -0.8 z", F),
    "administration": p("M6 42 h36 M8 38 h32 M10 18 h28 M24 6 l16 9 h-32 z") + p("M14 22 v12 M21 22 v12 M27 22 v12 M34 22 v12"),
    "communications": p("M24 44 V22") + c(24, 18, 3, F) + p("M16 10 c-5 5 -5 11 0 16 M32 10 c5 5 5 11 0 16 M10 4 c-8 8 -8 20 0 28 M38 4 c8 8 8 20 0 28", T),
    "electricity": p("M27 4 L10 27 H23 L20 44 L38 19 H25 Z"),
    "water": p("M24 4 C24 4 10 20 10 30 a14 14 0 0 0 28 0 C38 20 24 4 24 4 Z") + p("M17 31 a7 7 0 0 0 7 7", T),
    "garbage": p("M8 12 h32 M18 12 v-5 h12 v5") + p("M11 12 l3 30 h20 l3 -30") + p("M19 19 v17 M24 19 v17 M29 19 v17", T),
    "parks": c(24, 17, 12) + p("M24 29 v15 M24 34 l-6 -5 M24 31 l5 -4") + p("M14 44 h20"),
    "transport_group": r(9, 6, 30, 30, 6) + p("M9 22 h30") + c(16, 29, 2, F) + c(32, 29, 2, F) + p("M14 36 v6 M34 36 v6"),
    "roads_group": p("M4 34 h40 v6 h-40 z M8 34 v-14 l6 -6 h20 l6 6 v14") + p("M16 26 h16", T),
    # --- transports
    "bus_stop": p("M12 44 V6") + r(12, 6, 24, 16, 3) + p("M18 14 h12", T) + p("M6 44 h12"),
    "bus_line": c(9, 38, 4) + c(39, 10, 4) + p("M12 35 C20 26 18 20 24 20 C30 20 28 14 36 13") + c(24, 20, 2.5, F),
    "taxi": p("M6 30 l4 -10 h28 l4 10 v8 h-36 z") + r(17, 13, 14, 6, 2, H) + c(14, 38, 4) + c(34, 38, 4),
    "tram": r(10, 10, 28, 28, 6) + p("M10 24 h28 M18 4 h12 M24 4 v6") + p("M14 44 l4 -6 M34 44 l-4 -6", T),
    "tram_stop": p("M12 44 V6 M6 44 h12") + r(12, 6, 26, 16, 3) + p("M18 14 h14 M25 10 v8", T),
    "ferry": p("M4 32 h40 l-6 8 h-28 z") + p("M12 32 v-10 h22 v10 M18 22 v-6 h10 v6") + p("M4 44 c4 -3 8 3 12 0 s8 3 12 0 s8 3 12 0", T),
    "rail": p("M16 4 L12 44 M32 4 L36 44") + p("M10 10 h28 M10 20 h28 M9 30 h30 M8 40 h32", T),
    "viaduct": p("M2 14 h44 M2 20 h44") + p("M6 44 v-16 a8 8 0 0 1 16 0 v16 M26 44 v-16 a8 8 0 0 1 16 0 v16"),
    "metro": c(24, 24, 19) + p("M14 34 V14 l10 12 l10 -12 v20"),
    "metro_ground": p("M4 30 h40") + r(12, 12, 24, 14, 4) + p("M18 4 v8 M30 4 v8 M16 34 h16", T),
    "lines": p("M8 12 h32 M8 24 h32 M8 36 h32", T) + c(8, 12, 3, F) + c(40, 24, 3, F) + c(24, 36, 3, F),
    # --- terrain et peinture
    "raise": p("M4 40 h40") + p("M10 40 c4 -14 24 -14 28 0", H) + p("M24 30 V6 M16 14 l8 -8 l8 8"),
    "lower": p("M4 16 h40") + p("M10 16 c4 14 24 14 28 0", H) + p("M24 4 V32 M16 24 l8 8 l8 -8"),
    "level": p("M4 34 h40") + p("M8 34 l6 -12 l8 6 l8 -10 l8 16", T) + p("M4 22 h40"),
    "smooth": p("M4 36 c8 -16 14 -16 20 -8 s12 8 20 -8") + p("M4 26 c10 -6 30 -6 40 0", T),
    "slope": p("M4 40 L44 12 V40 Z") + p("M14 28 l10 -7 M30 20 l6 -4", T),
    "contours": p("M6 38 c6 -6 10 -2 16 -8 s14 -4 20 -12", T) + p("M6 28 c6 -6 10 -2 16 -8 s14 -4 20 -12") + p("M6 18 c6 -6 10 -2 16 -8", T),
    "brush": c(24, 24, 16) + c(24, 24, 6, H),
    "meadow": p("M6 40 c2 -10 2 -14 0 -20 M14 40 c1 -12 4 -18 8 -24 M24 40 c0 -10 -2 -16 -6 -20 M32 40 c1 -10 4 -14 8 -18 M40 40 c0 -8 2 -12 4 -14"),
    "rock": p("M4 40 l8 -18 l8 -6 l10 4 l6 10 l8 10 z") + p("M12 22 l6 8 l12 -10 M30 30 l6 10", T),
    "sand": c(14, 34, 2, F) + c(24, 28, 2, F) + c(34, 34, 2, F) + c(19, 40, 2, F) + c(30, 40, 2, F) + p("M4 22 c6 -4 10 4 16 0 s10 4 16 0 s8 0 8 0", T),
    "forest": p("M16 6 l10 16 h-5 l7 10 h-24 l7 -10 h-5 z M16 32 v8") + p("M34 14 l8 13 h-4 l6 9 h-20", T),
    # --- vues d'information
    "overlay_off": p("M4 24 c6 -10 14 -14 20 -14 s14 4 20 14 c-6 10 -14 14 -20 14 s-14 -4 -20 -14 z") + p("M8 40 L40 8"),
    "land_value": p("M6 22 L24 8 L42 22 V42 H6 Z") + p("M28 22 c-2 -2 -8 -2 -8 1 c0 4 9 3 9 7 c0 3 -7 3 -9 1 M24 18 v2 M24 32 v2", T),
    "road_access": p("M14 44 L20 4 M34 44 L28 4") + p("M36 18 l4 4 l-4 4", T) + p("M30 22 h10", T),
    "traffic": r(15, 4, 18, 40, 6) + c(24, 13, 4, F) + c(24, 24, 4, H) + c(24, 35, 4, H),
    "pedestrians": c(24, 7, 4) + p("M24 12 v14 l-6 16 M24 26 l6 16 M16 22 l8 -8 l8 8"),
    "noise": p("M6 18 h8 l10 -9 v30 l-10 -9 h-8 z") + p("M32 14 l10 -6 M32 24 h12 M32 34 l10 6"),
    "pollution": p("M8 42 V26 h8 V14 h6 v28") + p("M24 14 c0 -6 6 -8 10 -6 c2 -4 10 -2 10 4 c4 2 2 8 -2 8 h-14 c-4 0 -6 -2 -4 -6", T) + p("M4 42 h40"),
    "ground_pollution": p("M4 26 h40") + p("M8 34 c2 2 4 2 6 0 M22 38 c2 2 4 2 6 0 M34 32 c2 2 4 2 6 0", T) + p("M24 4 C24 4 16 14 16 18 a8 8 0 0 0 16 0 C32 14 24 4 24 4 Z"),
    "coverage": c(24, 24, 18, T) + c(24, 24, 10) + c(24, 24, 3, F),
    "sewage": p("M4 14 h14 a6 6 0 0 1 6 6 v6 a6 6 0 0 0 6 6 h14") + p("M4 22 h12 M32 40 h12", T) + p("M30 40 c0 2 2 4 4 4", T),
    "crime": p("M6 22 h36 v4 h-36 z") + p("M12 26 c0 8 4 14 12 14 s12 -6 12 -14") + p("M14 22 l3 -14 h14 l3 14"),
    "flood": p("M4 24 c5 -4 9 4 14 0 s9 4 14 0 s8 4 12 0 M4 34 c5 -4 9 4 14 0 s9 4 14 0 s8 4 12 0") + p("M24 4 v12 M19 11 l5 5 l5 -5", T),
    "transit_coverage": c(24, 24, 18, T) + r(16, 14, 16, 16, 4) + p("M16 23 h16 M19 34 v-4 M29 34 v-4", T),
    # --- déblocages
    "plane": p("M24 4 c3 0 4 3 4 6 v8 l16 9 v4 l-16 -4 v9 l5 4 v3 l-9 -2 l-9 2 v-3 l5 -4 v-9 l-16 4 v-4 l16 -9 v-8 c0 -3 1 -6 4 -6 z"),
    "container": r(4, 14, 40, 24, 2) + p("M12 14 v24 M20 14 v24 M28 14 v24 M36 14 v24", T) + p("M10 8 h28 l6 6 h-40 z", H),
    # --- menus
    "folder": p("M4 12 a3 3 0 0 1 3 -3 h11 l4 5 h19 a3 3 0 0 1 3 3 v20 a3 3 0 0 1 -3 3 h-34 a3 3 0 0 1 -3 -3 z") + p("M4 20 h40", T),
    "settings": c(24, 24, 6) + p("M24 4 v6 M24 38 v6 M4 24 h6 M38 24 h6 M9.9 9.9 l4.2 4.2 M33.9 33.9 l4.2 4.2 M9.9 38.1 l4.2 -4.2 M33.9 14.1 l4.2 -4.2") + c(24, 24, 13, T),
    "quit": p("M20 8 h-10 a3 3 0 0 0 -3 3 v26 a3 3 0 0 0 3 3 h10") + p("M22 24 h20 M34 16 l8 8 l-8 8"),
    "save": p("M8 8 h26 l6 6 v26 h-32 z") + r(15, 8, 16, 10, 1, T) + r(14, 26, 20, 14, 2, H),
    "home": p("M6 22 L24 7 L42 22 M10 19 V41 H38 V19") + p("M20 41 V29 h8 v12", T),
    "continue": p("M10 24 a14 14 0 1 0 4 -10") + p("M8 8 v8 h8") + p("M21 18 l9 6 l-9 6 z", F),
    # Accroches de l'outil de route : angle, longueur, alignement, grille.
    "snap_angle": p("M8 40 H42 M8 40 L36 12") + p("M24 40 A16 16 0 0 0 19.3 28.7", T) + c(8, 40, 3, F),
    "snap_length": p("M6 30 H42 M6 24 v12 M42 24 v12") + p("M15 30 v-4 M24 30 v-6 M33 30 v-4", T),
    "snap_align": p("M10 38 L24 24") + p("M27 21 l3 -3 M33 15 l3 -3 M39 9 l2 -2", T) + c(10, 38, 3, F) + c(24, 24, 3, F),
    # Modes de l'outil de route : continu, quadrillage, parallèle.
    "continuous": p("M6 40 C14 40 14 24 24 24 S34 8 42 8") + c(6, 40, 3, F) + c(24, 24, 3, F) + c(42, 8, 3, F),
    "road_grid": r(8, 8, 32, 32, 2) + p("M8 24 H40 M24 8 V40") + c(24, 24, 3, F),
    "parallel": p("M8 34 L34 8") + p("M14 40 L40 14") + p("M22 23 l5 5", T),
    # Remplacement : deux flèches qui tournent.
    "replace": p("M10 22 A14 14 0 0 1 36 16") + p("M37 7 V16 H28") + p("M38 26 A14 14 0 0 1 12 32") + p("M11 41 V32 H20"),
    "snap_grid": p("M8 16 H40 M8 28 H40 M8 40 H40 M16 8 V40 M28 8 V40 M40 8 V40", T) + c(28, 28, 4, F),
    # Régimes de carrefour (règles 34) : automatique, feux, stop partout,
    # priorité à l'axe, passages piétons.
    "junction_auto": p("M24 4 V14 M24 34 V44 M4 24 H14 M34 24 H44", T) + p("M17 33 L24 15 L31 33 M19.5 27 h9"),
    "junction_lights": r(16, 3, 16, 34, 5) + c(24, 11, 3.6, F) + c(24, 20, 3.6, H) + c(24, 29, 3.6, H) + p("M24 37 v8"),
    "junction_all_stop": p("M17.5 6 H30.5 L42 17.5 V30.5 L30.5 42 H17.5 L6 30.5 V17.5 Z") + p("M15 24 H33", T),
    "junction_priority": p("M24 4 L44 24 L24 44 L4 24 Z") + p("M24 13 L35 24 L24 35 L13 24 Z", H),
    "junction_crossings": p("M8 6 V42 M40 6 V42", T) + r(13, 9, 22, 5, 1, F) + r(13, 18, 22, 5, 1, F) + r(13, 27, 22, 5, 1, F) + r(13, 36, 22, 5, 1, F),
    "junction_turn_lanes": p("M14 44 V6 M34 44 V22", T) + p("M24 44 V30 C24 22 22 18 14 18") + p("M19 12 L12 18 L19 24"),
    "junction_no_left": c(24, 24, 20) + p("M28 38 V20 H16") + p("M21 14 L15 20 L21 26") + p("M10 10 L38 38"),
}


def svg(name: str, body: str) -> str:
    return f'<svg xmlns="http://www.w3.org/2000/svg" width="48" height="48" viewBox="0 0 48 48"><!-- {name} -->{body}</svg>\n'


def main() -> None:
    out = Path(sys.argv[1])
    out.mkdir(parents=True, exist_ok=True)
    for i, (name, body) in enumerate(ICONS.items()):
        (out / f"{i:03d}_{name}.svg").write_text(svg(name, body))
    (out / "names.txt").write_text("\n".join(ICONS) + "\n")
    print(f"{len(ICONS)} icônes")


if __name__ == "__main__":
    main()
