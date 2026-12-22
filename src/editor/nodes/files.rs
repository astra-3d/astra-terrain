//! Reading and writing files.
use super::super::field::{Field, Picture, Points};
use super::super::noise::random;
use super::super::units::World;
use super::{Node, Out, one, texture, tiles as world_tiles};
use std::fmt::Write as _;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

/// The programs whose axes and units files can follow.
pub const ENGINES: [&str; 4] = ["Unity", "Unreal (centimetres)", "Godot", "Blender"];
/// A place in the unit square and a height in metres, in the axes and units of an engine.
/// The first row of a map is its north. Unity and Blender count towards it, Unreal and
/// Godot away from it.
pub fn placed(engine: usize, [x, y]: [f64; 2], up: f64, edge: f64) -> [f64; 3] {
    let (east, south, north) = (x * edge, y * edge, (1. - y) * edge);
    match engine {
        0 => [east, up, north],
        1 => [east * 100., south * 100., up * 100.],
        2 => [east, up, south],
        _ => [east, north, up],
    }
}

pub fn import(node: &Node<'_>) -> Option<Out> {
    let n = node.n;
    match node.spec.name {
        "ImportHeightmap" => {
            let picture = read_png(Path::new(node.text("File")))?;
            let (flip, nearest) = (node.on("Flip Y"), node.pick("Sampling Method") == 1);
            let last = (picture.width.max(picture.height) - 1).max(1) as f32;
            let field = Field::generate(n, |x, y| {
                let y = if flip { 1. - y } else { y };
                let snap = |v: f32| {
                    if nearest {
                        (v * last).round() / last
                    } else {
                        v
                    }
                };
                texture::luminance(picture.at(snap(x), snap(y)))
            });
            let field = if node.on("Clip Range") {
                // Stray pixels must not squeeze everything else.
                field.saturated(0.005)
            } else {
                field
            };
            one("output", field)
        }
        "ImportTexture" => {
            let picture = read_png(Path::new(node.text("File")))?;
            let flip = node.on("flip_y");
            one(
                "texture",
                Picture::generate(n, |x, y| picture.at(x, if flip { 1. - y } else { y })),
            )
        }
        // Export nodes have no outputs.
        _ => Some(Vec::new()),
    }
}

/// A picture that need not be square.
struct Image {
    width: usize,
    height: usize,
    data: Vec<[f32; 4]>,
}
impl Image {
    fn at(&self, x: f32, y: f32) -> [f32; 4] {
        let place = |v: f32, size: usize| {
            let v = v.clamp(0., 1.) * (size - 1) as f32;
            (v as usize, (v as usize + 1).min(size - 1), v.fract())
        };
        let ((i, i1, u), (j, j1, v)) = (place(x, self.width), place(y, self.height));
        let g = |i: usize, j: usize| self.data[j * self.width + i];
        let (a, b, c, d) = (g(i, j), g(i1, j), g(i, j1), g(i1, j1));
        std::array::from_fn(|k| {
            (a[k] * (1. - u) + b[k] * u) * (1. - v) + (c[k] * (1. - u) + d[k] * u) * v
        })
    }
}

fn read_png(path: &Path) -> Option<Image> {
    let mut decoder = png::Decoder::new(std::io::BufReader::new(File::open(path).ok()?));
    decoder.set_transformations(png::Transformations::EXPAND);
    let mut reader = decoder.read_info().ok()?;
    let mut bytes = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut bytes).ok()?;
    let wide = info.bit_depth == png::BitDepth::Sixteen;
    let values: Vec<f32> = if wide {
        bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| f32::from(u16::from_be_bytes([b[0], b[1]])) / 65535.)
            .collect()
    } else {
        bytes.iter().map(|&b| f32::from(b) / 255.).collect()
    };
    let data: Vec<[f32; 4]> = values
        .chunks_exact(info.color_type.samples())
        .map(|c| match *c {
            [v] => [v, v, v, 1.],
            [v, a] => [v, v, v, a],
            [r, g, b] => [r, g, b, 1.],
            [r, g, b, a, ..] => [r, g, b, a],
            [] => [0.; 4],
        })
        .collect();
    let (width, height) = (info.width as usize, info.height as usize);
    (width * height > 0 && data.len() >= width * height).then_some(Image {
        width,
        height,
        data,
    })
}

