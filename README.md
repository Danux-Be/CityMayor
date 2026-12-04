<p align="center">
  <img src="docs/media/hero.jpg" alt="A CityMayor town on a river, with a bridge and mountains behind" width="100%">
</p>

<h1 align="center">CityMayor</h1>

<p align="center">
  <b>Build the city of your dreams, street by street.</b><br>
  A 3D city builder with curved roads, living streets and changing seasons.
</p>

<p align="center">
  <a href="https://github.com/Danux-Be/CityMayor/releases/latest"><b>⬇ Download the latest version</b></a>
  &nbsp;·&nbsp; Free &nbsp;·&nbsp; Windows &amp; Linux
</p>

---

## Shape the land

Start from a valley carved by rivers, with forests and mountains up to
8 km wide. Raise hills, dig valleys, paint the ground, build dams and buy
new land as your city grows. Snow falls in winter and leaves turn in
autumn.

<p align="center"><img src="docs/media/landscape.jpg" alt="Rivers, forests and mountains" width="80%"></p>

## Draw your roads

Lay smooth curved streets, avenues, tree-lined boulevards, one-way streets
and highways. Cross rivers on bridges, go under hills in tunnels, and
place roundabouts where traffic meets. New roads open after their works.

<p align="center"><img src="docs/media/roundabout.jpg" alt="A roundabout in the town centre, with the build tools" width="80%"></p>

## Watch it grow

Zone homes, shops and industry, and see each building rise through its
construction stages, from scaffolding to finished facade. More than 200
buildings, from cottages to apartment blocks, plus 55 city services to
place: schools, hospitals, fire stations, parks and more.

<p align="center"><img src="docs/media/districts.jpg" alt="Districts seen from above" width="80%"></p>

## Living streets

Every car and every passer-by is on its way somewhere. Cars stop at
lights, stop signs and zebra crossings; people wait for the green, sit on
benches, look in shop windows, and wear coats when winter comes. At
night, windows and streetlights come on.

<p align="center">
  <img src="docs/media/street.jpg" alt="A busy crossing by day" width="49%">
  <img src="docs/media/night.jpg" alt="The same crossing at night" width="49%">
</p>
<p align="center"><img src="docs/media/winter.jpg" alt="People in winter coats crossing a snowy street" width="80%"></p>

## Ready to play in one click

The launcher finds your graphics card and picks the right settings. It
can test each preset on your machine, and it installs new versions for
you.

<p align="center"><img src="docs/media/launcher.jpg" alt="The CityMayor launcher" width="70%"></p>

---

## Get the game

1. Download the archive for your system from the
   [latest release](https://github.com/Danux-Be/CityMayor/releases/latest).
2. Unpack it anywhere.
3. Run **citymayor-launcher** (`citymayor-launcher.exe` on Windows) and
   press **PLAY**.

| | Minimum |
|---|---|
| System | Windows 10 or Linux, 64-bit |
| Graphics | A card with Vulkan or DirectX 12 |

Tested on Linux with a GeForce GTX 1080 Ti. The Windows version is built
by the same process but has been tested less.

## Controls

| Action | Mouse | Keyboard |
|---|---|---|
| Move | Middle-drag | W A S D |
| Rotate | Right-drag | Q E |
| Tilt | | T G |
| Zoom | Wheel | R F |
| Pause | | Space |
| Undo | | Ctrl + Z |
| Cancel a tool | | Esc |
| Screenshot | | F12 |

## Early days

CityMayor is in early development (version 0.0.x). New features arrive
with every version. Expect rough edges, and saves from one version may not
always open in the next. Ideas and bug reports are welcome in
[Issues](https://github.com/Danux-Be/CityMayor/issues).

## Build from source

You need [Rust](https://rustup.rs) (stable).

```bash
cargo run --release -p citymayor-app --features viewer --bin city-viewer   # the game
cargo run --release -p citymayor-launcher                                  # the launcher
```

Architecture and development notes: [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md).

## Credits

Code under the MIT or Apache-2.0 licence. Textures, people and building
props are CC0 (Poly Haven, Poly Pizza, MakeHuman). Vehicles are adapted
from models by comrade1280 under CC BY 4.0. Details are in the
`CREDITS.md` files under `crates/render/assets/`.
