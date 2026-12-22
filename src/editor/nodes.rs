//! What the nodes compute. This file has what they share: reading settings and inputs, and
//! the masks, mixing and corrections that many of them end with.
use super::field::{Field, Line, Picture, Points, Value, ramp, slide, smooth_max, smooth_min};
use super::library::Spec;
use super::noise::{BASES, Fractal, Layering, PERLIN, noise};
use std::cell::RefCell;
use std::collections::HashSet;
use std::sync::Arc;

mod biomes;
mod erosion;
mod features;
pub mod files;
mod filters;
mod geometry;
mod landforms;
mod network;
mod patterns;
pub mod texture;
pub mod tiles;
mod towns;
mod water;
pub mod world;
#[cfg(test)]
pub use patterns::sample_field as patterns_sample;

/// The value of a setting, detached from the signals of the interface.
#[derive(Clone, Debug, PartialEq)]
pub enum Setting {
    Number(f64),
    Flag(bool),
    Choice(usize),
    Range(f64, f64),
    Text(String),
    /// A place in the unit square, with y down as in a [`Field`].
    Place([f32; 2]),
    Points(Points),
    Color([f32; 4]),
    /// Colours by position.
    Gradient(Vec<(f32, [f32; 4])>),
    /// A function of `0..=1`, sampled at regular steps.
    Curve(Vec<f32>),
    /// A painted square, row by row.
    Canvas(Arc<Field>),
}

/// Outputs by name.
pub type Out = Vec<(&'static str, Value)>;

impl From<Field> for Value {
    fn from(field: Field) -> Self {
        Value::Height(Arc::new(field))
    }
}
impl From<Picture> for Value {
    fn from(picture: Picture) -> Self {
        Value::Texture(Arc::new(picture))
    }
}
impl From<Points> for Value {
    fn from(points: Points) -> Self {
        Value::Cloud(Arc::new(points))
    }
}
impl From<Line> for Value {
    fn from(line: Line) -> Self {
        Value::Path(Arc::new(line))
    }
}

/// A node about to be computed.
pub struct Node<'a> {
    pub spec: &'a Spec,
    pub settings: &'a [(&'static str, Setting)],
    pub inputs: &'a [Option<Value>],
    pub n: usize,
    /// Which settings were read, for the tests.
    pub read: RefCell<HashSet<String>>,
}

