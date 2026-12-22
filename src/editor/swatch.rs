//! The pictures of the node library: for each kind of node, what it does to a sample. They
//! are computed by the nodes themselves, on a thread, when the library first shows them.
//!
//! A heightmap alone tells little: half of the nodes would give the same grey cloud. So a
//! node that makes ground shows ground, one that bends heights shows a cut through them
//! with the heights before it, and one that selects shows what it selects.
use super::defaults;
use super::design::category;
use super::field::{Field, Line, Picture, Points, Value, ramp, smooth};
use super::icons;
use super::library::{Spec, specs};
use super::nodes::{self, Node, Setting};
use super::noise::noise;
use astra::Color;
use astra::render::GpuLayer;
use astra::widgets::Icon;
use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc;

/// Height of a picture as a share of its width.
pub const ASPECT: f32 = 0.5625;
/// Width in pixels on a tile and on the card beside the library, twice what they take.
const TILE: usize = 240;
const CARD: usize = 496;

type Rgb = [f32; 3];
/// What the pictures stand on.
const GROUND: Rgb = [0.075, 0.078, 0.084];
const GHOST: Rgb = [0.62, 0.64, 0.67];
const WHITE: Rgb = [1.; 3];

/// How a node explains itself.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Show {
    /// A block of land, seen from the front.
    Block,
    /// A block of land with its water or snow.
    Wet,
    /// Shaded ground from above.
    Relief,
    /// Plain values from above.
    Plan,
    /// A cut through the ground, with the ground before it.
    Section,
    /// As `Section`, but of a straight ramp, which draws the node's curve.
    Curve,
    /// The selected part of the sample, lit.
    Mask,
    Texture,
    /// Points and paths, with those before them.
    Drawing,
    /// Nothing to compute: an icon.
    Sign,
}

fn show(spec: &Spec) -> Show {
    let part = spec.category.split('/').nth(1).unwrap_or_default();
    match spec.name {
        _ if spec.outputs.is_empty() || spec.name.ends_with("FromCsv") => return Show::Sign,
        "HeightmapToKernel" | "Compare" | "PathDig" | "FlatbedCarve" | "TextureToHeightmap" => {
            return Show::Relief;
        }
        "GradientNorm"
        | "GradientTalus"
        | "GradientAngle"
        | "CloudSDF"
        | "PathSDF"
        | "CloudToArrayInterp"
        | "PathToHeightmap"
        | "TextureSplitChannels"
        | "Constant" => {
            return Show::Plan;
        }
        "WaterMask" | "SnowMeltingMap" | "TextureSelectColor" | "HeightmapToMask" => {
            return Show::Mask;
        }
        "WorldSketch" => return Show::Wet,
        "RegionMap" => return Show::Texture,
        "RegionBlend" => return Show::Block,
        "RegionMask" | "RoadNetwork" | "TownLayout" => return Show::Mask,
        "BiomeMask" => return Show::Mask,
        "BiomeMap" | "LayerWeights" => return Show::Texture,
        "ScatterObjects" => return Show::Drawing,
        "RiverNetwork" => return Show::Wet,
        "FlattenSite" => return Show::Block,
        "WaterElevationFromDepth" => return Show::Section,
        "DirectionalBlur" | "ExpandShrink" => return Show::Relief,
        _ => {}
    }
    match (spec.group(), part) {
        ("Erosion", "Deposition") => Show::Section,
        ("Erosion", "Water") | ("Hydrology", _) => Show::Wet,
        ("Erosion", _) => Show::Block,
        ("Export" | "Routing" | "Debug", _) => Show::Sign,
        ("Filter", "Recurve")
            if !matches!(spec.name, "Plateau" | "GammaCorrectionLocal" | "Equalize") =>
        {
            Show::Curve
        }
        ("Boundaries" | "Filter", _) | ("Operator", "Blend") => Show::Section,
        ("Math", "Base") if spec.name != "Lerp" => Show::Curve,
        ("Math", _) => Show::Relief,
        ("Primitive", "Function" | "Geological" | "Kernel") => Show::Block,
        ("Primitive", "Random") => Show::Plan,
        ("Terrain Features", _) => Show::Mask,
        _ => match spec.outputs[0].0 {
            "texture" => Show::Texture,
            "cloud" | "path" | "vector" => Show::Drawing,
            _ => Show::Relief,
        },
    }
}

