//! Writes a world in tiles, with more samples than a map can have. Every sample is computed
//! from its place in the whole world, so tiles meet without a seam and only the tiles being
//! written are in memory.
use super::super::document::BUILT;
use super::super::field::{Field, Picture, ramp};
use super::super::noise::Fractal;
use super::super::units::World;
use super::Node;
use super::files::{ENGINES, objects, placed, plans, said, write_png};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

/// Samples along an edge of a tile. The odd ones are what engines take: Unity one more than
/// a power of two, Unreal a multiple of its sections.
pub const SIZES: [&str; 5] = ["513", "1009", "1025", "2017", "2049"];
const UNITY: usize = 0;
const UNREAL: usize = 1;

/// How the samples of all tiles lie in the world.
#[derive(Clone, Copy)]
struct Grid {
    /// Samples along an edge of a tile, and tiles along an edge of the world.
    size: usize,
    count: usize,
    /// Samples from one tile to the next: one fewer than a tile has if they share an edge.
    step: usize,
}
impl Grid {
    fn of(node: &Node<'_>) -> Self {
        let size = SIZES[node.pick("Tile Size").min(SIZES.len() - 1)];
        let size = size.parse().expect("a number");
        Self {
            size,
            count: node.i("Nb. of Tiles").max(1),
            step: size - usize::from(node.on("Overlapping Edges")),
        }
    }
    fn samples(self) -> usize {
        (self.count - 1) * self.step + self.size
    }
    /// From 0 to 1 across the world.
    fn place(self, tile: usize, sample: usize) -> f64 {
        (tile * self.step + sample) as f64 / (self.samples() - 1) as f64
    }
}

/// The ground between and beyond the samples of a map.
struct Ground<'a> {
    map: &'a Field,
    mask: Option<&'a Field>,
    /// The steepness of the map, as rise over run in the world.
    steep: Field,
    detail: Fractal,
    /// The most that detail adds or takes.
    height: f32,
    /// From 0 for a curve through the samples to 1 for one that rounds them off.
    soft: f32,
    /// Lowest and highest of the map.
    range: (f32, f32),
}
impl<'a> Ground<'a> {
    fn of(node: &Node<'a>, world: World, grid: Grid) -> Result<Self, String> {
        let missing = "ExportWorld: nothing is connected to elevation.";
        let map = node.height("elevation").ok_or(missing)?;
        let frequency = 1. / node.f("Detail Size").max(1e-5);
        // Down to waves of two samples; finer ones would only be noise between them.
        let finest = grid.samples() as f32 / 2. / frequency;
        let octaves = finest.max(1.).log2() as u32 + 1;
        let [dx, dy] = map.gradient();
        let relief = world.relief();
        Ok(Self {
            map,
            mask: node.height("detail mask"),
            steep: dx.zip(&dy, |a, b| a.hypot(b) * relief),
            detail: Fractal::new(frequency, octaves.min(10), node.seed()),
            height: node.f("Detail Height").max(0.),
            soft: ramp(1., 3., grid.samples() as f32 / map.n as f32),
            range: map.range(),
        })
    }
    /// What no height goes beyond, known before any is computed: all tiles share it.
    fn span(&self) -> (f32, f32) {
        (self.range.0 - self.height, self.range.1 + self.height)
    }
    fn base(&self, x: f64, y: f64) -> f32 {
        cubic(self.map, x, y, self.soft).clamp(self.range.0, self.range.1)
    }
    fn at(&self, x: f64, y: f64) -> f32 {
        if self.height <= 0. {
            return self.base(x, y);
        }
        let (px, py) = (x as f32, y as f32);
        // Slopes are rough; plains keep a little of it, so that they do not look like glass.
        let rough = self.mask.map_or_else(
            || 0.1 + 0.9 * ramp(0.1, 0.8, self.steep.at(px, py)),
            |mask| mask.at(px, py).clamp(0., 1.),
        );
        if rough <= 0. {
            return self.base(x, y);
        }
        let wave = |x, y| (self.detail.sample(x, y) * 2. - 1.).clamp(-1., 1.);
        let up = wave(px, py);
        // Edges that follow the samples of the map would show as stairs, so they wander by
        // up to one and a half of them.
        let shift = f64::from(rough * self.soft) * 1.5 / self.map.n as f64;
        let (dx, dy) = (up, wave(px + 0.37, py - 0.61));
        self.base(x + f64::from(dx) * shift, y + f64::from(dy) * shift) + up * rough * self.height
    }
}

