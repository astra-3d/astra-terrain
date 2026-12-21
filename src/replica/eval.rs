//! Computes the graph on a thread of its own, so the interface never waits for it.
use super::field::{self, Erosion, Field, Fractal, Shape, Value};
use super::library::{Spec, specs};
use astra::{Color, render::GpuLayer};
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Arc, mpsc};

/// The value of a setting, detached from the signals of the interface.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Setting {
    Number(f64),
    Flag(bool),
    Choice(usize),
    Range(f64, f64),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub id: u64,
    pub spec: usize,
    pub settings: Vec<(&'static str, Setting)>,
    /// Where each input comes from: a node and its output.
    pub inputs: Vec<Option<(u64, usize)>>,
}

/// Nodes in an order in which every input is ready.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Job {
    pub steps: Vec<Step>,
    pub resolution: usize,
    /// A new number throws away earlier results.
    pub round: u64,
}

#[derive(Clone)]
pub struct Computed {
    pub inputs: Vec<Option<Value>>,
    pub outputs: Vec<Option<Value>>,
    /// The picture on the node's card.
    pub picture: Option<GpuLayer>,
}
pub type Results = HashMap<u64, Arc<Computed>>;

/// Results so far, and whether more are coming.
pub struct Update {
    /// Which job this belongs to, counted from 1.
    pub serial: u64,
    pub results: Results,
    pub done: bool,
}

/// The thread, for as long as this is held.
pub struct Worker {
    jobs: mpsc::Sender<(u64, Job)>,
    serial: u64,
    pub updates: mpsc::Receiver<Update>,
}
impl Worker {
    pub fn start() -> Self {
        let (jobs, inbox) = mpsc::channel::<(u64, Job)>();
        let (outbox, updates) = mpsc::channel();
        std::thread::spawn(move || {
            let mut cache = HashMap::new();
            let mut round = 0;
            let mut next = inbox.recv().ok();
            while let Some((mut serial, mut job)) = next.take() {
                // Only the newest request matters.
                while let Ok(newer) = inbox.try_recv() {
                    (serial, job) = newer;
                }
                if job.round != round {
                    round = job.round;
                    cache.clear();
                }
                // A quick draft first, so that dragging a slider shows something at once.
                let full = job.resolution;
                for n in [128, 256, full] {
                    if n > full || (n == 256 && full <= 512) {
                        continue;
                    }
                    let results = run(&job, n, &mut cache);
                    let update = Update {
                        serial,
                        results,
                        done: n == full,
                    };
                    if outbox.send(update).is_err() {
                        return;
                    }
                    if let Ok(newer) = inbox.try_recv() {
                        next = Some(newer);
                        break;
                    }
                }
                if next.is_none() {
                    next = inbox.recv().ok();
                }
            }
        });
        Self {
            jobs,
            serial: 0,
            updates,
        }
    }
    /// Asks for `job` instead of whatever was asked before, and returns its number.
    pub fn send(&mut self, job: Job) -> u64 {
        self.serial += 1;
        let _ = self.jobs.send((self.serial, job));
        self.serial
    }
}

type Cache = HashMap<u64, Arc<Computed>>;