/// The icon and the word on the tile of a node without a picture.
pub fn sign(spec: &Spec) -> Option<(Icon, &'static str)> {
    (show(spec) == Show::Sign).then(|| match spec.name {
        "ExportAsset" => (icons::CUBE, "OBJ PLY STL"),
        "ExportCloud" | "CloudFromCsv" => (icons::CLOUD, "CSV"),
        "ExportCloudToPly" | "ExportPointsToPly" => (icons::CLOUD, "PLY"),
        "ExportHeightmap" => (icons::PEAK, "PNG RAW"),
        "ImportHeightmap" => (icons::PEAK, "PNG"),
        "ExportInstances" => (icons::CLOUD, "CSV OBJECTS"),
        "ExportNormalMap" => (icons::NORMALS, "PNG"),
        "ExportPath" | "PathFromCsv" => (icons::CURVE, "CSV"),
        "ExportTexture" | "ImportTexture" => (icons::PALETTE, "PNG"),
        "ExportTiled" => (icons::WIRE, "PNG TILES"),
        "ExportWorld" => (icons::GLOBE, "WORLD TILES"),
        "Preview" => (icons::EYE, ""),
        "Compare" => (icons::SHADOW, ""),
        "Broadcast" => (icons::CURVE, "SEND"),
        "Receive" => (icons::CURVE, "RECEIVE"),
        "Thru" => (icons::STRAIGHT, ""),
        "Toggle" => (icons::SWITCH, "A OR B"),
        _ => (category(spec.category).icon, ""),
    })
}

/// Two hills, a hollow between them and some detail: something for every node to work on.
fn land(n: usize) -> Field {
    Field::generate(n, |x, y| {
        let hill = |a: f32, b: f32, r: f32| (-((x - a).powi(2) + (y - b).powi(2)) / (r * r)).exp();
        let rough = noise(x * 5., y * 5., 3) * 0.10
            + noise(x * 11., y * 11., 5) * 0.05
            + noise(x * 24., y * 24., 7) * 0.022;
        0.2 + 0.66 * hill(0.33, 0.47, 0.2) + 0.40 * hill(0.77, 0.56, 0.15)
            - 0.10 * hill(0.56, 0.5, 0.09)
            + rough
    })
}
/// Rougher, with a pit that has no way out, for cuts: there is something to fill and to
/// smooth.
fn rugged(n: usize) -> Field {
    let land = land(n);
    Field::generate(n, |x, y| {
        let pit = (-((x - 0.57).powi(2) + (y - 0.5).powi(2)) / 0.0035).exp();
        let teeth = noise(x * 34., y * 34., 13) * 0.05;
        land.at(x, y) - 0.16 * pit + teeth
    })
}
/// Another ground, to mix with.
fn waves(n: usize) -> Field {
    Field::generate(n, |x, y| {
        0.42 + 0.17 * (x * 15. + y * 3.).sin() + 0.06 * noise(x * 6., y * 6., 11)
    })
}
/// Squares with one that stands out, on which every movement shows.
fn grid(n: usize) -> Field {
    Field::generate(n, |x, y| {
        let line = |t: f32| ((t * 6. + 0.5).fract() - 0.5).abs();
        let on = 1. - ramp(0.05, 0.12, line(x).min(line(y)));
        let block = (0.34..0.5).contains(&x) && (0.34..0.5).contains(&y);
        if block { 1. } else { 0.15 + 0.5 * on }
    })
}
/// Colours of a landscape.
fn colors(n: usize, other: bool) -> Picture {
    let land = land(n).normalized();
    let steps: [Rgb; 4] = if other {
        [
            [0.35, 0.16, 0.12],
            [0.72, 0.36, 0.2],
            [0.9, 0.66, 0.36],
            [0.98, 0.9, 0.72],
        ]
    } else {
        [
            [0.12, 0.32, 0.45],
            [0.30, 0.47, 0.26],
            [0.62, 0.52, 0.36],
            [0.95, 0.95, 0.93],
        ]
    };
    Picture::generate(n, |x, y| {
        let t = land.at(x, y) * 2.999;
        let i = t as usize;
        let [r, g, b] = mix(steps[i], steps[i + 1], t.fract());
        [r, g, b, 1.]
    })
}
fn points(second: bool) -> Points {
    let shift = if second { 40 } else { 0 };
    let place = |i: usize, seed: u32| noise(i as f32 * 3.7 + 0.5, 0.3, seed) * 0.62 + 0.5;
    (shift..shift + 16)
        .map(|i| {
            let t = (i % 16) as f32;
            let cell = [(t % 4. + 0.5) / 4., ((t / 4.).floor() + 0.5) / 4.];
            let off = |seed| (place(i, seed) - 0.5) * 0.4;
            let to = |c: f32, seed| (c + off(seed)).clamp(0.06, 0.94);
            [to(cell[0], 1), to(cell[1], 2), place(i, 4).clamp(0.05, 1.)]
        })
        .collect()
}
fn path() -> Line {
    Line {
        points: (0..7)
            .map(|i| {
                let t = i as f32 / 6.;
                [0.08 + 0.84 * t, 0.5 + 0.3 * (t * 7.5).sin(), 0.2 + 0.7 * t]
            })
            .collect(),
        closed: false,
    }
}