impl<'a> Node<'a> {
    pub fn new(
        spec: &'a Spec,
        settings: &'a [(&'static str, Setting)],
        inputs: &'a [Option<Value>],
        n: usize,
    ) -> Self {
        Self {
            spec,
            settings,
            inputs,
            n,
            read: RefCell::default(),
        }
    }
    pub fn find(&self, name: &str) -> Option<&'a Setting> {
        let found = self.settings.iter().find(|(n, _)| *n == name);
        if found.is_some() && cfg!(test) {
            self.read.borrow_mut().insert(name.to_owned());
        }
        found.map(|(_, v)| v)
    }
    fn has(&self, name: &str) -> bool {
        self.settings.iter().any(|(n, _)| *n == name)
    }
    /// Every node is computed in the tests, so a name that does not exist cannot stay.
    fn get(&self, name: &str) -> &'a Setting {
        self.find(name)
            .unwrap_or_else(|| panic!("{} has no setting {name}", self.spec.name))
    }
    pub fn f(&self, name: &str) -> f32 {
        match self.get(name) {
            Setting::Number(v) => *v as f32,
            _ => 0.,
        }
    }
    /// A number that not every node of a family has.
    fn f_or(&self, name: &str, default: f32) -> f32 {
        if self.has(name) {
            self.f(name)
        } else {
            default
        }
    }
    pub fn i(&self, name: &str) -> usize {
        self.f(name).max(0.) as usize
    }
    pub fn on(&self, name: &str) -> bool {
        *self.get(name) == Setting::Flag(true)
    }
    pub fn pick(&self, name: &str) -> usize {
        match self.get(name) {
            Setting::Choice(v) => *v,
            _ => 0,
        }
    }
    fn range(&self, name: &str) -> (f32, f32) {
        match self.get(name) {
            Setting::Range(a, b) => (*a as f32, *b as f32),
            _ => (0., 1.),
        }
    }
    fn place(&self, name: &str) -> [f32; 2] {
        match self.get(name) {
            Setting::Place(p) => *p,
            _ => [0.5, 0.5],
        }
    }
    pub fn text(&self, name: &str) -> &'a str {
        match self.get(name) {
            Setting::Text(s) => s,
            _ => "",
        }
    }
    fn seed(&self) -> u32 {
        self.f_or("Seed", 0.) as u32
    }

    fn input(&self, name: &str) -> Option<&'a Value> {
        let i = self.spec.inputs.iter().position(|(_, n)| *n == name)?;
        self.inputs.get(i)?.as_ref()
    }
    pub fn height(&self, name: &str) -> Option<&'a Field> {
        self.input(name)?.height().map(|f| &**f)
    }
    pub fn texture(&self, name: &str) -> Option<&'a Picture> {
        match self.input(name)? {
            Value::Texture(t) => Some(t),
            _ => None,
        }
    }
    pub fn cloud(&self, name: &str) -> Option<&'a Points> {
        match self.input(name)? {
            Value::Cloud(c) => Some(c),
            _ => None,
        }
    }
    pub fn path(&self, name: &str) -> Option<&'a Line> {
        match self.input(name)? {
            Value::Path(p) => Some(p),
            _ => None,
        }
    }
    fn kernel(&self, name: &str) -> Option<&'a Field> {
        match self.input(name)? {
            Value::Kernel(k) => Some(k),
            _ => None,
        }
    }
    pub fn vector(&self, name: &str) -> Option<&'a Vec<f32>> {
        match self.input(name)? {
            Value::Vector(v) => Some(v),
            _ => None,
        }
    }

    /// Samples `f` over the field, with places shifted by the inputs `dx` and `dy`.
    fn make(&self, f: impl Fn(f32, f32) -> f32 + Sync) -> Field {
        let (dx, dy) = (self.height("dx"), self.height("dy"));
        Field::generate(self.n, |x, y| {
            f(
                x + dx.map_or(0., |d| d.at(x, y)),
                y + dy.map_or(0., |d| d.at(x, y)),
            )
        })
    }
    /// An input's value at a place, or `default` where nothing is connected.
    fn sampler(&self, name: &str, default: f32) -> impl Fn(f32, f32) -> f32 + Sync + use<'a> {
        let field = self.height(name);
        move |x, y| field.map_or(default, |f| f.at(x, y))
    }
    /// The fractal the settings describe.
    fn fractal(&self, layering: Layering) -> Fractal {
        let base = if self.has("Type") {
            self.pick("Type").min(BASES.len() - 1)
        } else {
            PERLIN
        };
        Fractal {
            base,
            layering,
            frequency: self.f_or("Spatial Frequency", 2.),
            octaves: self.f_or("Octaves", 8.).clamp(1., 12.) as u32,
            persistence: self.f_or("Persistence", 0.5),
            lacunarity: self.f_or("Lacunarity", 2.),
            seed: self.seed(),
            weight: self.f_or("Weight", 0.),
        }
    }
    /// The noise some nodes can add of their own, around zero.
    fn own_noise(&self) -> Option<Field> {
        if !self.on("Noise") {
            return None;
        }
        let fractal = Fractal {
            base: self.pick("Noise Type").min(BASES.len() - 1),
            // Smoothness takes away the fine octaves.
            persistence: 0.5 * (1. - self.f("Noise Smoothness")),
            ..Fractal::new(self.f("Noise Frequency"), 8, self.f("Noise Seed") as u32)
        };
        let amount = self.f("Noise Amplitude");
        Some(Field::generate(self.n, |x, y| {
            (fractal.sample(x, y) - 0.5) * 2. * amount
        }))
    }

    /// Where the node acts: its mask input, or the mask its settings describe.
    fn mask(&self) -> Option<Field> {
        if let Some(mask) = self.height("mask") {
            return Some(mask.clone());
        }
        if !self.has("mask_activate") || !self.on("mask_activate") {
            return None;
        }
        let from = self
            .height("input")
            .or_else(|| self.height("elevation_in"))
            .or_else(|| self.height("elevation"))
            .or_else(|| self.height("target"))?;
        let mask = match self.pick("mask_type") {
            0 => from.clone().normalized(),
            1 => from
                .clone()
                .normalized()
                .map(|v| 1. - (v * 2. - 1.).powi(2)),
            _ => from.slope().normalized(),
        };
        let gain = self.f("mask_gain");
        let gamma = self.f_or("mask_gamma", 1.);
        let inverse = self.on("mask_inverse");
        Some(mask.blurred(self.f("mask_radius")).map(|v| {
            let v = contrast(v.clamp(0., 1.), gain).powf(1. / gamma.max(0.01));
            if inverse { 1. - v } else { v }
        }))
    }
    /// Mixes `after` over `before` where the mask allows.
    fn masked(&self, before: &Field, after: Field) -> Field {
        match self.mask() {
            None => after,
            Some(mask) => {
                let change = after.zip(before, |a, b| a - b);
                before.zip(&change.zip(&mask, |c, m| c * m), |b, c| b + c)
            }
        }
    }
    /// What nodes that correct their output do to it, in the order the panel shows.
    fn finish(&self, before: Option<&Field>, mut field: Field) -> Field {
        if let Some(envelope) = self.height("envelope") {
            let low = field.range().0.min(0.);
            field = field.zip(envelope, |v, e| low + (v - low) * e);
        }
        if let Some(before) = before
            && self.spec.inputs.iter().any(|i| i.1 == "mask")
        {
            field = self.masked(before, field);
        }
        if self.has("Mix Factor") {
            let (amount, method) = (self.f("Mix Factor"), self.pick("Mix Method"));
            if amount != 1. || method != 0 {
                field = match before {
                    Some(before) => {
                        before.zip(&field, |a, b| a + (mix_method(method, a, b) - a) * amount)
                    }
                    None => field.map(|b| mix_method(method, 0., b) * amount),
                };
            }
        }
        if self.has("Remap Range") {
            field = self.corrected(field);
        }
        field
    }
    fn corrected(&self, mut field: Field) -> Field {
        let (gain, gamma) = (self.f("Gain"), self.f("Gamma"));
        let radius = self.f("Smoothing Radius");
        let (lo, hi) = field.range();
        let span = (hi - lo).max(1e-9);
        if self.on("Invert Output") {
            field = field.map(|v| hi + lo - v);
        }
        if gain != 1. || gamma != 1. {
            // Both keep the lowest and highest height where they are.
            field = field.map(|v| {
                let t = ((v - lo) / span).clamp(0., 1.);
                lo + contrast(t.powf(1. / gamma.max(0.01)), gain) * span
            });
        }
        if radius > 0. {
            field = field.blurred(radius);
        }
        let (a, b) = self.range("Saturation Range");
        if (a, b) != (0., 1.) {
            let width = (b - a).max(1e-6);
            field = field.map(|v| lo + (((v - lo) / span - a) / width).clamp(0., 1.) * span);
        }
        let (a, b) = self.range("Remap Range");
        if (a, b) != (0., 1.) {
            field = field.normalized().map(|v| a + v * (b - a));
        }
        field
    }
}