/// Computes what changed since the results in `cache`, which keeps only this run's.
fn run(job: &Job, n: usize, cache: &mut Cache) -> Results {
    let mut keys: HashMap<u64, u64> = HashMap::new();
    let mut kept = Cache::new();
    let mut results = Results::new();
    for step in &job.steps {
        let mut hasher = DefaultHasher::new();
        (step.spec, n).hash(&mut hasher);
        for (_, value) in &step.settings {
            match *value {
                Setting::Number(v) => v.to_bits().hash(&mut hasher),
                Setting::Flag(v) => v.hash(&mut hasher),
                Setting::Choice(v) => v.hash(&mut hasher),
                Setting::Range(a, b) => (a.to_bits(), b.to_bits()).hash(&mut hasher),
            }
        }
        for input in &step.inputs {
            input
                .map(|(node, port)| (keys.get(&node), port))
                .hash(&mut hasher);
        }
        let key = hasher.finish();
        keys.insert(step.id, key);
        let computed = cache.get(&key).cloned().unwrap_or_else(|| {
            let inputs: Vec<Option<Value>> = step
                .inputs
                .iter()
                .map(|input| {
                    let (node, port) = (*input)?;
                    results.get(&node)?.outputs.get(port)?.clone()
                })
                .collect();
            let spec = &specs()[step.spec];
            let outputs = compute(spec, &step.settings, &inputs, n);
            let shown = outputs.iter().chain(&inputs).flatten().next();
            Arc::new(Computed {
                picture: shown.map(picture),
                inputs,
                outputs,
            })
        });
        kept.insert(key, computed.clone());
        results.insert(step.id, computed);
    }
    // Keep results of other resolutions: drafts and the full size take turns.
    for (key, computed) in cache.drain() {
        if kept.len() < 256 {
            kept.entry(key).or_insert(computed);
        }
    }
    *cache = kept;
    results
}

/// A 128 pixel picture of a value.
fn picture(value: &Value) -> GpuLayer {
    const SIDE: usize = 128;
    let at = |i: usize| {
        (
            (i % SIDE) as f32 / (SIDE - 1) as f32,
            (i / SIDE) as f32 / (SIDE - 1) as f32,
        )
    };
    let pixels: Vec<Color> = match value {
        Value::Height(field) => {
            let (lo, hi) = field.range();
            let span = (hi - lo).max(1e-6);
            (0..SIDE * SIDE)
                .map(|i| {
                    let (x, y) = at(i);
                    let v = (field.at(x, y) - lo) / span;
                    Color::rgba(v, v, v, 1.)
                })
                .collect()
        }
        Value::Texture(texture) => {
            let (n, colors) = &**texture;
            (0..SIDE * SIDE)
                .map(|i| {
                    let (x, y) = at(i);
                    let last = (n - 1) as f32;
                    let [r, g, b] = colors[(y * last) as usize * n + (x * last) as usize];
                    Color::rgba(r, g, b, 1.)
                })
                .collect()
        }
    };
    GpuLayer::from_pixels(SIDE as u32, SIDE as u32, &pixels)
}