/// What is connected to an input, if the picture needs it.
fn sample(spec: &Spec, how: Show, i: usize, n: usize) -> Option<Value> {
    let (kind, name) = spec.inputs[i];
    let lake = || land(n).map(|v| (0.36 - v).max(0.));
    let part = spec.category;
    Some(match (kind, name) {
        // Three regions side by side, with ground that nobody mistakes for another.
        (_, "regions") => Field::generate(n, |x, y| {
            ((x + 0.1 * (y * 7.).sin()) * 3.).floor().clamp(0., 2.) / 6. + 1. / 6.
        })
        .into(),
        ("cloud", "centers") => return None,
        ("cloud", "sites") if spec.name == "FlattenSite" => {
            vec![[0.36, 0.62, 1.], [0.7, 0.42, 0.6]].into()
        }
        ("cloud", "sites") if spec.name == "TownLayout" => vec![[0.5, 0.5, 1.]].into(),
        (_, "road_mask") => return None,
        ("cloud", "sites") => [
            [0.1, 0.3],
            [0.34, 0.74],
            [0.56, 0.3],
            [0.9, 0.36],
            [0.8, 0.7],
        ]
        .map(|[x, y]| [x, y, 1.])
        .to_vec()
        .into(),
        (_, "water_depth")
            if spec.group() == "World"
                && !matches!(spec.name, "PlaceSites" | "BiomeMap" | "LayerWeights") =>
        {
            return None;
        }
        (_, "mask avoid") => return None,
        (_, "biomes") if spec.name == "LayerWeights" => return None,
        (_, "biomes") => land(n).map(|v| if v > 0.42 { 0.5 } else { 0.375 }).into(),
        (_, "background") if spec.group() == "World" => return None,
        (_, "region 1") => {
            Field::generate(n, |x, y| 0.45 + 0.45 * noise(x * 14., y * 14., 2).abs()).into()
        }
        (_, "region 2") => Field::constant(n, 0.12).into(),
        (_, "region 3") => {
            let step = |v: f32| (v * 5.).floor() / 5.;
            Field::generate(n, |x, y| step(0.6 + 0.5 * noise(x * 5., y * 5., 8))).into()
        }
        (_, name) if name.starts_with("region ") => return None,
        ("texture", _) => colors(n, i % 2 == 1 && spec.name != "TextureQuiltingExpand").into(),
        // Where water rises.
        ("cloud", _) if spec.group() == "Hydrology" => vec![[0.56, 0.5, 1.]].into(),
        ("cloud", _) => points(i == 1 && spec.name == "CloudMerge").into(),
        ("path", "waypoints") => Line {
            points: vec![[0.08, 0.75, 0.], [0.6, 0.15, 0.], [0.92, 0.7, 0.]],
            closed: false,
        }
        .into(),
        ("path", _) => path().into(),
        ("kernel", _) => {
            let round = Field::generate(13, |x, y| smooth(1. - (x - 0.5).hypot(y - 0.5) * 2.));
            Value::Kernel(round.into())
        }
        ("vector", _) => return None,
        (_, "dx" | "dy") if spec.name == "Warp" => {
            let seed = i as u32 * 9;
            Field::generate(n, |x, y| noise(x * 3., y * 3., seed) * 0.6).into()
        }
        (_, "dr" | "delta") if spec.group() == "Math" => land(n).into(),
        (_, "t") => Field::generate(n, |x, _| x).into(),
        (_, "alpha") if spec.name == "SetAlpha" => Field::generate(n, |x, _| 1. - x).into(),
        (_, "density") if spec.group() == "Geometry" => land(n).normalized().into(),
        (
            _,
            "dx" | "dy" | "dr" | "envelope" | "control" | "angle" | "size" | "density" | "alpha"
            | "noise" | "noise_x" | "noise_y" | "angle_shift" | "kp_multiplier" | "bedrock"
            | "moisture" | "zmax" | "threshold" | "reference" | "seed_mask" | "depth_map"
            | "melting_map" | "offset" | "land_mask" | "mask" | "mask nogo" | "advection_mask"
            | "snow_depth_in" | "depth_in",
        ) => return None,
        (_, "water_mask") => lake().map(|v| f32::from(v > 0.)).into(),
        (_, "depth2") => waves(n).map(|v| (v - 0.5).max(0.)).into(),
        (_, name) if name.contains("depth") => lake().into(),
        _ if how == Show::Curve => Field::generate(n, |x, _| x).into(),
        _ if part.ends_with("Transform") || part.ends_with("Resynthesis") => grid(n).into(),
        (_, "b" | "B" | "input 2" | "input 4" | "input B" | "feature 2" | "target") => {
            waves(n).into()
        }
        (_, "blend") => land(n).zip(&waves(n), |a, b| (a + b) / 2.).into(),
        _ if how == Show::Section => rugged(n).into(),
        _ => land(n).into(),
    })
}

