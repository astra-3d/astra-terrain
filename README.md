# Astra Terrain

A node editor for landscapes, made for large game worlds. You connect nodes that shape, erode and paint the ground, and take the result into your engine as a heightmap with masks.

![Astra Terrain: node library, 3D viewport, node graph and details](docs/images/astra-terrain.png)

It is built with [Astra](https://github.com/astra-3d/astra), a GUI framework in pure Rust, using only its public API.

## What it does

- **261 node kinds**, all of which compute: noise, landforms, erosion, water, filters, paths, textures, and a World category for regions, rivers, lakes, roads, towns and biomes.
- **A world with a size** in kilometres and metres, at 512 to 4096 samples.
- **3D and 2D views**, undo for everything, several graphs in one project, and seven examples to start from.
- **Export in tiles**, up to 16 × 16, for Unreal, Unity and others: heights, and a mask each for grass, rock, sand, snow, water, roads, built ground and forest.

It gives you the terrain and its masks. Trees, walls, water and materials are your own. Exported worlds have not been opened in an engine yet.

## Run

Needs a stable Rust toolchain, and on Linux `pkg-config` and the development files of fontconfig (`libfontconfig1-dev` on Debian and Ubuntu). It has been tested on macOS; windows on Windows and Linux are not verified yet.

```sh
cargo run --release
cargo run --release -- --screenshot out.png   # render the window to a PNG instead
```

To start, choose **Open world** in the welcome window.

| In its graph | Input |
|---|---|
| Add a node | Drag it from the library, double-click it there or on empty canvas, or drop a link on empty canvas |
| Lead a link around something | Double-click the link, then drag the point; right-click removes it |
| Fold a card | Click the arrow in its title |
| Rename or dissolve a group | Click the dots in its title |
| Change a number | Drag across it, or click it to type |

## Develop

```sh
cargo fmt --all --check
cargo clippy --all-targets -- -D warnings
cargo test
```

[docs/status.md](docs/status.md) lists what works and what is open, [docs/decisions.md](docs/decisions.md) says why things are as they are, and [docs/astra-terrain](docs/astra-terrain) holds the design. To work on Astra at the same time, point the dependency in `Cargo.toml` at your checkout: `astra = { path = "../astra/crates/astra", features = ["full"] }`.

## Licence

MIT or Apache-2.0, at your choice. The bundled Inter font is under the [SIL Open Font License](assets/fonts/OFL-Inter.txt).