/// The height at a place, on a curve through the samples, or with `soft` on one that rounds
/// them off. Straight lines would show as facets when a map is enlarged several times.
fn cubic(map: &Field, x: f64, y: f64, soft: f32) -> f32 {
    let last = map.n - 1;
    let split = |v: f64| {
        let v = v.clamp(0., 1.) * last as f64;
        let i = (v as usize).min(last - 1);
        (i, (v - i as f64) as f32)
    };
    // Four weights, for the samples from one before to two after. Beyond the border the
    // ground goes on as steep as it was: that is folded into the weights of the last two.
    let weights = |i: usize, t: f32| {
        let (t2, t3) = (t * t, t * t * t);
        let through = [
            (-t3 + 2. * t2 - t) / 2.,
            (3. * t3 - 5. * t2 + 2.) / 2.,
            (-3. * t3 + 4. * t2 + t) / 2.,
            (t3 - t2) / 2.,
        ];
        let round = [
            (1. - t).powi(3) / 6.,
            (3. * t3 - 6. * t2 + 4.) / 6.,
            (-3. * t3 + 3. * t2 + 3. * t + 1.) / 6.,
            t3 / 6.,
        ];
        let mut w: [f32; 4] = std::array::from_fn(|k| through[k] + (round[k] - through[k]) * soft);
        if i == 0 {
            w = [0., w[1] + 2. * w[0], w[2] - w[0], w[3]];
        }
        if i + 1 == last {
            w = [w[0], w[1] - w[3], w[2] + 2. * w[3], 0.];
        }
        w
    };
    let ((i, u), (j, v)) = (split(x), split(y));
    let (across, down) = (weights(i, u), weights(j, v));
    let near = |i: usize, k: usize| (i + k).saturating_sub(1).min(last);
    (0..4)
        .map(|b| {
            let row = near(j, b) * map.n;
            let sum: f32 = (0..4).map(|a| map.data[row + near(i, a)] * across[a]).sum();
            sum * down[b]
        })
        .sum()
}

/// Inputs that become a grey picture of their own, and the names of the files. Engines take
/// one for each layer of a landscape.
const MASKS: [(&str, &str); 8] = [
    ("grass", "grass"),
    ("rock", "rock"),
    ("sand", "sand"),
    ("snow", "snow"),
    ("water_depth", "water"),
    ("roads", "roads"),
    ("built", "built"),
    ("forest", "forest"),
];

/// What the files hold, for the status bar.
pub fn summary(node: &Node<'_>, world: World) -> Option<String> {
    let grid = Grid::of(node);
    let (lo, hi) = Ground::of(node, world, grid).ok()?.span();
    let n = grid.samples();
    Some(format!(
        "{} tiles, {n} × {n} samples, every {:.2} m: black is {:.1} m, white is {:.1} m",
        grid.count * grid.count,
        world.spacing(n),
        f64::from(lo) * world.height,
        f64::from(hi) * world.height,
    ))
}