/// Lines of `x, y, z`, with y up. The value may be missing, and a heading is skipped.
pub fn read_points(path: &str) -> Option<Points> {
    let text = std::fs::read_to_string(path).ok()?;
    Some(
        text.lines()
            .filter_map(|line| {
                let mut numbers = line
                    .split([',', ';', '\t', ' '])
                    .filter(|v| !v.is_empty())
                    .map(|v| v.trim().parse::<f32>().ok().filter(|v| v.is_finite()));
                let (x, y) = (numbers.next()??, numbers.next()??);
                Some([x, 1. - y, numbers.next().flatten().unwrap_or(0.)])
            })
            .collect(),
    )
}

/// Writes what an export node receives. Returns where it went.
pub fn export(node: &Node<'_>, project: &str, world: World) -> Result<PathBuf, String> {
    let name = node.spec.name;
    let missing = |what: &str| format!("{name}: nothing is connected to {what}.");
    let target = target(node, project)?;
    match name {
        "ExportHeightmap" => {
            let h = node.height("input").ok_or_else(|| missing("input"))?;
            let sizes = [node.n, 256, 513, 1025, 2049, 4097];
            let size = sizes[node.pick("Force Export Shape").min(5)];
            let h = if size == h.n {
                h.clone()
            } else {
                h.resized(size)
            };
            match node.pick("File Format") {
                2 => {
                    let path = target.with_extension("raw");
                    write_raw(&path, &h)?;
                    Ok(path)
                }
                format => write_grey(target.with_extension("png"), &h, format == 0),
            }
        }
        "ExportNormalMap" => {
            let h = node.height("input").ok_or_else(|| missing("input"))?;
            write_colors(
                target.with_extension("png"),
                &texture::normals(h, 1.),
                node.on("16bit"),
            )
        }
        "ExportTexture" => {
            let t = node.texture("texture").ok_or_else(|| missing("texture"))?;
            write_colors(target.with_extension("png"), t, node.on("16 bit"))
        }
        "ExportTiled" => {
            let h = node.height("input").ok_or_else(|| missing("input"))?;
            tiles(node, h, &target)
        }
        "ExportCloud" | "ExportPath" => {
            let points = node
                .cloud("input")
                .or_else(|| node.path("input").map(|p| &p.points))
                .ok_or_else(|| missing("input"))?;
            let mut text = String::from("x,y,z\n");
            for [x, y, z] in points {
                let _ = writeln!(text, "{x},{},{z}", 1. - y);
            }
            let path = target.with_extension("csv");
            std::fs::write(&path, text).map_err(|e| said(&path, &e))?;
            Ok(path)
        }
        "ExportCloudToPly" | "ExportPointsToPly" => {
            let columns: [Vec<f32>; 3] = if name == "ExportCloudToPly" {
                let points = node.cloud("cloud").ok_or_else(|| missing("cloud"))?;
                std::array::from_fn(|k| {
                    points
                        .iter()
                        .map(|p| if k == 1 { 1. - p[1] } else { p[k] })
                        .collect()
                })
            } else {
                let mut out = [const { Vec::new() }; 3];
                for (column, name) in out.iter_mut().zip(["x", "y", "z"]) {
                    column.clone_from(node.vector(name).ok_or_else(|| missing(name))?);
                }
                out[1].iter_mut().for_each(|y| *y = 1. - *y);
                out
            };
            points_ply(node, &columns, target.with_extension("ply"))
        }
        "ExportInstances" => instances(node, &target, world),
        "ExportAsset" => asset(node, &target, world),
        "ExportWorld" => world_tiles::export(node, &target, world),
        _ => Err(format!("{name} does not write files.")),
    }
}

/// The path of the setting, with the project's name in front if asked.
fn target(node: &Node<'_>, project: &str) -> Result<PathBuf, String> {
    let path = PathBuf::from(node.text("File"));
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return Err(format!("{}: choose a file first.", node.spec.name));
    };
    Ok(if node.on("Add Project Name as Prefix") {
        path.with_file_name(format!("{project}_{name}"))
    } else {
        path
    })
}
pub fn said(path: &Path, error: &impl std::fmt::Display) -> String {
    format!("{}: {error}", path.display())
}