/// Something painted by hand.
fn stroke_of_brush() -> Field {
    Field::generate(64, |x, y| {
        let middle = 0.5 + 0.13 * ((x - 0.1) * 7.).sin();
        let inside = ramp(0.08, 0.2, x) * (1. - ramp(0.8, 0.92, x));
        (1. - ((y - middle) / 0.1).powi(2)).max(0.) * inside
    })
}

/// Settings that show more than those of a new node.
fn tuned(spec: &Spec) -> Vec<(&'static str, Setting)> {
    use Setting::{Choice, Curve, Flag, Number, Range};
    let special: &[(&str, Setting)] = &match spec.name {
        "Clamp" => vec![("Clamp", Range(0.32, 0.6)), ("Remap", Flag(false))],
        "Remap" => vec![("remap", Range(0.35, 0.65))],
        "Saturate" => vec![("range", Range(0.25, 0.75))],
        "Recurve" => vec![("Curve", Curve(vec![0., 0.55, 0.3, 0.8, 1.]))],
        "Laplace" => vec![("iterations", Number(100.))],
        "SmoothCpulse" | "SmoothFill" | "SmoothFillHoles" | "SmoothFillSmearPeaks" => {
            vec![("Radius", Number(0.09)), ("radius", Number(0.09))]
        }
        "Plateau" => vec![("radius", Number(0.12)), ("factor", Number(4.))],
        "Translate" => vec![("center", Setting::Place([0.68, 0.62]))],
        "StrataTerrace" => vec![("Number of Strata", Number(6.))],
        "Thermal" | "ThermalFlatten" | "ThermalScree" | "ValleyFill" => {
            vec![("Duration", Number(1.)), ("Noise", Flag(false))]
        }
        "FloodingFromBoundaries" => vec![("elevation", Number(0.3))],
        "FloodingFromPoint" => vec![("depth_min", Number(0.1))],
        "SnowSimulation" => vec![("Snow Amount", Number(0.12))],
        "SelectGt"
        | "MakeBinary"
        | "Skeleton"
        | "DistanceTransform"
        | "RelativeDistanceFromSkeleton" => {
            vec![("value", Number(0.42)), ("threshold", Number(0.42))]
        }
        "RegionBlend" => vec![("Blend Width", Number(0.04)), ("Strength", Number(1.))],
        "RiverNetwork" => vec![
            ("River Width", Number(0.045)),
            ("River Depth", Number(0.05)),
            ("River Count", Number(5.)),
            ("Tributaries", Number(0.3)),
        ],
        "BiomeMask" => vec![("Biome", Choice(4))],
        "BiomeMap" => vec![
            ("Beach Width", Number(0.02)),
            ("Border Wander", Number(0.7)),
        ],
        "LayerWeights" => vec![("Rock Slope", Number(3.2)), ("Sand Width", Number(0.03))],
        "ScatterObjects" => vec![("Spacing", Number(0.045)), ("Steepest Slope", Number(3.4))],
        "PlaceSites" => vec![
            ("Minimum Distance", Number(0.16)),
            ("Steepest Slope", Number(4.)),
        ],
        "FlattenSite" => vec![("Site Radius", Number(0.11))],
        "RoadNetwork" => vec![
            ("Road Width", Number(0.028)),
            ("Extra Connections", Number(0.8)),
        ],
        "TownLayout" => vec![
            ("Town Radius", Number(0.5)),
            ("Square Size", Number(0.16)),
            ("Street Width", Number(0.045)),
            ("House Size", Number(0.075)),
            ("Steepest Slope", Number(8.)),
        ],
        "RegionMask" => vec![("Region", Number(2.))],
        "PostProcess" => vec![("Gain", Number(3.))],
        "SpectralEqualizer" => vec![("Band Weights", Curve(vec![1., 0.8, 0.1, 0.]))],
        "Brush" => vec![("Heightmap", Setting::Canvas(stroke_of_brush().into()))],
        "Blend" => vec![("Method", Choice(2))],
        _ => vec![],
    };
    (spec.settings.iter())
        .map(|&(kind, name)| {
            let known = special.iter().find(|s| s.0 == name).map(|s| s.1.clone());
            let value = known.unwrap_or_else(|| defaults::setting(spec.name, kind, name));
            (name, value)
        })
        .collect()
}

fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    let t = t.clamp(0., 1.);
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

/// A picture being drawn. Places go from 0 to 1 in both directions.
struct Canvas {
    w: usize,
    h: usize,
    pixels: Vec<Rgb>,
}
impl Canvas {
    fn new(w: usize) -> Self {
        let h = (w as f32 * ASPECT).round() as usize;
        Self {
            w,
            h,
            pixels: vec![GROUND; w * h],
        }
    }
    /// Every pixel from four samples.
    fn fill(&mut self, color: impl Fn(f32, f32) -> Rgb) {
        for (k, pixel) in self.pixels.iter_mut().enumerate() {
            let (i, j) = ((k % self.w) as f32, (k / self.w) as f32);
            let mut sum = [0.; 3];
            for (a, b) in [(0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)] {
                let c = color((i + a) / self.w as f32, (j + b) / self.h as f32);
                sum = std::array::from_fn(|q| sum[q] + c[q] / 4.);
            }
            *pixel = sum;
        }
    }
    /// The square field fills the width; what is above and below is cut off.
    fn row(y: f32) -> f32 {
        0.5 + (y - 0.5) * ASPECT
    }
    /// A line with round ends; a dot if both are the same. The width is in shares of the
    /// picture's.
    fn stroke(&mut self, a: [f32; 2], b: [f32; 2], width: f32, color: Rgb) {
        let size = [self.w as f32, self.h as f32];
        let [a, b] = [a, b].map(|p| [p[0] * size[0], p[1] * size[1]]);
        let r = width * size[0] / 2.;
        let low = |k: usize| (a[k].min(b[k]) - r - 1.).max(0.) as usize;
        let high = |k: usize| (a[k].max(b[k]) + r + 2.).clamp(0., size[k]) as usize;
        let along = [b[0] - a[0], b[1] - a[1]];
        let long = (along[0].powi(2) + along[1].powi(2)).max(1e-9);
        for j in low(1)..high(1) {
            for i in low(0)..high(0) {
                let p = [i as f32 + 0.5 - a[0], j as f32 + 0.5 - a[1]];
                let t = ((p[0] * along[0] + p[1] * along[1]) / long).clamp(0., 1.);
                let d = (p[0] - along[0] * t).hypot(p[1] - along[1] * t);
                let pixel = &mut self.pixels[j * self.w + i];
                *pixel = mix(*pixel, color, r + 0.5 - d);
            }
        }
    }
    fn layer(&self) -> GpuLayer {
        let pixels: Vec<Color> = (self.pixels.iter())
            .map(|c| Color::rgba(c[0], c[1], c[2], 1.))
            .collect();
        GpuLayer::from_pixels(self.w as u32, self.h as u32, &pixels)
    }
}

/// How much light falls on a place, from the upper left. 0.5 where it is flat.
fn light(field: &Field, x: f32, y: f32, steep: f32) -> f32 {
    let e = 1. / field.n as f32;
    let dx = (field.at(x + e, y) - field.at(x - e, y)) / (2. * e) * steep;
    let dy = (field.at(x, y + e) - field.at(x, y - e)) / (2. * e) * steep;
    let up = 1. / (1. + dx * dx + dy * dy).sqrt();
    ((-0.6 * -dx - 0.5 * -dy) * up * 0.62 + 0.5 * up + 0.02).clamp(0., 1.)
}
/// The colour of ground: dark to bright in the accent of its category.
fn tone(accent: Rgb, height: f32, light: f32) -> Rgb {
    let base = mix(mix(GROUND, accent, 0.5), mix(accent, WHITE, 0.62), height);
    base.map(|c| c * (0.3 + 1.35 * light))
}

fn relief(canvas: &mut Canvas, field: &Field, accent: Rgb) {
    canvas.fill(|x, y| {
        let y = Canvas::row(y);
        tone(accent, field.at(x, y), light(field, x, y, 0.22))
    });
}