struct Settings<'a>(&'a [(&'static str, Setting)]);
impl Settings<'_> {
    fn get(&self, name: &str) -> Option<Setting> {
        self.0.iter().find(|(n, _)| *n == name).map(|&(_, v)| v)
    }
    fn number(&self, name: &str, default: f32) -> f32 {
        match self.get(name) {
            Some(Setting::Number(v)) => v as f32,
            _ => default,
        }
    }
    fn flag(&self, name: &str) -> bool {
        self.get(name) == Some(Setting::Flag(true))
    }
    fn choice(&self, name: &str) -> usize {
        match self.get(name) {
            Some(Setting::Choice(v)) => v,
            _ => 0,
        }
    }
    fn fractal(&self, shape: Shape) -> Fractal {
        Fractal {
            shape,
            frequency: self.number("Spatial Frequency", 2.),
            octaves: self.number("Octaves", 8.).clamp(1., 12.) as u32,
            persistence: self.number("Persistence", 0.5),
            lacunarity: self.number("Lacunarity", 2.),
            seed: self.number("Seed", 0.) as u32,
            weight: self.number("Weight", 0.7),
        }
    }
}

/// One node. Kinds without a computation of their own hand their input on.
fn compute(
    spec: &Spec,
    settings: &[(&'static str, Setting)],
    inputs: &[Option<Value>],
    n: usize,
) -> Vec<Option<Value>> {
    let s = Settings(settings);
    let input = |name: &str| {
        let i = spec.inputs.iter().position(|(_, n)| *n == name)?;
        inputs.get(i)?.as_ref()?.height().cloned()
    };
    let first = || inputs.iter().flatten().find_map(|v| v.height().cloned());
    let (dx, dy) = (input("dx").or_else(|| input("dr")), input("dy"));
    let make = |f: &(dyn Fn(f32, f32) -> f32 + Sync)| {
        Field::generate(n, |x, y| {
            let shift = |d: &Option<Arc<Field>>| d.as_ref().map_or(0., |d| d.at(x, y) * 0.5);
            f(x + shift(&dx), y + shift(&dy))
        })
    };
    let fbm = |shape| {
        let f = s.fractal(shape);
        make(&|x, y| f.sample(x, y)).normalized()
    };
    let centred =
        |f: &(dyn Fn(f32) -> f32 + Sync)| make(&|x, y| f(((x - 0.5).hypot(y - 0.5) * 2.).min(1.)));
    let mut extra: HashMap<&str, Value> = HashMap::new();
    let mut texture = None;
    let sub = spec.category.split('/').nth(1).unwrap_or_default();
    let out: Option<Field> = match (spec.group(), sub, spec.name) {
        (_, "Coherent", name) => Some(match name {
            "NoiseRidged" | "NoiseJordan" | "NoiseSwiss" => fbm(Shape::Ridged),
            "NoisePingpong" => fbm(Shape::Billow),
            "NoiseFbm" => fbm([Shape::Smooth, Shape::Ridged, Shape::Billow, Shape::Cells]
                [s.choice("Type").min(3)]),
            "Noise" => {
                let f = Fractal {
                    octaves: 1,
                    ..s.fractal(Shape::Smooth)
                };
                make(&|x, y| f.sample(x, y)).normalized()
            }
            _ if name.starts_with("Voron") || name.starts_with("Polygon") => fbm(Shape::Cells),
            _ if name.starts_with("Vorol") || name == "Vororand" => fbm(Shape::Edges),
            "GaborWaveFbm" | "Phasor" => {
                let f = s.fractal(Shape::Smooth);
                make(&|x, y| {
                    ((f.sample(x, y) * 9. + (x + y) * 5.).sin() * 0.5 + 0.5) * f.sample(y, x)
                })
                .normalized()
            }
            _ => fbm(Shape::Smooth),
        }),
        (_, "Random", _) => {
            let f = Fractal {
                frequency: n as f32 * 0.5,
                octaves: 1,
                ..s.fractal(Shape::Smooth)
            };
            Some(make(&|x, y| f.sample(x, y)))
        }
        (_, "Function", name) => {
            let k = s.number("Spatial Frequency", s.number("kw", 2.)).max(0.5);
            Some(match name {
                "Constant" => make(&|_, _| s.number("value", 0.5)),
                "Slope" => make(&|x, _| x),
                "Step" => make(&|x, _| if x > 0.5 { 1. } else { 0. }),
                "Paraboloid" => centred(&|r| 1. - r * r),
                "GaussianPulse" => centred(&|r| (-r * r * 6.).exp()),
                "BumpLorentzian" => centred(&|r| 1. / (1. + r * r * 12.)),
                "Bump" => centred(&|r| (1. - r * r).powi(2)),
                "WaveSine" => make(&|x, _| (x * k * std::f32::consts::TAU).sin() * 0.5 + 0.5),
                "WaveSquare" => make(&|x, _| if (x * k).fract() < 0.5 { 1. } else { 0. }),
                "WaveTriangular" => make(&|x, _| 1. - ((x * k).fract() * 2. - 1.).abs()),
                "WaveDune" => make(&|x, y| {
                    let t = (x * k + field::noise(x * 2., y * 2., 3) * 0.3).rem_euclid(1.);
                    if t < 0.75 { t / 0.75 } else { (1. - t) / 0.25 }
                }),
                _ => centred(&|r| 1. - r),
            })
        }
        (_, "Geological", name) => {
            let ridges = s.fractal(Shape::Ridged);
            let soft = s.fractal(Shape::Smooth);
            Some(
                match name {
                    "Crater" => make(&|x, y| {
                        let r =
                            (x - 0.5).hypot(y - 0.5) * 3.4 + 0.1 * field::noise(x * 6., y * 6., 1);
                        if r < 1. {
                            r * r
                        } else {
                            (-(r - 1.) * 5.).exp()
                        }
                    }),
                    "Multisteps" | "Plates" | "Badlands" => make(&|x, y| {
                        let v = soft.sample(x, y) * 9.;
                        (v.floor() + v.fract().powi(6)) / 9.
                    }),
                    "BasaltField" => make(&|x, y| {
                        Fractal {
                            shape: Shape::Cells,
                            octaves: 2,
                            frequency: 9.,
                            ..soft
                        }
                        .sample(x, y)
                    }),
                    "Rift" => make(&|x, y| (soft.sample(x, y) - 0.5).abs().sqrt()),
                    _ => make(&|x, y| {
                        let warp = field::noise(x * 3., y * 3., soft.seed) * 0.12;
                        let r = ((x - 0.5 + warp).hypot(y - 0.5 - warp) * 2.).min(1.);
                        let base = (1. - r) * (1. - r) * (3. - 2. * (1. - r));
                        base * (0.55 + 0.75 * ridges.sample(x, y))
                    }),
                }
                .normalized(),
            )
        }
        ("Erosion", "Hydraulic", name) => input("input").map(|h| {
            if name == "HydraulicStreamLog" || name == "HydraulicProcedural" {
                let flow = field::flow(&h.blurred(s.number("Prefilter Radius", 0.) * 0.05));
                let depth = s.number("Erosion Strength", 0.04) * 4.;
                let carved = flow.blurred(0.004).map(|a| (a - 0.12).max(0.) * depth);
                let result = h.zip(&carved, |h, c| h - c);
                extra.insert("flow_map", Value::Height(Arc::new(flow)));
                extra.insert("erosion", Value::Height(Arc::new(carved)));
                return result;
            }
            let ridge = s.flag("Enable Ridge Forcing").then(|| {
                let k = s.number("Ridge Spatial Frequency", 32.) / 4.;
                let amount = s.number("Ridge Height", 0.1) * 0.12;
                let shape = Fractal {
                    shape: Shape::Ridged,
                    frequency: k,
                    octaves: 2,
                    persistence: 0.5,
                    lacunarity: 2.,
                    seed: 5,
                    weight: 0.,
                };
                h.zip(
                    &Field::generate(n, |x, y| shape.sample(x, y) * amount),
                    |h, r| h + r * h,
                )
            });
            let start = ridge.unwrap_or_else(|| (*h).clone());
            let erosion = Erosion {
                density: s.number("Particle Density", 0.5).min(4.),
                seed: s.number("Seed", 0.) as u32,
                capacity: s.number("Sediment Capacity", 5.),
                erosion: s.number("Erosion Rate", 0.05),
                deposition: s.number("Deposition Rate", 0.2),
                inertia: s.number("Particle Inertia Factor", 0.2).clamp(0., 0.98),
                drag: s.number("Velocity Drag Rate", 0.001),
                evaporation: s.number("Evaporation Rate", 0.001),
                deposit_only: s.flag("Deposition Only Mode"),
                bias: s
                    .flag("Enable Directional Bias")
                    .then(|| s.number("Directional Bias Angle", 0.).to_radians()),
            };
            // Past this size only the change is computed coarsely; the detail stays.
            const LARGEST: usize = 1024;
            let [mut result, removed, laid] = if n > LARGEST {
                let coarse = start.resized(LARGEST);
                let [end, removed, laid] = erosion.run(&coarse);
                let change = end.zip(&coarse, |a, b| a - b);
                [
                    start.zip(&change, |h, c| h + c),
                    removed.resized(n),
                    laid.resized(n),
                ]
            } else {
                erosion.run(&start)
            };
            if s.flag("Enable Bedrock Resistance") {
                // Steep and low ground may lose less.
                let gap = 0.02 + s.number("Bedrock Elevation Gap", 0.05) * 1.6;
                result = result.zip(&h, |r, h| r.max(h - gap * (0.35 + h)));
            }
            if let Some(bedrock) = input("bedrock") {
                result = result.zip(&bedrock, f32::max);
            }
            extra.insert("erosion", Value::Height(Arc::new(removed)));
            extra.insert("deposition", Value::Height(Arc::new(laid)));
            result
        }),
        ("Erosion", "Deposition", _) => input("input").map(|h| {
            let talus = s.number("Slope", 1.).max(0.05);
            let passes = (s.number("Duration", 0.3) * 120.).clamp(1., 200.) as usize;
            field::relax(&h, talus, passes)
        }),
        ("Erosion", "Stratify", _) => input("input").map(|h| {
            let layers = s.fractal(Shape::Smooth);
            let step = |x: f32| x.floor() + x.fract().powi(3) * 0.75 + x.fract() * 0.25;
            Field::generate(n, |x, y| {
                let v = h.at(x, y);
                let tilt = layers.sample(x, y) * 1.5 + x * 1.2;
                (step(v * 11. + tilt) - tilt) / 11.
            })
        }),
        ("Filter", _, name) => first().map(|h| match name {
            "Laplace" | "PostProcess" | "Gain" | "Rescale" | "Remap" => (*h).clone(),
            "GammaCorrection" | "GammaCorrectionLocal" => {
                let gamma = s.number("gamma", 1.).max(0.05);
                h.map(|v| v.max(0.).powf(1. / gamma))
            }
            "Plateau" | "Saturate" | "RecurveKura" => {
                h.map(|v| 1. / (1. + (-(v - 0.5) * 12.).exp()))
            }
            "ShiftElevation" => h.map(|v| v + s.number("shift", 0.)),
            "ReverseAboveThreshold" => h.map(|v| if v > 0.5 { 1. - v } else { v }),
            "Fold" => h.map(|v| 1. - (v * 2. - 1.).abs()),
            "FillTalus" | "ProjectTalus" => field::relax(&h, 1., 40),
            "Clamp" | "ClampOblique" => h.map(|v| v.clamp(0.2, 0.8)),
            _ => h.blurred(s.number("radius", 0.02)),
        }),
        ("Boundaries", _, _) => first().map(|h| {
            Field::generate(n, |x, y| {
                let edge = x.min(1. - x).min(y).min(1. - y) * 5.;
                let t = edge.clamp(0., 1.);
                h.at(x, y) * t * t * (3. - 2. * t)
            })
        }),
        ("Operator", "Blend", _) => {
            let a = inputs.first().and_then(|v| v.as_ref()?.height().cloned());
            let b = inputs.get(1).and_then(|v| v.as_ref()?.height().cloned());
            match (a, b) {
                (Some(a), Some(b)) => {
                    let method = s.choice("Method");
                    Some(a.zip(&b, |a, b| mix(method, a, b)))
                }
                (a, b) => a.or(b).map(|h| (*h).clone()),
            }
        }
        ("Operator", "Transform", name) => first().map(|h| {
            let k = s.fractal(Shape::Smooth);
            let angle = s.number("angle", 30.).to_radians();
            Field::generate(n, |x, y| match name {
                "Rotate" => {
                    let (u, v) = (x - 0.5, y - 0.5);
                    h.at(
                        0.5 + u * angle.cos() - v * angle.sin(),
                        0.5 + u * angle.sin() + v * angle.cos(),
                    )
                }
                "Zoom" => h.at(0.25 + x * 0.5, 0.25 + y * 0.5),
                "Warp" => h.at(
                    x + (k.sample(x, y) - 0.5) * 0.3,
                    y + (k.sample(y, x) - 0.5) * 0.3,
                ),
                _ => h.at((x + 0.25).fract(), y),
            })
        }),
        ("Math", _, name) => first().map(|h| match name {
            "Inverse" => h.map(|v| 1. - v),
            "Abs" | "AbsSmooth" => h.map(|v| (v * 2. - 1.).abs()),
            "Cos" => h.map(|v| (v * std::f32::consts::TAU).cos() * 0.5 + 0.5),
            "Smoothstep" => h.map(|v| {
                let t = v.clamp(0., 1.);
                t * t * (3. - 2. * t)
            }),
            _ if name.starts_with("Gradient") => h.slope().normalized(),
            _ => (*h).clone(),
        }),
        ("Terrain Features", _, _) => first().map(|h| h.slope().blurred(0.004).normalized()),
        ("Hydrology", _, name) => first().map(|h| {
            let level = s.number("Elevation", 0.35);
            if name.starts_with("Flow") {
                return field::flow(&h).map(|a| ((a - 0.45) * 0.1).max(0.));
            }
            h.map(|v| (level - v).max(0.))
        }),
        ("Texture", _, _) if spec.outputs.iter().any(|(t, _)| *t == "texture") => {
            let shade = input("level").or_else(first);
            texture = match (shade, inputs.iter().flatten().next()) {
                (Some(level), _) => {
                    let level = Arc::unwrap_or_clone(level).normalized();
                    let reverse = s.flag("reverse_colormap");
                    let colors = level
                        .data
                        .iter()
                        .map(|&v| gradient(if reverse { 1. - v } else { v }))
                        .collect();
                    Some(Value::Texture(Arc::new((level.n, colors))))
                }
                (None, Some(value)) => Some(value.clone()),
                _ => None,
            };
            None
        }
        _ => first().map(|h| (*h).clone()),
    };
    let result = out.map(|mut field| {
        if let Some(control) = input("envelope") {
            field = field.zip(&control, |a, b| a * b);
        }
        if let (Some(mask), Some(before)) = (input("mask"), input("input")) {
            let change = field.zip(&before, |a, b| a - b);
            let kept = change.zip(&mask, |c, m| c * m);
            field = before.zip(&kept, |b, c| b + c);
        }
        if let Some(before) = input("input") {
            let amount = s.number("Mix Factor", 1.);
            let method = s.choice("Mix Method");
            if amount < 1. || method > 0 {
                field = before.zip(&field, |a, b| a + (mix_method(method, a, b) - a) * amount);
            }
        }
        post(field, &s)
    });
    let result = result.map(|f| Value::Height(Arc::new(f)));
    let main = spec
        .outputs
        .iter()
        .position(|(_, n)| *n == "output")
        .unwrap_or(0);
    spec.outputs
        .iter()
        .enumerate()
        .map(|(i, (kind, name))| match *kind {
            "texture" => texture.clone(),
            "heightmap" if i == main => result.clone(),
            "heightmap" => extra.get(name).cloned().or_else(|| result.clone()),
            _ => None,
        })
        .collect()
}

pub const BLEND_METHODS: [&str; 8] = [
    "add",
    "exclusion",
    "maximum",
    "minimum",
    "multiply",
    "overlay",
    "soft",
    "substract",
];
fn mix(method: usize, a: f32, b: f32) -> f32 {
    match method {
        0 => (a + b) * 0.5,
        1 => (a - b).abs(),
        2 => a.max(b),
        3 => a.min(b),
        4 => a * b,
        5 if a < 0.5 => 2. * a * b,
        5 => 1. - 2. * (1. - a) * (1. - b),
        6 => a * (0.5 + b * 0.5),
        _ => a - b,
    }
}
pub const MIX_METHODS: [&str; 4] = ["replace", "add", "max", "min"];
fn mix_method(method: usize, a: f32, b: f32) -> f32 {
    match method {
        0 => b,
        1 => a + b,
        2 => a.max(b),
        _ => a.min(b),
    }
}

/// The settings every heightmap node ends with.
fn post(mut field: Field, s: &Settings<'_>) -> Field {
    if s.flag("Invert Output") {
        field = field.map(|v| 1. - v);
    }
    let gamma = s.number("Gamma", 1.);
    let gain = s.number("Gain", 1.);
    if gamma != 1. {
        field = field.map(|v| v.max(0.).powf(1. / gamma.max(0.01)));
    }
    if gain != 1. {
        field = field.map(|v| {
            let v = v.clamp(0., 1.);
            if v < 0.5 {
                0.5 * (2. * v).powf(gain)
            } else {
                1. - 0.5 * (2. - 2. * v).powf(gain)
            }
        });
    }
    let radius = s.number("Smoothing Radius", 0.);
    if radius > 0. {
        field = field.blurred(radius);
    }
    if let Some(Setting::Range(lo, hi)) = s.get("Saturation Range")
        && (lo, hi) != (0., 1.)
    {
        field = field.map(|v| v.clamp(lo as f32, hi as f32));
    }
    if let Some(Setting::Range(lo, hi)) = s.get("Remap Range")
        && (lo, hi) != (0., 1.)
    {
        let (lo, hi) = (lo as f32, hi as f32);
        field = field.normalized().map(|v| lo + v * (hi - lo));
    }
    field
}

/// Sea floor to snow.
fn gradient(t: f32) -> [f32; 3] {
    const STOPS: [(f32, [f32; 3]); 7] = [
        (0., [0.05, 0.13, 0.36]),
        (0.3, [0.16, 0.36, 0.62]),
        (0.38, [0.78, 0.70, 0.50]),
        (0.46, [0.34, 0.50, 0.22]),
        (0.66, [0.42, 0.44, 0.27]),
        (0.84, [0.47, 0.40, 0.34]),
        (1., [0.90, 0.89, 0.87]),
    ];
    let i = STOPS.iter().rposition(|s| s.0 <= t).unwrap_or(0).min(5);
    let ((t0, a), (t1, b)) = (STOPS[i], STOPS[i + 1]);
    let k = ((t - t0) / (t1 - t0)).clamp(0., 1.);
    std::array::from_fn(|c| a[c] + (b[c] - a[c]) * k)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::replica::{document, library};

    /// Every kind of node runs with its default settings, with and without inputs. Those
    /// that only hand their input on are counted, so the documentation can say how many.
    #[test]
    fn every_node_gives_finite_results() {
        let n = 32;
        let ramp = |s: f32| {
            let field = Field::generate(n, |x, y| 0.15 + 0.7 * ((x * s).sin() * y).abs());
            Some(Value::Height(Arc::new(field)))
        };
        let (mut own, mut pass, mut none) = (0, Vec::new(), Vec::new());
        for (i, spec) in library::specs().iter().enumerate() {
            let settings = document::Settings::new(i);
            let settings: Vec<_> = (settings.items.iter())
                .filter_map(|(_, name, c)| Some((*name, c.setting()?)))
                .collect();
            let inputs: Vec<_> = (0..spec.inputs.len())
                .map(|p| ramp(7. + p as f32))
                .collect();
            compute(spec, &settings, &vec![None; inputs.len()], n);
            let outputs = compute(spec, &settings, &inputs, n);
            assert_eq!(outputs.len(), spec.outputs.len(), "{}", spec.name);
            let heights: Vec<_> = outputs.iter().flatten().filter_map(Value::height).collect();
            for field in &heights {
                assert_eq!(field.data.len(), n * n, "{}", spec.name);
                assert!(field.data.iter().all(|v| v.is_finite()), "{}", spec.name);
            }
            let first = inputs.iter().flatten().find_map(Value::height);
            let texture = outputs.iter().flatten().any(|v| v.height().is_none());
            if outputs.iter().flatten().next().is_none() {
                none.push(spec.name);
            } else if !texture && first.is_some_and(|f| heights.iter().all(|h| h.data == f.data)) {
                pass.push(spec.name);
            } else {
                own += 1;
            }
        }
        println!(
            "own {own}, pass on {} {pass:?}, nothing {} {none:?}",
            pass.len(),
            none.len()
        );
        assert!(own >= 130, "{own}");
    }
}