/// Writes the tiles and a list of them, whose path it returns.
pub fn export(node: &Node<'_>, target: &Path, world: World) -> Result<PathBuf, String> {
    let grid = Grid::of(node);
    let ground = Ground::of(node, world, grid)?;
    let engine = node.pick("Engine");
    let pictures: Vec<(&str, &Picture)> = ["splatmap", "texture"]
        .into_iter()
        .filter_map(|name| Some((name, node.texture(name)?)))
        .collect();
    let masks: Vec<(&str, Field)> = (MASKS.iter())
        .filter_map(|&(port, name)| {
            let field = node.height(port)?;
            // Water is where it has any depth.
            let mask = field.map(|v| {
                if name == "water" {
                    ramp(0., 5e-4, v)
                } else {
                    v
                }
            });
            Some((name, mask))
        })
        .collect();
    let stem = (target.file_stem())
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    // Names count in the direction in which the engine counts places.
    let row = |j: usize| {
        if engine == UNITY {
            grid.count - 1 - j
        } else {
            j
        }
    };
    let end = if engine == UNITY { "raw" } else { "png" };
    let name =
        |kind: &str, i: usize, j: usize, end: &str| format!("{stem}{kind}_x{i}_y{}.{end}", row(j));

    let all = grid.count * grid.count;
    let next = AtomicUsize::new(0);
    let failed = Mutex::new(None);
    let work = || {
        loop {
            let k = next.fetch_add(1, Relaxed);
            if k >= all {
                return;
            }
            let (i, j) = (k % grid.count, k / grid.count);
            let height = target.with_file_name(name("", i, j, end));
            let wrote = heights(&ground, grid, (i, j), height, engine == UNITY).and_then(|()| {
                pictures.iter().try_for_each(|(kind, picture)| {
                    let path = target.with_file_name(name(&format!("_{kind}"), i, j, "png"));
                    colors(picture, grid, (i, j), path)
                })?;
                masks.iter().try_for_each(|(kind, mask)| {
                    let path = target.with_file_name(name(&format!("_{kind}"), i, j, "png"));
                    grey(mask, grid, (i, j), path)
                })
            });
            if let Err(e) = wrote {
                // The others stop as well: a full disk stays full.
                next.store(all, Relaxed);
                *failed.lock().expect("no panic while held") = Some(e);
            }
        }
    };
    let threads = std::thread::available_parallelism().map_or(4, usize::from);
    std::thread::scope(|scope| {
        for _ in 0..threads.min(all) {
            scope.spawn(work);
        }
    });
    if let Some(e) = failed.into_inner().expect("no panic while held") {
        return Err(e);
    }

    let mut listed = None;
    if let Some(points) = node.cloud("objects") {
        // On the ground as it was written, detail included.
        let on = |x: f32, y: f32| ground.at(f64::from(x), f64::from(y));
        let name = format!("{stem}_objects.csv");
        let path = target.with_file_name(&name);
        objects(points, engine, Some(node.seed()), world, on, &path)?;
        listed = Some(name);
    }
    let mut built = Vec::new();
    for kind in BUILT {
        if let Some(points) = node.cloud(kind) {
            let on = |x: f32, y: f32| ground.at(f64::from(x), f64::from(y));
            let name = format!("{stem}_{kind}.csv");
            let path = target.with_file_name(&name);
            plans(points, engine, world, on, &path)?;
            built.push((kind, name));
        }
    }

    let (lo, hi) = ground.span();
    let (lo, hi) = (f64::from(lo) * world.height, f64::from(hi) * world.height);
    let spacing = world.spacing(grid.samples());
    let mut text = String::from("{\n");
    let _ = writeln!(text, "  \"engine\": \"{}\",", ENGINES[engine]);
    let _ = writeln!(text, "  \"world_metres\": {},", world.metres());
    let _ = writeln!(text, "  \"samples_per_tile\": {},", grid.size);
    let _ = writeln!(text, "  \"tiles_share_edges\": {},", grid.step < grid.size);
    let _ = writeln!(text, "  \"metres_per_sample\": {spacing:.6},");
    let _ = writeln!(text, "  \"black_metres\": {lo:.4},");
    let _ = writeln!(text, "  \"white_metres\": {hi:.4},");
    if engine == UNREAL {
        // Unreal keeps heights from -256 to 256 and multiplies them by the scale.
        let _ = writeln!(
            text,
            "  \"landscape_scale\": [{0:.6}, {0:.6}, {1:.6}],\n  \"landscape_z\": {2:.4},",
            spacing * 100.,
            (hi - lo) * 100. / 512.,
            (hi + lo) * 50.,
        );
    }
    if let Some(name) = listed {
        let _ = writeln!(text, "  \"objects\": \"{}\",", quoted(&name));
    }
    for (kind, name) in built {
        let _ = writeln!(text, "  \"{kind}\": \"{}\",", quoted(&name));
    }
    text += "  \"tiles\": [\n";
    let edge = world.metres();
    for k in 0..all {
        let (i, j) = (k % grid.count, k / grid.count);
        // The corner from which the engine counts: the lowest number along each axis.
        let first = |tile: usize| grid.place(tile, 0);
        let y = if matches!(engine, UNITY | 3) {
            grid.place(j, grid.size - 1)
        } else {
            first(j)
        };
        let [a, b, c] = placed(engine, [first(i), y], 0., edge);
        let mut files = format!("\"heights\": \"{}\"", quoted(&name("", i, j, end)));
        let kinds = pictures
            .iter()
            .map(|p| p.0)
            .chain(masks.iter().map(|m| m.0));
        for kind in kinds {
            let file = name(&format!("_{kind}"), i, j, "png");
            let _ = write!(files, ", \"{kind}\": \"{}\"", quoted(&file));
        }
        let comma = if k + 1 < all { "," } else { "" };
        let _ = writeln!(
            text,
            "    {{ \"corner\": [{a:.3}, {b:.3}, {c:.3}], {files} }}{comma}"
        );
    }
    text += "  ]\n}\n";
    let path = target.with_extension("json");
    std::fs::write(&path, text).map_err(|e| said(&path, &e))?;
    Ok(path)
}
/// A mask with as many samples as the heights of the tile, from black to white.
fn grey(mask: &Field, grid: Grid, (i, j): (usize, usize), path: PathBuf) -> Result<(), String> {
    let n = grid.size;
    let values = (0..n * n).map(|k| {
        let (x, y) = (grid.place(i, k % n), grid.place(j, k / n));
        mask.at(x as f32, y as f32)
    });
    write_png(path, (n, n), png::ColorType::Grayscale, false, values).map(|_| ())
}
fn quoted(name: &str) -> String {
    name.replace('\\', "\\\\").replace('"', "\\\"")
}