/// Seen from the front and above, column by column from the front to the back.
fn block(canvas: &mut Canvas, field: &Field, cover: Option<(&Field, Rgb)>, accent: Rgb) {
    const FINE: usize = 2;
    let (w, h) = (canvas.w * FINE, canvas.h * FINE);
    let mut fine = vec![GROUND; w * h];
    let (front, deep, tall) = (h as f32 * 0.9, h as f32 * 0.5, h as f32 * 0.4);
    let steps = h * 2;
    for i in 0..w {
        let mut limit = h;
        for k in 0..steps {
            let t = k as f32 / steps as f32;
            let x = 0.5 + ((i as f32 + 0.5) / w as f32 - 0.5) / (0.92 - 0.2 * t);
            if !(0. ..=1.).contains(&x) {
                break;
            }
            let y = 1. - t;
            let ground = field.at(x, y);
            let depth = cover.map_or(0., |c| c.0.at(x, y).max(0.));
            let top = front - deep * t - tall * (ground + depth);
            if k == 0 {
                // The cut side at the front.
                let bed = front - tall * ground;
                limit = (front + h as f32 * 0.04) as usize;
                for j in top.max(0.) as usize..limit.min(h) {
                    fine[j * w + i] = match cover {
                        Some((_, wet)) if (j as f32) < bed => mix(GROUND, wet, 0.6),
                        _ => mix(GROUND, accent, 0.26),
                    };
                }
                limit = limit.min(top.max(0.) as usize);
                continue;
            }
            let next = top.max(0.) as usize;
            if next < limit {
                let lit = light(field, x, y, 0.42);
                let mut color = tone(accent, ground, lit);
                if let Some((_, wet)) = cover
                    && depth > 0.004
                {
                    color = mix(color, wet, 0.6 + depth * 4.);
                }
                for j in next..limit {
                    fine[j * w + i] = color;
                }
                limit = next;
            }
        }
    }
    for (k, pixel) in canvas.pixels.iter_mut().enumerate() {
        let (i, j) = (k % canvas.w * FINE, k / canvas.w * FINE);
        let four = [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(a, b)| fine[(j + b) * w + i + a]);
        *pixel = std::array::from_fn(|q| four.iter().map(|c| c[q]).sum::<f32>() / 4.);
    }
}

/// Cuts along the middle: `after` filled, those before it as thin lines.
fn section(canvas: &mut Canvas, before: &[&Field], after: &Field, accent: Rgb) {
    let cut = |f: &Field, x: f32| f.at(x, 0.5);
    let (mut low, mut high) = (0_f32, 1e-3_f32);
    for i in 0..=64 {
        for f in before.iter().copied().chain([after]) {
            let v = cut(f, i as f32 / 64.);
            (low, high) = (low.min(v), high.max(v));
        }
    }
    let place = |v: f32| 0.88 - (v - low) / (high - low) * 0.72;
    canvas.fill(|x, y| {
        let top = place(cut(after, x));
        if y > top {
            return mix(
                GROUND,
                accent,
                0.5 - 0.34 * (y - top) / (1. - top).max(0.01),
            );
        }
        // What the node took away.
        let gone = before.len() == 1 && y > place(cut(before[0], x));
        mix(GROUND, GHOST, if gone { 0.13 } else { 0. })
    });
    let count = canvas.w / 2;
    let mut line = |f: &Field, width: f32, color: Rgb| {
        let at = |i: usize| {
            let x = i as f32 / count as f32;
            [x, place(cut(f, x))]
        };
        for i in 0..count {
            canvas.stroke(at(i), at(i + 1), width, color);
        }
    };
    for f in before {
        line(f, 0.008, mix(GROUND, GHOST, 0.62));
    }
    line(after, 0.016, mix(accent, WHITE, 0.25));
}

fn mask(canvas: &mut Canvas, under: &Field, field: &Field, accent: Rgb) {
    canvas.fill(|x, y| {
        let y = Canvas::row(y);
        let lit = light(under, x, y, 0.22);
        let grey = 0.06 + 0.26 * under.at(x, y) * (0.3 + 1.4 * lit);
        let on = field.at(x, y);
        mix([grey; 3], mix(accent, WHITE, 0.12 + 0.2 * lit), on * 0.92)
    });
}

/// Points and paths, faint if something was made of them.
fn drawing(canvas: &mut Canvas, value: &Value, color: Rgb, thin: bool) {
    let place = |p: [f32; 3]| [0.04 + 0.92 * p[0], 0.07 + 0.86 * p[1]];
    match value {
        Value::Cloud(points) => {
            let crowd = if points.len() > 60 { 0.55 } else { 1. };
            let thin = if thin { 0.75 } else { 1. };
            for &p in points.iter() {
                let size = (0.022 + 0.036 * p[2].clamp(0., 1.)) * crowd * thin;
                canvas.stroke(place(p), place(p), size, color);
            }
        }
        Value::Path(line) => {
            for (a, b) in line.segments() {
                canvas.stroke(place(a), place(b), if thin { 0.009 } else { 0.017 }, color);
            }
            if line.points.len() < 80 {
                for &p in &line.points {
                    canvas.stroke(place(p), place(p), if thin { 0.022 } else { 0.036 }, color);
                }
            }
        }
        Value::Vector(numbers) => {
            let step = 1. / numbers.len().max(1) as f32;
            for (i, v) in numbers.iter().enumerate() {
                let x = 0.06 + 0.88 * (i as f32 + 0.5) * step;
                let top = 0.84 - 0.64 * v.clamp(0., 1.);
                canvas.stroke([x, 0.84], [x, top], step * 0.42, color);
            }
        }
        _ => {}
    }
}