pub fn write_png(
    path: PathBuf,
    size: (usize, usize),
    color: png::ColorType,
    wide: bool,
    values: impl Iterator<Item = f32>,
) -> Result<PathBuf, String> {
    let bytes: Vec<u8> = if wide {
        values
            .flat_map(|v| ((v.clamp(0., 1.) * 65535.).round() as u16).to_be_bytes())
            .collect()
    } else {
        values
            .map(|v| (v.clamp(0., 1.) * 255.).round() as u8)
            .collect()
    };
    let file = File::create(&path).map_err(|e| said(&path, &e))?;
    let mut encoder = png::Encoder::new(BufWriter::new(file), size.0 as u32, size.1 as u32);
    encoder.set_color(color);
    encoder.set_depth(if wide {
        png::BitDepth::Sixteen
    } else {
        png::BitDepth::Eight
    });
    encoder
        .write_header()
        .and_then(|mut w| w.write_image_data(&bytes))
        .map_err(|e| said(&path, &e))?;
    Ok(path)
}
fn write_grey(path: PathBuf, h: &Field, wide: bool) -> Result<PathBuf, String> {
    let data = h.clone().normalized().data;
    write_png(
        path,
        (h.n, h.n),
        png::ColorType::Grayscale,
        wide,
        data.into_iter(),
    )
}
fn write_colors(path: PathBuf, t: &Picture, wide: bool) -> Result<PathBuf, String> {
    let values = t.data.iter().flatten().copied();
    write_png(path, (t.n, t.n), png::ColorType::Rgba, wide, values)
}
/// 16 bits per height, low byte first, from the bottom row up as Unity reads it.
fn write_raw(path: &Path, h: &Field) -> Result<(), String> {
    let h = h.clone().normalized();
    let bytes: Vec<u8> = h
        .data
        .chunks(h.n)
        .rev()
        .flatten()
        .flat_map(|v| ((v.clamp(0., 1.) * 65535.).round() as u16).to_le_bytes())
        .collect();
    std::fs::write(path, bytes).map_err(|e| said(path, &e))
}

fn tiles(node: &Node<'_>, h: &Field, target: &Path) -> Result<PathBuf, String> {
    let (across, down) = (
        node.i("Nb. of Tiles (x)").max(1),
        node.i("Nb. of Tiles (y)").max(1),
    );
    let (shared, turned) = (node.on("Overlapping Edges"), node.on("Reverse y-indexing"));
    let digits = node.i("Leading Zeroes") + 1;
    let wide = node.pick("PNG Bit Depth") == 0;
    // One scale for all, so that the tiles fit each other.
    let whole = h.clone().normalized();
    let extra = usize::from(shared);
    let size = |count: usize| ((h.n - extra) / count).max(1);
    let (w, d) = (size(across), size(down));
    let stem = target
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut last = target.to_path_buf();
    for j in 0..down {
        for i in 0..across {
            let number = if turned { down - 1 - j } else { j };
            let name = format!("{stem}_{i:0digits$}_{number:0digits$}.png");
            let (whole, columns, rows) = (&whole, w + extra, d + extra);
            let values = (0..rows).flat_map(move |y| {
                (0..columns).map(move |x| {
                    let (x, y) = ((i * w + x).min(whole.n - 1), (j * d + y).min(whole.n - 1));
                    whole.data[y * whole.n + x]
                })
            });
            last = write_png(
                target.with_file_name(name),
                (columns, rows),
                png::ColorType::Grayscale,
                wide,
                values,
            )?;
        }
    }
    Ok(last)
}

/// Where objects stand in the world.
fn instances(node: &Node<'_>, target: &Path, world: World) -> Result<PathBuf, String> {
    let points = (node.cloud("cloud")).ok_or("ExportInstances: nothing is connected to cloud.")?;
    let ground = node.sampler("elevation", 0.);
    let turned = node.on("Random Rotation").then(|| node.seed());
    let path = target.with_extension("csv");
    objects(points, node.pick("Engine"), turned, world, ground, &path)?;
    Ok(path)
}
/// Writes a line for each object, turned at random if there is a seed.
pub fn objects(
    points: &Points,
    engine: usize,
    turned: Option<u32>,
    world: World,
    ground: impl Fn(f32, f32) -> f32,
    path: &Path,
) -> Result<(), String> {
    let mut text = String::from("x,y,z,yaw,scale\n");
    for (i, &[x, y, size]) in points.iter().enumerate() {
        let up = f64::from(ground(x, y)) * world.height;
        let place = [f64::from(x), f64::from(y)];
        let [a, b, c] = placed(engine, place, up, world.metres());
        let turn = turned.map_or(0., |seed| {
            let [turn]: [f32; 1] = random(i as i32, 5, seed);
            turn * 360.
        });
        let _ = writeln!(text, "{a:.3},{b:.3},{c:.3},{turn:.1},{size:.3}");
    }
    std::fs::write(path, text).map_err(|e| said(path, &e))
}