/// Pushes values in `0..=1` away from the middle, or towards it for a gain below 1.
fn contrast(v: f32, gain: f32) -> f32 {
    if v < 0.5 {
        0.5 * (2. * v).max(0.).powf(gain)
    } else {
        1. - 0.5 * (2. - 2. * v).max(0.).powf(gain)
    }
}

pub const MIX_METHODS: [&str; 7] = [
    "linear",
    "minimum",
    "maximum",
    "minimum_smooth",
    "maximum_smooth",
    "add",
    "substract",
];
fn mix_method(method: usize, a: f32, b: f32) -> f32 {
    match method {
        1 => a.min(b),
        2 => a.max(b),
        3 => smooth_min(a, b, 0.1),
        4 => smooth_max(a, b, 0.1),
        5 => a + b,
        6 => a - b,
        _ => b,
    }
}

/// One node. `None` if an input it cannot do without is missing.
pub fn compute(node: &Node<'_>) -> Vec<Option<Value>> {
    let sub = node.spec.category.split('/').nth(1).unwrap_or_default();
    let mut out = match (node.spec.group(), sub) {
        ("World", _)
            if matches!(
                node.spec.name,
                "RiverNetwork" | "PlaceSites" | "FlattenSite" | "RoadNetwork"
            ) =>
        {
            network::compute(node)
        }
        ("World", _) if node.spec.name == "TownLayout" => towns::compute(node),
        ("World", _)
            if matches!(
                node.spec.name,
                "BiomeMap" | "BiomeMask" | "LayerWeights" | "ScatterObjects"
            ) =>
        {
            biomes::compute(node)
        }
        ("World", _) => world::compute(node),
        ("Boundaries" | "Filter", _) => filters::filter(node),
        ("Math", _) => filters::math(node),
        ("Operator", _) => filters::operator(node),
        ("Routing" | "Debug", _) => filters::route(node),
        ("Converter", _) | ("Texture", _) => texture::compute(node),
        ("Erosion", "Water") | ("Hydrology", _) => water::compute(node),
        ("Erosion", _) => erosion::compute(node),
        ("Export", _) => files::import(node),
        ("Geometry", _) | ("Primitive", "Kernel" | "Authoring") => geometry::compute(node),
        ("Primitive", "Function" | "Geological") => landforms::compute(node),
        ("Primitive", _) => patterns::compute(node),
        _ => features::compute(node),
    }
    .unwrap_or_default();
    // The corrections apply to the main output, or to all if none is the main one.
    let outputs = &node.spec.outputs;
    let main = outputs
        .iter()
        .find(|o| matches!(o.1, "output" | "out"))
        .map(|o| o.1);
    let before = node
        .height("input")
        .or_else(|| node.height("input 1"))
        .or_else(|| node.height("a"))
        .or_else(|| node.height("background"));
    outputs
        .iter()
        .map(|(kind, name)| {
            let i = out.iter().position(|(n, _)| n == name)?;
            let value = out.swap_remove(i).1;
            Some(match value {
                Value::Height(field) if *kind == "heightmap" && main.is_none_or(|m| m == *name) => {
                    node.finish(before, Arc::unwrap_or_clone(field)).into()
                }
                other => other,
            })
        })
        .collect()
}

