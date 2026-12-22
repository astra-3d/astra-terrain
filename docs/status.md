# Status

- **Works.** Adding nodes from the library (search, double-click, drag) and from the add-node picker; connecting, moving, folding, deleting, copying, undo and redo, which include settings; links led through points; the details of every node kind, with search, a filter for changed settings, reset of one setting, backup, revert, reset, saving and a description; a preview of a node's outputs with a histogram; pinning; resolutions from 512 to 4096; a world with a size in kilometres and metres, in which slope limits can keep their angle; several graphs in one project, as tabs, with `Broadcast` and `Receive` between them; saving and opening projects; a welcome window with recent projects and seven examples, whose pictures are drawn from their terrain; the 3D viewer with orbit, zoom to the pointer, pan, normals, layers and light; the 2D map with pan, zoom, colours, hill shading and a value under the pointer; points and paths drawn over both, scattered objects as trees, bushes or rocks and bridges as bridges in 3D. Panels can be resized and hidden.
- **Computation.** Runs on a worker thread, first at 128 and 256 pixels and then at full size. All 261 kinds compute (246 from Hesiod's list, and 15 of Astra's own: `ExportInstances` and `ExportWorld`, and under "World" `WorldSketch`, `RegionMap`, `RegionBlend`, `RegionMask`, `RiverNetwork`, `PlaceSites`, `FlattenSite`, `RoadNetwork`, `TownLayout`, `BiomeMap`, `BiomeMask`, `LayerWeights` and `ScatterObjects`) with their own settings, including clouds, paths, stamps, vectors, imports and exports. A test runs every kind and checks that each of its settings changes the result; the few exceptions are listed in the test with a reason (tag names, for example). The algorithms are Astra's own, and so are the defaults that no capture shows, so a terrain looks similar to Hesiod's, not the same.
- **Files.** Imports read PNG pictures, and CSV for points and paths. Exports write when their Export button is pressed, which asks for a file if none is chosen, with *File > Run all export nodes*, or on every change if the node says so. Projects are Astra's own text format; Hesiod's project files cannot be opened.
- **Differs from its design.** The example project, so names, values and pictures; the title bar on macOS keeps the system's buttons at the left. The design shows no terrain in the viewport.

## Open

The node library left the design pictures in `docs/astra-terrain/` on 2026-12-22; `main.png` and the HTML still show the list, no world size in the toolbar and six larger example cards, so parity figures differ there. The light version of the editor look is derived and has no design to measure against. Layouts for windows below 1500 px were judged by eye. Still open for large worlds: erosion finer than the map, which ends at 4096 samples (`ExportWorld` adds only noise between them); no exported world has been opened in an engine yet, so the turn of bridges is only tested against the axes as documented here, and which way Unreal and Unity count rows is from memory, not from their documentation. Slope limits can keep their angle when the world changes, but the strength of the water erosion nodes still depends on its relief.

## Parity with the design

Measured at 1920 × 1080 against `docs/astra-terrain/main.png`, without the 3D view, with the `parity` tool of the Astra repository:

```sh
cargo run --release -- --screenshot a.png --size 1920x1080 --scale 1 --window-buttons
# in the Astra repository
cargo run --release -p parity -- ../astra-terrain/docs/astra-terrain/main.png ../astra-terrain/a.png --exclude 252,108,1312,464
```

| Date | Within ±2 | Within ±24 | Main remaining differences |
|---|---|---|---|
| 2026-12-21 | 89.65% | 93.84% | The example project, its pictures among them; glyph antialiasing |