/// Writes a line for each bridge: the middle of its deck, the turn that points the engine's
/// forward axis along it, its length and width, and both ends. That axis is X in Unreal, Y in
/// Blender and Z in the others.
pub fn bridges(
    points: &Points,
    engine: usize,
    world: World,
    ground: impl Fn(f32, f32) -> f32,
    path: &Path,
) -> Result<(), String> {
    let mut text = String::from("x,y,z,yaw,length,width,x1,y1,z1,x2,y2,z2\n");
    for &[a, b, side] in points.as_chunks::<3>().0 {
        // Detail may have raised the ground they rest on.
        let lift = [a, b].map(|p| ground(p[0], p[1]) - p[2]);
        let lift = f64::from(lift[0].max(lift[1]).max(0.));
        let [a, b, side] = [a, b, side].map(|[x, y, up]| {
            let up = (f64::from(up) + lift) * world.height;
            placed(engine, [f64::from(x), f64::from(y)], up, world.metres())
        });
        let middle: [f64; 3] = std::array::from_fn(|i| (a[i] + b[i]) / 2.);
        let way: [f64; 3] = std::array::from_fn(|i| b[i] - a[i]);
        let far = |a: [f64; 3], b: [f64; 3]| {
            a.iter()
                .zip(b)
                .map(|(a, b)| (a - b).powi(2))
                .sum::<f64>()
                .sqrt()
        };
        let yaw = match engine {
            1 => way[1].atan2(way[0]),
            3 => (-way[0]).atan2(way[1]),
            _ => way[0].atan2(way[2]),
        };
        let (long, wide) = (far(a, b), 2. * far(middle, side));
        let _ = write!(text, "{:.3},{:.3},{:.3}", middle[0], middle[1], middle[2]);
        let _ = write!(text, ",{:.2},{long:.3},{wide:.3}", yaw.to_degrees());
        for v in a.into_iter().chain(b) {
            let _ = write!(text, ",{v:.3}");
        }
        text.push('\n');
    }
    std::fs::write(path, text).map_err(|e| said(path, &e))
}

/// Points with up to three numbers each, moved into the box the settings give.
fn points_ply(node: &Node<'_>, columns: &[Vec<f32>; 3], path: PathBuf) -> Result<PathBuf, String> {
    let count = columns.iter().map(Vec::len).min().unwrap_or(0);
    let extra: Vec<(&str, &Vec<f32>)> = ["point_data1", "point_data2", "point_data3"]
        .into_iter()
        .filter_map(|name| Some((name, node.vector(name)?)))
        .collect();
    let bounds =
        [("xmin", "xmax"), ("ymin", "ymax"), ("zmin", "zmax")].map(|(a, b)| (node.f(a), node.f(b)));
    let mut text = format!("ply\nformat ascii 1.0\nelement vertex {count}\n");
    for name in ["x", "y", "z"].into_iter().chain(extra.iter().map(|e| e.0)) {
        let _ = writeln!(text, "property float {name}");
    }
    text += "end_header\n";
    for i in 0..count {
        for (k, column) in columns.iter().enumerate() {
            let (a, b) = bounds[k];
            let _ = write!(text, "{} ", a + column[i] * (b - a));
        }
        for (_, values) in &extra {
            let _ = write!(text, "{} ", values.get(i).copied().unwrap_or(0.));
        }
        text.push('\n');
    }
    std::fs::write(&path, text).map_err(|e| said(&path, &e))?;
    Ok(path)
}

/// Corners and triangles of a surface.
struct Mesh {
    n: usize,
    corners: Vec<u32>,
    faces: Vec<[u32; 3]>,
}