fn one(name: &'static str, value: impl Into<Value>) -> Option<Out> {
    Some(vec![(name, value.into())])
}

/// A direction from an angle in degrees, against the clock from east. Rows count down.
fn direction(degrees: f32) -> [f32; 2] {
    let (sin, cos) = degrees.to_radians().sin_cos();
    [cos, -sin]
}
/// The coordinates of a point relative to a centre: along the angle and across it.
fn turned(x: f32, y: f32, centre: [f32; 2], degrees: f32) -> [f32; 2] {
    let [c, s] = direction(degrees);
    let (u, v) = (x - centre[0], y - centre[1]);
    [u * c + v * s, u * -s + v * c]
}

/// Cross-sections offered by several nodes.
const PROFILES: [&str; 4] = ["linear", "smoothstep", "cosine", "gaussian"];
/// A fall from 1 at 0 to 0 at 1. `sharpness` above 1 narrows it.
fn profile(kind: usize, t: f32, sharpness: f32) -> f32 {
    let t = t.clamp(0., 1.);
    let v = match kind {
        1 => 1. - ramp(0., 1., t),
        2 => (t * std::f32::consts::PI).cos() * 0.5 + 0.5,
        3 => ((-t * t * 5.).exp() - 0.0067) / 0.9933,
        _ => 1. - t,
    };
    v.max(0.).powf(sharpness.max(0.01))
}

