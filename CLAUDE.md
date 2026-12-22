# Astra Terrain

A node editor for landscapes, built with the [Astra](https://github.com/astra-3d/astra) GUI framework. It gives heightmaps and masks; users bring their own walls, water and plants.

## Rules that are easy to break

- **Public API only.** If something is hard to express with Astra, fix it in Astra.
- **Clean room.** Hesiod, HighMap, GNodeGUI and QTerrainRenderer are GPL or LGPL. Never copy or translate their code, shaders or assets.
- **Saved projects.** Settings are read by name and links by port number, so new ports go at the end.
- **Every setting changes the result.** A test runs all node kinds and checks it.
- **Decisions** go into `docs/decisions.md`. Performance numbers are targets until something measures them.

`cargo fmt --all --check`, `cargo clippy --all-targets -- -D warnings` and `cargo test` must pass before a commit.