/// As few triangles as keep within `most` of the heights, or all of them for 0. A square
/// is halved into right triangles again and again; one is halved further only where it, or
/// what it would hide, is off by more.
fn mesh(h: &Field, mask: Option<&Field>, most: Option<f32>) -> Mesh {
    let n = h.n;
    let at = |x: usize, y: usize| (y * n + x) as u32;
    let mut faces: Vec<[u32; 3]> = Vec::new();
    match most {
        None => {
            for y in 0..n - 1 {
                for x in 0..n - 1 {
                    let [a, b, c, d] = [at(x, y), at(x + 1, y), at(x, y + 1), at(x + 1, y + 1)];
                    faces.extend([[a, c, b], [b, c, d]]);
                }
            }
        }
        Some(most) => {
            type Tri = [[u16; 2]; 3];
            let last = (n - 1) as u16;
            let middle = |t: &Tri| {
                [
                    u16::midpoint(t[0][0], t[1][0]),
                    u16::midpoint(t[0][1], t[1][1]),
                ]
            };
            let index = |p: [u16; 2]| p[1] as usize * n + p[0] as usize;
            // The long side goes from the first corner to the second.
            let split = |t: &Tri| {
                let m = middle(t);
                [[t[2], t[0], m], [t[1], t[2], m]]
            };
            let small = |t: &Tri| t[0][0].abs_diff(t[2][0]) + t[0][1].abs_diff(t[2][1]) <= 1;
            let roots: Vec<Tri> = vec![
                [[last, last], [0, 0], [0, last]],
                [[0, 0], [last, last], [last, 0]],
            ];
            let mut levels = vec![roots.clone()];
            while !small(&levels[levels.len() - 1][0]) {
                let next = levels[levels.len() - 1].iter().flat_map(split).collect();
                levels.push(next);
            }
            // From the smallest up, so that a corner knows the errors it would hide.
            let mut error = vec![0f32; n * n];
            for (depth, level) in levels.iter().enumerate().rev() {
                for t in level {
                    let m = middle(t);
                    if small(t) {
                        continue;
                    }
                    let [a, b] = [t[0], t[1]].map(|p| h.data[index(p)]);
                    let mut e = ((a + b) / 2. - h.data[index(m)]).abs();
                    if depth + 1 < levels.len() {
                        for child in split(t) {
                            if !small(&child) {
                                e = e.max(error[index(middle(&child))]);
                            }
                        }
                    }
                    let spot = &mut error[index(m)];
                    *spot = spot.max(e);
                }
            }
            let mut stack = roots;
            while let Some(t) = stack.pop() {
                if !small(&t) && error[index(middle(&t))] > most {
                    stack.extend(split(&t));
                } else {
                    faces.push(t.map(|p| index(p) as u32));
                }
            }
        }
    }
    if let Some(mask) = mask {
        let inside = mask.resized(n);
        faces.retain(|f| f.iter().any(|&i| inside.data[i as usize] > 0.5));
    }
    // Only the corners in use, numbered in order.
    let mut number = vec![u32::MAX; n * n];
    let mut corners = Vec::new();
    for i in faces.iter_mut().flatten() {
        let spot = &mut number[*i as usize];
        if *spot == u32::MAX {
            *spot = corners.len() as u32;
            corners.push(*i);
        }
        *i = *spot;
    }
    Mesh { n, corners, faces }
}