/// Computes the node and draws it. `None` if it is known by a sign, or fails.
fn draw(spec: &Spec, width: usize) -> Option<Canvas> {
    let how = show(spec);
    if how == Show::Sign {
        return None;
    }
    let n = 192;
    let settings = tuned(spec);
    let inputs: Vec<_> = (0..spec.inputs.len())
        .map(|i| sample(spec, how, i, n))
        .collect();
    let node = Node::new(spec, &settings, &inputs, n);
    // One broken node must not take the others with it.
    let made = catch_unwind(AssertUnwindSafe(|| nodes::compute(&node))).ok()?;
    let port = |names: &[&str]| {
        let i = (spec.outputs.iter()).position(|o| names.contains(&o.1))?;
        made.get(i)?.as_ref()
    };
    let main = port(&["road_mask", "built_mask"])
        .or_else(|| port(&["out", "output", "elevation", "R"]))
        .or_else(|| port(&["texture"]).filter(|_| how == Show::Texture))
        .or(made.iter().flatten().next())?;
    let accent = category(spec.category).accent;
    let accent = [accent.r, accent.g, accent.b];
    let field = match main {
        Value::Height(f) | Value::Kernel(f) => Some(&**f),
        _ => None,
    };
    let given: Vec<&Field> = (inputs.iter().zip(&spec.inputs))
        // What decides the mix is not mixed.
        .filter(|(_, port)| !matches!(port.1, "t" | "water_depth"))
        .filter_map(|(v, _)| v.as_ref()?.height().map(|f| &**f))
        .collect();
    let mut canvas = Canvas::new(width);
    match how {
        Show::Block => block(&mut canvas, &field?.clone().normalized(), None, accent),
        Show::Wet => {
            let snow = spec.name.contains("Snow");
            let cover = port(&["water_depth", "snow_depth", "depth"]);
            let ground = port(&["elevation", "output"]).or(inputs.iter().flatten().next());
            let ground = match spec.name {
                "MergeWaterDepths" | "WaterDepthDryOut" => land(n),
                _ => ground?.height()?.as_ref().clone(),
            };
            let cover = cover.and_then(|v| v.height());
            let color = if snow {
                [0.93, 0.96, 1.]
            } else {
                [0.15, 0.45, 0.66]
            };
            // The land stays neutral, so that only the water has a colour.
            let stone = [0.70, 0.69, 0.63];
            block(&mut canvas, &ground, cover.map(|c| (&**c, color)), stone);
        }
        Show::Relief => relief(&mut canvas, &field?.clone().normalized(), accent),
        Show::Plan => {
            let field = field?;
            let flat = field.range().1 - field.range().0 < 1e-5;
            let field = if flat {
                Field::constant(n, 0.6)
            } else {
                field.clone().normalized()
            };
            canvas.fill(|x, y| {
                let v = field.at(x, Canvas::row(y));
                mix(GROUND, mix(accent, WHITE, 0.35 * v), v)
            });
        }
        Show::Section | Show::Curve => section(&mut canvas, &given, field?, accent),
        Show::Mask => {
            let under = given.first().map_or_else(|| land(n), |f| (*f).clone());
            let field = field?.clone().normalized();
            mask(&mut canvas, &under.normalized(), &field, accent);
        }
        Show::Texture => {
            let Value::Texture(picture) = main else {
                return None;
            };
            canvas.fill(|x, y| {
                let [r, g, b, a] = picture.at(x, Canvas::row(y));
                // Squares show where it is see-through.
                let square = ((x * 14.) as usize + (y * 14. * ASPECT) as usize) % 2;
                mix([0.16 + 0.1 * square as f32; 3], [r, g, b], a)
            });
        }
        Show::Drawing => {
            let numbers = matches!(main, Value::Vector(_));
            if let Some(before) = inputs.iter().flatten().next().filter(|_| !numbers) {
                drawing(&mut canvas, before, [0.33, 0.35, 0.38], true);
            }
            drawing(&mut canvas, main, accent, false);
        }
        Show::Sign => return None,
    }
    Some(canvas)
}