/// The words a choice offers.
pub fn options(node: &str, setting: &str) -> &'static [&'static str] {
    const KEPT: &[&str] = &["all", "negative", "positive"];
    const SIDES: &[&str] = &["West", "East", "North", "South"];
    const DEPTHS: &[&str] = &["uniform", "peaks", "hollows", "slopes", "center"];
    const BLENDS: &[&str] = &filters::BLEND_METHODS;
    const DISTANCES: &[&str] = &["Euclidian", "Manhattan", "Chebyshev"];
    const EDGES: &[&str] = &["Euclidian", "Manhattan", "Chebyshev", "Euclidian/Chebyshev"];
    const INTERPOLATION: &[&str] = &["linear", "nearest", "smooth"];
    match (node, setting) {
        (_, "mask_type") => &["Elevation", "Elevation mid-range", "Gradient norm"],
        (_, "Mix Method") => &MIX_METHODS,
        ("Noise", "Type") => &super::noise::BASES_ALL,
        (_, "Type" | "Noise Type") => &BASES,
        (_, "Method" | "blending_method1" | "blending_method2") => BLENDS,
        ("Stamping", _) => &["maximum", "minimum", "add", "multiply", "substract"],
        ("Bulkify", _) => &["cone", "cubic pulse", "dome", "gaussian"],
        ("Falloff" | "ZeroedEdges", _) => EDGES,
        ("DistanceTransform", _) => DISTANCES,
        (_, "envelope_kernel" | "kernel") => &geometry::KERNELS,
        (_, "Interpolation Method") => INTERPOLATION,
        ("PathResample", _) => &["linear", "bezier", "bezier round", "bspline", "decasteljau"],
        (_, "Start Boundary" | "End Boundary") => SIDES,
        ("CloudRandom", _) => &["random", "jittered grid", "poisson", "halton"],
        (_, "Predefined Depth Map") => DEPTHS,
        (
            _,
            "Erosion Profile Type"
            | "erosion_profile"
            | "Profile Type"
            | "Profile"
            | "Bottom Profile",
        ) => &PROFILES,
        ("Phasor", _) => &["sine", "triangle", "sawtooth", "square"],
        (_, "return_type" | "Return Type") => &patterns::RETURNS,
        (_, "Values Kept" | "Clamp Mode" | "Curvature Clamp Mode") => KEPT,
        (_, "Curvature Type") => &features::CURVATURES,
        (_, "Local Metric") => &features::METRICS,
        ("BiomeMask", _) => &biomes::BIOMES,
        (_, "Engine") => &files::ENGINES,
        ("ScatterObjects", "Show As") => &biomes::OBJECTS,
        ("ExportWorld", "Tile Size") => &tiles::SIZES,
        ("FlattenSite", _) => &["average height", "lowest height", "highest height"],
        ("RegionBlend", _) => &["add to the background", "replace the background"],
        ("MorphologicalOperators", _) => &features::MORPHOLOGY,
        ("CombineMask", _) => &["union", "intersection", "exclusion"],
        ("Smoothstep", _) => &["3rd order", "5th order", "7th order"],
        ("MakePeriodic", _) => &["x and y", "x", "y"],
        ("MixNormalMap", _) | ("ExportAsset", "Blending Method") => {
            &["reoriented", "partial derivatives", "whiteout", "linear"]
        }
        ("TextureUvChecker", _) => &["8", "16", "32", "64"],
        (_, "Export Format") => &[
            "Wavefront (*.obj)",
            "Stanford (*.ply)",
            "Stereolithography (*.stl)",
        ],
        (_, "Mesh Type") => &["triangles", "triangles (optimized)"],
        (_, "File Format") => &["png (16 bit)", "png (8 bit)", "raw (16 bit, Unity)"],
        (_, "Force Export Shape") => &["graph resolution", "256", "513", "1025", "2049", "4097"],
        (_, "PNG Bit Depth") => &["16 bit", "8 bit"],
        ("ImportHeightmap", _) => &["bilinear", "nearest"],
        _ => &["default"],
    }
}

/// Steep places slide to `slope`, or to a share of it that falls with the height.
fn relaxed(field: &Field, slope: f32, scaled: bool, duration: f32) -> Field {
    let limit = if scaled {
        let (lo, hi) = field.range();
        field.map(|v| slope * (0.2 + 0.8 * (v - lo) / (hi - lo).max(1e-6)))
    } else {
        Field::constant(field.n, slope)
    };
    slide(field, &limit, duration)
}

/// Shifts to make straight things wander.
fn wander(x: f32, y: f32, seed: u32) -> [f32; 2] {
    [noise(x, y, seed), noise(x + 31.7, y - 12.3, seed)]
}