fn asset(node: &Node<'_>, target: &Path, world: World) -> Result<PathBuf, String> {
    let h = node
        .height("elevation")
        .ok_or("ExportAsset: nothing is connected to elevation.")?;
    let thin = node.pick("Mesh Type") == 1;
    let mesh = if thin {
        // Halving needs a side one more than a power of two.
        let size = (h.n.next_power_of_two() + 1).min(1025);
        let field = h.resized(size);
        let (lo, hi) = field.range();
        let most = node.f("Max Error") * (hi - lo).max(1e-6) * 0.1;
        (mesh(&field, node.height("mask"), Some(most)), field)
    } else {
        (mesh(h, node.height("mask"), None), h.clone())
    };
    let (mesh, field) = mesh;
    // Length of an edge, and height as a share of it.
    let (edge, scale) = if node.on("Real Size in Metres") {
        (world.metres() as f32, world.relief())
    } else {
        (1., node.f("Elevation Scale"))
    };
    let last = (mesh.n - 1) as f32;
    let place = |i: u32| {
        let (x, y) = (i as usize % mesh.n, i as usize / mesh.n);
        // Height is up, and the first row lies at the back.
        [
            x as f32 / last * edge,
            field.data[i as usize] * scale * edge,
            y as f32 / last * edge,
        ]
    };
    let stem = target
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let beside = |end: &str| target.with_file_name(format!("{stem}_{end}.png"));
    let mut material = String::from("newmtl terrain\nKd 1 1 1\n");
    if let Some(texture) = node.texture("texture") {
        write_colors(beside("texture"), texture, false)?;
        let _ = writeln!(material, "map_Kd {stem}_texture.png");
    }
    let mut normals = texture::normals(h, scale.max(1e-3));
    if let Some(details) = node.texture("normal map details") {
        normals = texture::mix_normals(
            &normals,
            details,
            node.pick("Blending Method"),
            node.f("Normal Map Scale"),
        );
    }
    write_colors(beside("normal"), &normals, false)?;
    let _ = writeln!(material, "map_Bump {stem}_normal.png");

    let format = node.pick("Export Format").min(2);
    let path = target.with_extension(["obj", "ply", "stl"][format]);
    let file = File::create(&path).map_err(|e| said(&path, &e))?;
    let mut out = BufWriter::new(file);
    let mut write = || -> std::io::Result<()> {
        match format {
            0 => {
                std::fs::write(target.with_extension("mtl"), &material)?;
                writeln!(out, "mtllib {stem}.mtl\nusemtl terrain")?;
                for &i in &mesh.corners {
                    let [x, y, z] = place(i);
                    writeln!(out, "v {x} {y} {z}\nvt {} {}", x / edge, 1. - z / edge)?;
                }
                for f in &mesh.faces {
                    let [a, b, c] = f.map(|i| i + 1);
                    writeln!(out, "f {a}/{a} {b}/{b} {c}/{c}")?;
                }
            }
            1 => {
                write!(
                    out,
                    "ply\nformat binary_little_endian 1.0\nelement vertex {}\n\
                     property float x\nproperty float y\nproperty float z\n\
                     element face {}\nproperty list uchar int vertex_indices\nend_header\n",
                    mesh.corners.len(),
                    mesh.faces.len()
                )?;
                for &i in &mesh.corners {
                    for v in place(i) {
                        out.write_all(&v.to_le_bytes())?;
                    }
                }
                for f in &mesh.faces {
                    out.write_all(&[3])?;
                    for i in f {
                        out.write_all(&i.to_le_bytes())?;
                    }
                }
            }
            _ => {
                out.write_all(&[0; 80])?;
                out.write_all(&(mesh.faces.len() as u32).to_le_bytes())?;
                for f in &mesh.faces {
                    let [a, b, c] = f.map(|i| place(mesh.corners[i as usize]));
                    let (u, v) = (sub(b, a), sub(c, a));
                    let normal = [
                        u[1] * v[2] - u[2] * v[1],
                        u[2] * v[0] - u[0] * v[2],
                        u[0] * v[1] - u[1] * v[0],
                    ];
                    let length = normal.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-12);
                    for p in [normal.map(|v| v / length), a, b, c] {
                        for v in p {
                            out.write_all(&v.to_le_bytes())?;
                        }
                    }
                    out.write_all(&[0; 2])?;
                }
            }
        }
        out.flush()
    };
    write().map_err(|e| said(&path, &e))?;
    Ok(path)
}
fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|k| a[k] - b[k])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The turn of a bridge that goes east and of one that goes north, in each engine.
    #[test]
    fn bridges_turn_as_their_engine_counts() {
        let decks = vec![
            [0.4, 0.5, 0.1],
            [0.6, 0.5, 0.1],
            [0.5, 0.51, 0.1],
            [0.5, 0.6, 0.1],
            [0.5, 0.4, 0.1],
            [0.51, 0.5, 0.1],
        ];
        let folder = std::env::temp_dir().join(format!("astra-bridges-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("bridges.csv");
        for (engine, turns) in [[90., 0.], [0., -90.], [90., 180.], [-90., 0.]]
            .iter()
            .enumerate()
        {
            bridges(&decks, engine, World::default(), |_, _| 0., &path).unwrap();
            let text = std::fs::read_to_string(&path).unwrap();
            for (line, turn) in text.lines().skip(1).zip(turns) {
                let yaw: f64 = line.split(',').nth(3).unwrap().parse().unwrap();
                // Half a turn either way is the same.
                let off = (yaw - turn).rem_euclid(360.);
                assert!(off.min(360. - off) < 0.1, "{}: {line}", ENGINES[engine]);
            }
        }
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn objects_stand_where_each_engine_expects_them() {
        use super::super::super::field::Value;
        use super::super::super::library::{find, specs};
        use super::super::super::nodes::Setting;
        let spec = &specs()[find("ExportInstances").unwrap()];
        let world = World {
            size: 2.,
            height: 500.,
        };
        let line = |engine: usize| {
            let name = format!("astra-objects-{}-{engine}.csv", std::process::id());
            let file = std::env::temp_dir().join(name);
            let settings: Vec<_> = (spec.settings.iter())
                .map(|&(_, name)| {
                    let value = match name {
                        "File" => Setting::Text(file.display().to_string()),
                        "Engine" => Setting::Choice(engine),
                        "Seed" => Setting::Number(0.),
                        _ => Setting::Flag(false),
                    };
                    (name, value)
                })
                .collect();
            let points: Value = vec![[0.25, 0.1, 0.7]].into();
            let inputs = [Some(points), Some(Field::constant(9, 0.5).into())];
            let path = export(&Node::new(spec, &settings, &inputs, 9), "p", world).unwrap();
            let text = std::fs::read_to_string(&path).unwrap();
            std::fs::remove_file(path).unwrap();
            text.lines().nth(1).unwrap().to_owned()
        };
        assert_eq!(line(0), "500.000,250.000,1800.000,0.0,0.700");
        assert_eq!(line(1), "50000.000,20000.000,25000.000,0.0,0.700");
        assert_eq!(line(2), "500.000,250.000,200.000,0.0,0.700");
        assert_eq!(line(3), "500.000,1800.000,250.000,0.0,0.700");
    }

    #[test]
    fn a_model_is_as_large_as_the_world() {
        use super::super::super::library::{find, specs};
        use super::super::super::{defaults, nodes::Setting};
        let spec = &specs()[find("ExportAsset").unwrap()];
        let world = World {
            size: 8.,
            height: 1600.,
        };
        let largest = |real: bool| {
            let name = format!("astra-size-{}-{real}.obj", std::process::id());
            let file = std::env::temp_dir().join(name);
            let settings: Vec<_> = (spec.settings.iter())
                .map(|&(kind, name)| {
                    let value = match name {
                        "File" => Setting::Text(file.display().to_string()),
                        "Real Size in Metres" => Setting::Flag(real),
                        "Mesh Type" | "Export Format" => Setting::Choice(0),
                        _ => defaults::setting(spec.name, kind, name),
                    };
                    (name, value)
                })
                .collect();
            let mut inputs = vec![None; spec.inputs.len()];
            let place = spec.inputs.iter().position(|p| p.1 == "elevation").unwrap();
            inputs[place] = Some(Field::generate(17, |x, _| x).into());
            let path = export(&Node::new(spec, &settings, &inputs, 17), "p", world).unwrap();
            let text = std::fs::read_to_string(&path).unwrap();
            for end in [".obj", ".mtl", "_normal.png"] {
                let stem = file.with_extension("");
                let _ = std::fs::remove_file(format!("{}{end}", stem.display()));
            }
            let mut most = [0f32; 5];
            for line in text.lines() {
                let (kind, rest) = line.split_once(' ').unwrap_or_default();
                let from = match kind {
                    "v" => 0,
                    "vt" => 3,
                    _ => continue,
                };
                for (m, v) in most[from..].iter_mut().zip(rest.split(' ')) {
                    *m = m.max(v.parse().unwrap());
                }
            }
            most
        };
        assert_eq!(largest(true), [8000., 1600., 8000., 1., 1.]);
        assert_eq!(largest(false), [1., 0.2, 1., 1., 1.]);
    }

    #[test]
    fn a_thinner_mesh_still_covers_the_ground() {
        let flat = Field::generate(33, |x, _| x);
        let hill = Field::generate(33, |x, y| {
            (-((x - 0.5).powi(2) + (y - 0.5).powi(2)) * 40.).exp()
        });
        assert_eq!(mesh(&flat, None, Some(1e-3)).faces.len(), 2);
        let (full, thin) = (mesh(&hill, None, None), mesh(&hill, None, Some(0.02)));
        assert_eq!(full.faces.len(), 32 * 32 * 2);
        assert!(thin.faces.len() < full.faces.len() / 2);
        for m in [full, thin] {
            let area: f32 = m
                .faces
                .iter()
                .map(|f| {
                    let [a, b, c] = f.map(|i| {
                        let i = m.corners[i as usize] as usize;
                        [(i % 33) as f32, (i / 33) as f32]
                    });
                    // All faces look up, so none may count backwards.
                    -((b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1])) / 2.
                })
                .sum();
            assert!((area - 1024.).abs() < 0.1, "{area}");
        }
    }
}