/// A node, and whether its picture is for the card.
type Wanted = (usize, bool);

/// The pictures made so far, and the thread that makes more.
pub struct Swatches {
    ask: mpsc::Sender<Wanted>,
    ready: mpsc::Receiver<(Wanted, Option<GpuLayer>)>,
    /// `None` for those that were asked for, and those that cannot be made.
    made: HashMap<Wanted, Option<GpuLayer>>,
    waiting: usize,
    /// Wait for each picture instead of showing the library without it, for screenshots.
    patient: bool,
}
impl Swatches {
    pub fn new(patient: bool) -> Self {
        let (ask, inbox) = mpsc::channel::<Wanted>();
        let (outbox, ready) = mpsc::channel();
        std::thread::spawn(move || {
            while let Ok((spec, large)) = inbox.recv() {
                let width = if large { CARD } else { TILE };
                let picture = draw(&specs()[spec], width).map(|c| c.layer());
                if outbox.send(((spec, large), picture)).is_err() {
                    return;
                }
            }
        });
        Self {
            ask,
            ready,
            made: HashMap::new(),
            waiting: 0,
            patient,
        }
    }
    /// The picture of a node, or nothing yet. Asks for it the first time.
    pub fn get(&mut self, spec: usize, large: bool) -> Option<GpuLayer> {
        if let Some(known) = self.made.get(&(spec, large)) {
            return known.clone();
        }
        self.made.insert((spec, large), None);
        if self.ask.send((spec, large)).is_ok() {
            self.waiting += 1;
        }
        while self.patient && self.waiting > 0 {
            let Ok((wanted, picture)) = self.ready.recv() else {
                break;
            };
            self.waiting -= 1;
            self.made.insert(wanted, picture);
        }
        self.made[&(spec, large)].clone()
    }
    /// Takes in what is ready. Whether there was anything.
    pub fn collect(&mut self) -> bool {
        let before = self.waiting;
        while let Ok((wanted, picture)) = self.ready.try_recv() {
            self.waiting -= 1;
            self.made.insert(wanted, picture);
        }
        self.waiting != before
    }
    pub fn is_waiting(&self) -> bool {
        self.waiting > 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every node has a sign or a picture, and a picture shows something.
    #[test]
    fn every_node_has_a_picture() {
        for spec in specs() {
            let Some(canvas) = draw(spec, 48) else {
                assert!(sign(spec).is_some(), "{} has no picture", spec.name);
                continue;
            };
            assert!(sign(spec).is_none());
            let light = |c: &Rgb| c.iter().sum::<f32>();
            let all = canvas.pixels.iter().map(light);
            assert!(all.clone().all(f32::is_finite), "{}", spec.name);
            let (low, high) = all.fold((9_f32, 0_f32), |(a, b), v| (a.min(v), b.max(v)));
            assert!(
                high - low > 0.15 || spec.name == "Constant" || spec.name == "ColorizeSolid",
                "{} is blank",
                spec.name
            );
        }
    }

    /// Writes the pictures of all nodes, 12 in a row, to the file `ASTRA_SHEET` names.
    #[test]
    #[ignore = "makes a picture to look at"]
    fn sheet() {
        let path = std::env::var("ASTRA_SHEET").expect("a file name");
        let (w, h, columns) = (160, 90, 12);
        let rows = specs().len().div_ceil(columns);
        let mut image = vec![40u8; w * columns * h * rows * 3];
        let mut slow = Vec::new();
        for (i, spec) in specs().iter().enumerate() {
            let start = std::time::Instant::now();
            let Some(canvas) = draw(spec, w) else {
                continue;
            };
            slow.push((start.elapsed().as_millis(), spec.name));
            for (k, c) in canvas.pixels.iter().enumerate() {
                if k % w < 2 || k / w < 2 {
                    continue;
                }
                let at = ((i / columns * h + k / w) * w * columns + i % columns * w + k % w) * 3;
                for (to, v) in image[at..at + 3].iter_mut().zip(c) {
                    *to = (v.clamp(0., 1.) * 255.) as u8;
                }
            }
        }
        slow.sort_unstable();
        let all: u128 = slow.iter().map(|s| s.0).sum();
        println!("{all} ms, slowest {:?}", &slow[slow.len() - 8..]);
        let file = std::fs::File::create(path).unwrap();
        let mut png = png::Encoder::new(file, (w * columns) as u32, (h * rows) as u32);
        png.set_color(png::ColorType::Rgb);
        let mut writer = png.write_header().unwrap();
        writer.write_image_data(&image).unwrap();
    }
}