fn heights(
    ground: &Ground<'_>,
    grid: Grid,
    (i, j): (usize, usize),
    path: PathBuf,
    raw: bool,
) -> Result<(), String> {
    let (lo, hi) = ground.span();
    let scale = 1. / (hi - lo).max(1e-6);
    let n = grid.size;
    let value = |x: usize, y: usize| (ground.at(grid.place(i, x), grid.place(j, y)) - lo) * scale;
    if raw {
        // From the bottom row up and low byte first, as Unity reads it.
        let bytes: Vec<u8> = (0..n * n)
            .flat_map(|k| {
                let v = value(k % n, n - 1 - k / n);
                ((v.clamp(0., 1.) * 65535.).round() as u16).to_le_bytes()
            })
            .collect();
        return std::fs::write(&path, bytes).map_err(|e| said(&path, &e));
    }
    let values = (0..n * n).map(|k| value(k % n, k / n));
    write_png(path, (n, n), png::ColorType::Grayscale, true, values).map(drop)
}

fn colors(
    picture: &Picture,
    grid: Grid,
    (i, j): (usize, usize),
    path: PathBuf,
) -> Result<(), String> {
    let n = grid.size;
    let values = (0..n * n)
        .flat_map(|k| picture.at(grid.place(i, k % n) as f32, grid.place(j, k / n) as f32));
    write_png(path, (n, n), png::ColorType::Rgba, false, values).map(drop)
}

#[cfg(test)]
mod tests {
    use super::super::super::defaults;
    use super::super::super::field::Value;
    use super::super::super::library::{find, specs};
    use super::super::Setting;
    use super::*;

    const WORLD: World = World::new(2., 500.);
    /// Writes three by three tiles of a hill into a folder of their own, and gives its path
    /// and the list.
    fn written(test: &str, changes: &[(&str, Setting)]) -> (PathBuf, String) {
        let folder = std::env::temp_dir().join(format!("astra-{test}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let spec = &specs()[find("ExportWorld").unwrap()];
        let settings: Vec<_> = (spec.settings.iter())
            .map(|&(kind, name)| {
                let value = match (changes.iter().find(|c| c.0 == name), name) {
                    (Some((_, v)), _) => v.clone(),
                    (_, "File") => Setting::Text(folder.join("land").display().to_string()),
                    (_, "Nb. of Tiles") => Setting::Number(3.),
                    _ => defaults::setting(spec.name, kind, name),
                };
                (name, value)
            })
            .collect();
        let splat = Picture::generate(33, |x, y| [x, 1. - x, y, 1.]);
        let inputs = [
            Some(Value::from(hill())),
            Some(splat.into()),
            None,
            None,
            Some(vec![[0.5, 0.5, 0.7]].into()),
            // From west to east, 100 m long and 20 m wide.
            Some(vec![[0.5, 0.25, 2.], [0.55, 0.25, 2.], [0.525, 0.26, 2.]].into()),
            // A house that lies across it.
            Some(vec![[0.3, 0.2, 2.], [0.3, 0.21, 2.], [0.304, 0.205, 2.]].into()),
            Some(Field::generate(33, |x, _| x).into()),
            None,
            None,
            None,
            // A shallow sea in the north.
            Some(Field::generate(33, |_, y| if y < 0.2 { 0.01 } else { 0. }).into()),
            None,
            None,
            None,
        ];
        let node = Node::new(spec, &settings, &inputs, 33);
        let path = super::super::files::export(&node, "p", WORLD).unwrap();
        assert!(
            summary(&node, WORLD)
                .unwrap()
                .starts_with("9 tiles, 1537 × 1537")
        );
        let text = std::fs::read_to_string(path).unwrap();
        (folder, text)
    }
    fn hill() -> Field {
        Field::generate(33, |x, y| (x * 5.).sin() * 0.2 + y * 0.6 + 0.2)
    }
    fn sixteen(path: &Path) -> Vec<u16> {
        let file = std::io::BufReader::new(std::fs::File::open(path).unwrap());
        let mut reader = png::Decoder::new(file).read_info().unwrap();
        let mut bytes = vec![0; reader.output_buffer_size().unwrap()];
        reader.next_frame(&mut bytes).unwrap();
        (bytes.as_chunks().0.iter())
            .map(|b| u16::from_be_bytes(*b))
            .collect()
    }

    #[test]
    fn tiles_meet_without_a_seam() {
        let (folder, text) = written("seams", &[("Engine", Setting::Choice(UNREAL))]);
        let n = 513;
        let tile = |i: usize, j: usize| sixteen(&folder.join(format!("land_x{i}_y{j}.png")));
        let (a, right, below) = (tile(1, 1), tile(2, 1), tile(1, 2));
        for k in 0..n {
            assert_eq!(a[k * n + n - 1], right[k * n]);
            assert_eq!(a[(n - 1) * n + k], below[k]);
        }
        assert!(folder.join("land_splatmap_x2_y2.png").exists());
        assert!(text.contains("\"landscape_scale\""));
        // Masks that are connected are pictures as large as the heights, and listed.
        let mask = |name: &str| {
            let file = std::fs::File::open(folder.join(name)).unwrap();
            let decoder = png::Decoder::new(std::io::BufReader::new(file));
            let mut reader = decoder.read_info().unwrap();
            let kind = (reader.info().color_type, reader.info().bit_depth);
            assert_eq!(kind, (png::ColorType::Grayscale, png::BitDepth::Eight));
            let mut bytes = vec![0; reader.output_buffer_size().unwrap()];
            reader.next_frame(&mut bytes).unwrap();
            assert_eq!(bytes.len(), n * n);
            bytes
        };
        let (west, east) = (mask("land_grass_x0_y1.png"), mask("land_grass_x2_y1.png"));
        assert!(west[0] == 0 && east[n - 1] == 255);
        let (north, south) = (mask("land_water_x1_y0.png"), mask("land_water_x1_y2.png"));
        assert!(north[0] == 255 && south.iter().all(|&v| v == 0));
        assert!(text.contains("\"water\": \"land_water_x1_y0.png\""));
        assert!(!folder.join("land_rock_x0_y0.png").exists() && !text.contains("\"rock\""));
        // The object stands on the ground of the tile in the middle.
        let table = std::fs::read_to_string(folder.join("land_objects.csv")).unwrap();
        let up: f32 = (table.lines().nth(1).unwrap().split(',').nth(2).unwrap())
            .parse()
            .unwrap();
        let number = |name: &str| -> f32 {
            let rest = text.split_once(&format!("\"{name}\": ")).unwrap().1;
            rest.split(',').next().unwrap().trim().parse().unwrap()
        };
        let (lo, hi) = (number("black_metres"), number("white_metres"));
        let there = lo + f32::from(a[256 * n + 256]) / 65535. * (hi - lo);
        assert!((up / 100. - there).abs() < 0.02, "{up} {there}");
        assert!(text.contains("\"objects\": \"land_objects.csv\""));
        // The bridge points along X, which is east in Unreal, and is measured in centimetres.
        let table = std::fs::read_to_string(folder.join("land_bridges.csv")).unwrap();
        let bridge: Vec<f32> = (table.lines().nth(1).unwrap().split(','))
            .map(|v| v.parse().unwrap())
            .collect();
        assert!(bridge[3].abs() < 0.01, "{bridge:?}");
        assert!((bridge[4] - 10_000.).abs() < 1. && (bridge[5] - 4_000.).abs() < 1.);
        assert_eq!(table.lines().count(), 2);
        assert!(text.contains("\"bridges\": \"land_bridges.csv\""));
        let table = std::fs::read_to_string(folder.join("land_houses.csv")).unwrap();
        let house: Vec<f32> = (table.lines().nth(1).unwrap().split(','))
            .map(|v| v.parse().unwrap())
            .collect();
        assert!((house[3].abs() - 90.).abs() < 0.01, "{house:?}");
        assert!((house[4] - 2_000.).abs() < 1. && (house[5] - 1_600.).abs() < 1.);
        assert!(text.contains("\"houses\": \"land_houses.csv\""));
        // The last tile starts two thirds along the 2 km, in centimetres.
        assert!(text.contains("[133333.333, 133333.333, 0.000], \"heights\": \"land_x2_y2.png\""));
        assert_eq!(text.matches("\"corner\"").count(), 9);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn heights_in_the_files_are_those_of_the_map() {
        let flat = ("Detail Height", Setting::Number(0.));
        let (folder, _) = written("same", &[("Engine", Setting::Choice(UNREAL)), flat.clone()]);
        let (map, n) = (hill(), 513);
        let (lo, hi) = map.range();
        let at = |v: u16| lo + f32::from(v) / 65535. * (hi - lo);
        let north_west = sixteen(&folder.join("land_x0_y0.png"));
        let south_east = sixteen(&folder.join("land_x2_y2.png"));
        assert!((at(north_west[0]) - map.data[0]).abs() < 1e-4);
        assert!((at(south_east[n * n - 1]) - map.data[33 * 33 - 1]).abs() < 1e-4);
        std::fs::remove_dir_all(folder).unwrap();

        // Unity counts from the south, in rows and in tiles.
        let (folder, text) = written("unity", &[("Engine", Setting::Choice(UNITY)), flat]);
        let bytes = std::fs::read(folder.join("land_x0_y0.raw")).unwrap();
        assert_eq!(bytes.len(), n * n * 2);
        let first = at(u16::from_le_bytes([bytes[0], bytes[1]]));
        assert!((first - map.data[32 * 33]).abs() < 1e-4);
        assert!(text.contains("[0.000, 0.000, 0.000], \"heights\": \"land_x0_y0.raw\""));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn detail_stays_within_the_range_and_on_its_mask() {
        let spec = &specs()[find("ExportWorld").unwrap()];
        let settings: Vec<_> = (spec.settings.iter())
            .map(|&(kind, name)| (name, defaults::setting(spec.name, kind, name)))
            .collect();
        let mask = Field::generate(33, |x, _| if x < 0.5 { 0. } else { 1. });
        let inputs = [Some(hill().into()), None, None, Some(mask.into()), None];
        let node = Node::new(spec, &settings, &inputs, 33);
        let ground = Ground::of(&node, WORLD, Grid::of(&node)).unwrap();
        let (lo, hi) = ground.span();
        let mut added = 0f32;
        for k in 0..4000 {
            let (x, y) = (f64::from(k % 63) / 62., f64::from(k) / 3999.);
            let (v, base) = (ground.at(x, y), ground.base(x, y));
            assert!(v >= lo && v <= hi);
            if x < 0.45 {
                assert!((v - base).abs() < 1e-4, "{x} {y}");
            } else {
                added = added.max((v - base).abs());
            }
        }
        assert!(added > ground.height * 0.2, "{added}");
    }

    /// Writes the Open world in 64 tiles, says how long it took, and shades some of the
    /// ground next to the same ground without detail.
    #[test]
    #[ignore = "makes a picture to look at"]
    fn sheet() {
        use super::super::super::{document, eval};
        let out = std::env::var("ASTRA_SHEET").expect("a file name");
        let document = document::Document::new();
        document.load(&document::EXAMPLES[6]);
        let job = document.job();
        let results = eval::once(&job);
        let of = |node: &str, port: &str| {
            let step = (job.steps.iter()).find(|s| specs()[s.spec].name == node);
            let step = step.expect("a node of the example");
            let port = (specs()[step.spec].outputs.iter()).position(|p| p.1 == port);
            results[&step.id].outputs[port.expect("a port")].clone()
        };
        let inputs = [
            of("RoadNetwork", "elevation"),
            of("LayerWeights", "splatmap"),
            None,
            None,
            None,
        ];
        let folder = std::env::temp_dir().join(format!("astra-large-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let spec = &specs()[find("ExportWorld").unwrap()];
        let settings = |detail: bool| -> Vec<_> {
            (spec.settings.iter())
                .map(|&(kind, name)| {
                    let value = match name {
                        "File" => Setting::Text(folder.join("land").display().to_string()),
                        "Engine" => Setting::Choice(UNREAL),
                        "Tile Size" => Setting::Choice(2),
                        "Nb. of Tiles" => Setting::Number(8.),
                        "Detail Height" if !detail => Setting::Number(0.),
                        _ => defaults::setting(spec.name, kind, name),
                    };
                    (name, value)
                })
                .collect()
        };
        let n = job.resolution;
        let started = std::time::Instant::now();
        let all = settings(true);
        let node = Node::new(spec, &all, &inputs, n);
        super::super::files::export(&node, "p", job.world).unwrap();
        println!(
            "{:?}: {}",
            started.elapsed(),
            summary(&node, job.world).unwrap()
        );
        std::fs::remove_dir_all(&folder).unwrap();

        let side = 900;
        let mut image = vec![0u8; side * 2 * side];
        for (half, detail) in [false, true].into_iter().enumerate() {
            let all = settings(detail);
            let node = Node::new(spec, &all, &inputs, n);
            let ground = Ground::of(&node, job.world, Grid::of(&node)).unwrap();
            let step = 1. / 8192.;
            let (x0, y0) = (0.33, 0.45);
            for k in 0..side * side {
                let at = |i: usize, j: usize| {
                    ground.at(x0 + i as f64 * step, y0 + j as f64 * step) * job.world.relief()
                };
                let (i, j) = (k % side, k / side);
                let (a, b, c) = (at(i, j), at(i + 1, j), at(i, j + 1));
                let (dx, dy) = ((b - a) / step as f32, (c - a) / step as f32);
                let light = (dx + dy + 1.4) / (dx * dx + dy * dy + 1.).sqrt() / 2.;
                image[j * side * 2 + half * side + i] = (light.clamp(0., 1.) * 255.) as u8;
            }
        }
        let file = std::fs::File::create(out).unwrap();
        let mut png = png::Encoder::new(file, side as u32 * 2, side as u32);
        png.set_color(png::ColorType::Grayscale);
        png.write_header()
            .unwrap()
            .write_image_data(&image)
            .unwrap();
    }
}
