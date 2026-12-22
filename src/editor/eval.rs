//! Computes the graph on a thread of its own, so the interface never waits for it.
use super::field::Value;
use super::library::specs;
use super::nodes::{self, Node, Setting, files, texture, tiles};
use super::units::World;
use astra::{Color, render::GpuLayer};
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, mpsc};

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
    /// A new number writes the files of all export nodes.
    pub export: u64,
    /// The name that export nodes can put in front of theirs.
    pub project: String,
    /// The size of the map, for the files.
    pub world: World,
}

#[derive(Clone)]
pub struct Computed {
    pub inputs: Vec<Option<Value>>,
    pub outputs: Vec<Option<Value>>,
    /// The picture on the node's card.
    pub picture: Option<GpuLayer>,
    /// Its outputs could not be made.
    pub failed: bool,
}
pub type Results = HashMap<u64, Arc<Computed>>;

/// Results so far, and whether more are coming.
pub struct Update {
    /// Which job this belongs to, counted from 1.
    pub serial: u64,
    pub results: Results,
    pub done: bool,
    /// Files written, and what went wrong.
    pub notes: Vec<Result<String, String>>,
}

/// How far the thread is, for an interface that looks at it now and then.
#[derive(Default)]
pub struct Progress {
    /// Nodes computed in this round, of how many, and the one that is being computed.
    pub done: AtomicUsize,
    pub all: AtomicUsize,
    pub node: AtomicU64,
}

/// The thread, for as long as this is held.
pub struct Worker {
    jobs: mpsc::Sender<(u64, Job)>,
    serial: u64,
    pub updates: mpsc::Receiver<Update>,
    pub progress: Arc<Progress>,
}
impl Worker {
    pub fn start() -> Self {
        let (jobs, inbox) = mpsc::channel::<(u64, Job)>();
        let (outbox, updates) = mpsc::channel();
        let progress = Arc::new(Progress::default());
        let shared = progress.clone();
        std::thread::spawn(move || {
            let mut cache = HashMap::new();
            let (mut round, mut exported) = (0, 0);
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
                    let done = n == full;
                    let files = done.then_some(job.export != exported);
                    let (results, notes) = run(&job, n, &mut cache, files, done.then_some(&shared));
                    if done {
                        exported = job.export;
                    }
                    let update = Update {
                        serial,
                        results,
                        done,
                        notes,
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
            progress,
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

/// Computes a graph once, on this thread. Writes no files.
pub fn once(job: &Job) -> Results {
    run(job, job.resolution, &mut Cache::new(), None, None).0
}

/// Computes what changed since the results in `cache`, which keeps only this run's. Files
/// are written only if `files` is given: those of nodes that export by themselves, or with
/// `true` those of all.
fn run(
    job: &Job,
    n: usize,
    cache: &mut Cache,
    files: Option<bool>,
    progress: Option<&Progress>,
) -> (Results, Vec<Result<String, String>>) {
    let mut keys: HashMap<u64, u64> = HashMap::new();
    let mut kept = Cache::new();
    let mut results = Results::new();
    let mut notes = Vec::new();
    if let Some(p) = progress {
        p.all.store(job.steps.len(), Relaxed);
    }
    let named = (job.steps.iter())
        .filter(|s| specs()[s.spec].name.starts_with("Export"))
        .flat_map(|s| &s.settings)
        .any(|(name, v)| *name == "File" && matches!(v, Setting::Text(p) if !p.is_empty()));
    for (index, step) in job.steps.iter().enumerate() {
        if let Some(p) = progress {
            p.done.store(index, Relaxed);
            p.node.store(step.id, Relaxed);
        }
        let spec = &specs()[step.spec];
        let mut hasher = DefaultHasher::new();
        (step.spec, n).hash(&mut hasher);
        if spec.name.starts_with("Export") {
            // Files change with the size of the world, heights do not.
            let World { size, height, .. } = job.world;
            (size.to_bits(), height.to_bits()).hash(&mut hasher);
        }
        for (name, value) in &step.settings {
            hash_setting(value, &mut hasher);
            if let ("File", Setting::Text(path)) = (*name, value) {
                // A file that changed on disk counts as a new value.
                let changed = std::fs::metadata(path).and_then(|m| m.modified()).ok();
                (!spec.outputs.is_empty())
                    .then_some(changed)
                    .hash(&mut hasher);
            }
        }
        for input in &step.inputs {
            input
                .map(|(node, port)| (keys.get(&node), port))
                .hash(&mut hasher);
        }
        let key = hasher.finish();
        keys.insert(step.id, key);
        let known = cache.get(&key).cloned();
        let fresh = known.is_none();
        let computed = known.unwrap_or_else(|| {
            let inputs: Vec<Option<Value>> = step
                .inputs
                .iter()
                .map(|input| {
                    let (node, port) = (*input)?;
                    results.get(&node)?.outputs.get(port)?.clone()
                })
                .collect();
            let node = Node::new(spec, &step.settings, &inputs, n);
            // One broken node must not take the others with it.
            let outputs = catch_unwind(AssertUnwindSafe(|| nodes::compute(&node)));
            let broken = outputs.is_err();
            let outputs = outputs.unwrap_or_else(|_| {
                notes.push(Err(format!("{} failed.", spec.name)));
                vec![None; spec.outputs.len()]
            });
            let named = matches!(node.find("File"), Some(Setting::Text(p)) if !p.is_empty());
            let unread = named && outputs.iter().any(Option::is_none);
            let mut shown = outputs.iter().chain(&inputs).flatten();
            let shown = if spec.name == "Preview" {
                // The colours say more than the heights below them.
                let color = shown.clone().find(|v| matches!(v, Value::Texture(_)));
                color.or_else(|| shown.next())
            } else {
                shown.next()
            };
            Arc::new(Computed {
                failed: broken || unread,
                picture: shown.map(picture),
                inputs,
                outputs,
            })
        });
        let node = Node::new(spec, &step.settings, &computed.inputs, n);
        let path = match node.find("File") {
            Some(Setting::Text(path)) => path.as_str(),
            _ => "",
        };
        if files.is_some() && !path.is_empty() && computed.outputs.iter().any(Option::is_none) {
            notes.push(Err(format!("{}: cannot read {path}", spec.name)));
        }
        if let Some(all) = files
            && spec.name.starts_with("Export")
            && (all || fresh && node.on("Auto Export on Node Update"))
            // Those without a file only matter if nothing has one.
            && (!path.is_empty() || !named)
        {
            notes.push(files::export(&node, &job.project, job.world).map(|path| {
                let name = path.file_name().unwrap_or(path.as_os_str());
                let wrote = format!("Wrote {}", name.display());
                match (spec.name, node.height("input")) {
                    ("ExportHeightmap" | "ExportTiled", Some(h)) => {
                        format!("{wrote}: {}", job.world.span(h))
                    }
                    ("ExportWorld", _) => match tiles::summary(&node, job.world) {
                        Some(text) => format!("{wrote}: {text}"),
                        None => wrote,
                    },
                    _ => wrote,
                }
            }));
        }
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
    (results, notes)
}

fn hash_setting(value: &Setting, hasher: &mut DefaultHasher) {
    let mut numbers = |values: &mut dyn Iterator<Item = f32>| {
        values.for_each(|v| v.to_bits().hash(hasher));
    };
    match value {
        Setting::Number(v) => v.to_bits().hash(hasher),
        Setting::Flag(v) => v.hash(hasher),
        Setting::Choice(v) => v.hash(hasher),
        Setting::Range(a, b) => (a.to_bits(), b.to_bits()).hash(hasher),
        Setting::Text(v) => v.hash(hasher),
        Setting::Place(v) => numbers(&mut v.iter().copied()),
        Setting::Points(v) => numbers(&mut v.iter().flatten().copied()),
        Setting::Color(v) => numbers(&mut v.iter().copied()),
        Setting::Gradient(v) => numbers(
            &mut v
                .iter()
                .flat_map(|(t, c)| [*t].into_iter().chain(c.iter().copied())),
        ),
        Setting::Curve(v) => numbers(&mut v.iter().copied()),
        Setting::Canvas(v) => numbers(&mut v.data.iter().copied()),
    }
}

/// A 128 pixel picture of a value.
pub fn picture(value: &Value) -> GpuLayer {
    const SIDE: usize = 128;
    let pixels: Vec<Color> = texture::picture_of(value, SIDE)
        .data
        .iter()
        .map(|&[r, g, b, a]| Color::rgba(r, g, b, a))
        .collect();
    GpuLayer::from_pixels(SIDE as u32, SIDE as u32, &pixels)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::defaults;
    use crate::editor::field::{Field, Line, Points};
    use crate::editor::library::{Kind, Spec};
    use crate::editor::nodes::{patterns_sample, texture::sample_picture};

    /// Something to connect to an input of each type.
    fn sample(kind: &str, name: &str, i: usize, n: usize) -> Value {
        let points: Points = vec![
            [0.2, 0.3, 0.4],
            [0.7, 0.25, 0.9],
            [0.6, 0.8, 0.6],
            [0.25, 0.7, 0.2],
        ];
        match kind {
            "texture" => sample_picture(n),
            "cloud" => points.into(),
            // It crosses itself, so that there is a loop to remove.
            "path" => Line {
                points: (0..24)
                    .map(|k| {
                        let t = k as f32 / 23.;
                        let turn = t * 16.;
                        let [x, y] = [0.15 + 0.6 * t, 0.5];
                        [x + 0.14 * turn.cos(), y + 0.2 * turn.sin(), 0.2 + 0.5 * t]
                    })
                    .collect(),
                closed: i % 2 == 1,
            }
            .into(),
            // A lake in the low part of the ground, not water everywhere.
            _ if name.contains("water") || name.contains("depth") => {
                let Value::Height(ground) = patterns_sample(n, 1) else {
                    unreachable!()
                };
                let level = 0.45 + 0.05 * i as f32;
                ground.map(|v| (level - v).max(0.)).into()
            }
            "kernel" => Value::Kernel(
                Field::generate(9, |x, y| (1. - (x - 0.5).hypot(y - 0.4) * 2.).max(0.)).into(),
            ),
            "vector" => Value::Vector(vec![0.1, 0.5, 0.9, i as f32].into()),
            _ if name == "regions" => {
                Field::generate(n, |x, _| ((x * 6.).floor() + 1.).min(6.) / 6.).into()
            }
            _ => patterns_sample(n, i as u32 + 1),
        }
    }
    fn settings(spec: &Spec) -> Vec<(&'static str, Setting)> {
        spec.settings
            .iter()
            .map(|&(kind, name)| {
                let value = match kind {
                    // Something to correct, and to cover with a mask.
                    Kind::Canvas => Setting::Canvas(Field::generate(32, |x, y| x * y).into()),
                    Kind::Curve => Setting::Curve(vec![0.5, 0.9, 0.3, 0.6]),
                    _ => defaults::setting(spec.name, kind, name),
                };
                (name, value)
            })
            .collect()
    }
    fn different(a: &[Option<Value>], b: &[Option<Value>]) -> bool {
        let differ = |a: &[f32], b: &[f32]| {
            a.len() != b.len() || a.iter().zip(b).any(|(a, b)| (a - b).abs() > 1e-7)
        };
        a.iter().zip(b).any(|(a, b)| match (a, b) {
            (Some(Value::Height(a)), Some(Value::Height(b)))
            | (Some(Value::Kernel(a)), Some(Value::Kernel(b))) => differ(&a.data, &b.data),
            (Some(Value::Texture(a)), Some(Value::Texture(b))) => {
                differ(a.data.as_flattened(), b.data.as_flattened())
            }
            (Some(Value::Cloud(a)), Some(Value::Cloud(b))) => {
                differ(a.as_flattened(), b.as_flattened())
            }
            (Some(Value::Path(a)), Some(Value::Path(b))) => {
                a.closed != b.closed || differ(a.points.as_flattened(), b.points.as_flattened())
            }
            (Some(Value::Vector(a)), Some(Value::Vector(b))) => differ(a, b),
            (None, None) => false,
            _ => true,
        })
    }
    fn finite(value: &Value) -> bool {
        let all = |v: &[f32]| v.iter().all(|v| v.is_finite());
        match value {
            Value::Height(f) | Value::Kernel(f) => all(&f.data),
            Value::Texture(t) => all(t.data.as_flattened()),
            Value::Cloud(p) => all(p.as_flattened()),
            Value::Path(p) => all(p.points.as_flattened()),
            Value::Vector(v) => all(v),
        }
    }
    /// Other values to try a setting with.
    fn others(spec: &Spec, kind: Kind, name: &str, now: &Setting) -> Vec<Setting> {
        match now {
            Setting::Number(v) => {
                let (_, range, _) = defaults::number(spec.name, kind, name);
                let (a, b) = (*range.start(), *range.end());
                [0., 0.02, 0.15, 0.4, 0.7, 1.]
                    .map(|t| a + (b - a) * t)
                    .into_iter()
                    .map(|v| if kind == Kind::Integer { v.round() } else { v })
                    .filter(|other| other != v)
                    .map(Setting::Number)
                    .collect()
            }
            Setting::Flag(v) => vec![Setting::Flag(!v)],
            Setting::Choice(v) => (0..nodes::options(spec.name, name).len())
                .filter(|other| other != v)
                .map(Setting::Choice)
                .collect(),
            Setting::Range(..) => vec![Setting::Range(0.3, 0.6), Setting::Range(0.1, 0.9)],
            Setting::Place(_) => vec![Setting::Place([0.3, 0.65])],
            Setting::Points(_) => vec![Setting::Points(vec![[0.1, 0.2, 1.], [0.9, 0.7, 1.]])],
            Setting::Color(_) => vec![Setting::Color([0.1, 0.8, 0.3, 1.])],
            Setting::Gradient(_) => vec![Setting::Gradient(vec![(0., [0.; 4]), (1., [1.; 4])])],
            Setting::Curve(_) => vec![Setting::Curve(vec![0.2, 0.9, 0.1])],
            Setting::Canvas(_) => vec![Setting::Canvas(Field::generate(8, |x, y| x * y).into())],
            Setting::Text(_) => Vec::new(),
        }
    }

    /// Every node gives something of its own on every output, with finite numbers, and
    /// each of its settings changes the result.
    #[test]
    fn every_kind_is_described() {
        for spec in specs() {
            assert!(
                !super::super::library::about(spec.name).is_empty(),
                "{}",
                spec.name
            );
        }
    }

    #[test]
    fn every_node_computes_and_every_setting_counts() {
        let threads = std::thread::available_parallelism().map_or(4, usize::from);
        let next = std::sync::atomic::AtomicUsize::new(0);
        let faults = std::sync::Mutex::new(Vec::new());
        let n = 48;
        std::thread::scope(|scope| {
            for _ in 0..threads {
                scope.spawn(|| {
                    loop {
                        let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some(spec) = specs().get(i) else { break };
                        if let Err(e) = catch_unwind(|| check(spec, n)) {
                            let text = e.downcast_ref::<String>().cloned();
                            faults.lock().unwrap().push(vec![format!(
                                "{}: {}",
                                spec.name,
                                text.unwrap_or_default()
                            )]);
                        } else {
                            faults.lock().unwrap().push(check(spec, n));
                        }
                    }
                });
            }
        });
        let faults = faults.into_inner().unwrap().concat();
        assert!(faults.is_empty(), "\n{}", faults.join("\n"));
    }

    fn check(spec: &Spec, n: usize) -> Vec<String> {
        let mut faults = Vec::new();
        // Files, and nodes that only show their inputs, are tested by themselves.
        let files = spec.settings.iter().any(|s| s.1 == "File");
        if files || spec.outputs.is_empty() {
            return faults;
        }
        let settings = settings(spec);
        let ports = spec.inputs.len().max(usize::from(spec.name == "Receive"));
        let inputs: Vec<_> = (0..ports)
            .map(|i| {
                let (kind, name) = spec.inputs.get(i).copied().unwrap_or(("heightmap", ""));
                Some(sample(kind, name, i, n))
            })
            .collect();
        // Nothing connected must not break anything.
        nodes::compute(&Node::new(spec, &settings, &vec![None; ports], n));
        let node = Node::new(spec, &settings, &inputs, n);
        let outputs = nodes::compute(&node);
        for ((kind, name), value) in spec.outputs.iter().zip(&outputs) {
            match value {
                None => faults.push(format!("{}: no {name}", spec.name)),
                Some(v) if !finite(v) => faults.push(format!("{}: broken {name}", spec.name)),
                Some(v) => {
                    let fits = matches!(
                        (*kind, v),
                        ("heightmap", Value::Height(_))
                            | ("texture", Value::Texture(_))
                            | ("cloud", Value::Cloud(_))
                            | ("path", Value::Path(_))
                            | ("kernel", Value::Kernel(_))
                            | ("vector", Value::Vector(_))
                    );
                    if !fits {
                        faults.push(format!("{}: {name} is no {kind}", spec.name));
                    }
                    if let Value::Height(f) = v
                        && f.data.len() != n * n
                    {
                        faults.push(format!("{}: {name} has a wrong size", spec.name));
                    }
                }
            }
        }
        // What a setting needs around it to matter: all switches on, or as they are, with
        // or without inputs that take its place.
        let on = |to: bool| -> Vec<_> {
            settings
                .iter()
                .map(|(name, v)| match v {
                    Setting::Flag(_) => (*name, Setting::Flag(to)),
                    _ => (*name, v.clone()),
                })
                .collect()
        };
        let bare: Vec<_> = inputs
            .iter()
            .zip(&spec.inputs)
            .enumerate()
            .map(|(i, (v, port))| {
                let first = i == 0
                    && !matches!(port.1, "dx" | "dr" | "envelope")
                    && !port.1.contains("depth");
                let needed = first
                    || [
                        "input",
                        "elevation",
                        "path",
                        "cloud",
                        "sites",
                        "water",
                        "source",
                        "target",
                    ]
                    .iter()
                    .any(|word| port.1.contains(word))
                        && !port.1.ends_with("depth_in")
                    || port.1 == "b"
                    || port.1.contains("feature")
                    || port.1.contains("texture")
                    || port.1 == "water_depth_in" && spec.category.ends_with("Water");
                if needed { v.clone() } else { None }
            })
            .collect();
        let mut cases = vec![(settings.clone(), inputs.clone())];
        for around in [on(true), on(false), settings.clone()] {
            for inputs in [&inputs, &bare] {
                cases.push((around.clone(), inputs.clone()));
            }
        }
        // Numbers away from values that switch something off, and each input missing.
        for k in 0..10 {
            let mut around = on(k % 2 == 0);
            for (i, (_, value)) in around.iter_mut().enumerate() {
                let (kind, name) = spec.settings[i];
                if let Setting::Number(v) = value {
                    let (_, range, _) = defaults::number(spec.name, kind, name);
                    let t = [0.3, 0.02, 0.55, 0.2, 0.7][(i + k) % 5];
                    *v = range.start() + (range.end() - range.start()) * t;
                    if kind == Kind::Integer {
                        *v = v.round();
                    }
                }
            }
            cases.push((around.clone(), inputs.clone()));
            cases.push((around, bare.clone()));
        }
        for i in 0..inputs.len() {
            let mut without = inputs.clone();
            without[i] = None;
            cases.push((settings.clone(), without));
        }
        // Modes that other settings depend on.
        for (i, (_, value)) in settings.iter().enumerate() {
            if let Setting::Choice(_) = value {
                let (kind, name) = spec.settings[i];
                for other in others(spec, kind, name, value) {
                    let mut around = on(true);
                    around[i].1 = other;
                    cases.push((around, bare.clone()));
                }
            }
        }
        for (i, &(kind, name)) in spec.settings.iter().enumerate() {
            let idle = match (spec.name, name) {
                // A tag only connects nodes.
                _ if kind == Kind::Text => true,
                // Where it runs, not what it does.
                ("Median3x3", "GPU") => true,
                // How the viewport draws them.
                ("ScatterObjects", "Show As") => true,
                // Yes and no stay what they are.
                ("SelectGt" | "SelectInterval" | "IslandLandMask", "Gain" | "Gamma") => true,
                // The sample is never outside of the range.
                ("ColorizeGradient", "clamp_alpha") => true,
                _ => false,
            };
            if idle {
                continue;
            }
            let counts = cases.iter().any(|(around, inputs)| {
                let run = |around: &[(&'static str, Setting)]| {
                    nodes::compute(&Node::new(spec, around, inputs, n))
                };
                let before = run(around);
                others(spec, kind, name, &around[i].1).into_iter().any(|v| {
                    let mut around = around.clone();
                    around[i].1 = v;
                    different(&before, &run(&around))
                })
            });
            if !counts {
                faults.push(format!("{}: {name} changes nothing", spec.name));
            }
        }
        faults
    }

    /// Writes the picture of every node, 16 in a row, to the file `ASTRA_SHEET` names.
    #[test]
    #[ignore = "makes a picture to look at"]
    fn sheet() {
        let path = std::env::var("ASTRA_SHEET").expect("a file name");
        let (n, side, columns) = (256, 128, 16);
        let rows = specs().len().div_ceil(columns);
        let mut image = vec![20u8; side * columns * side * rows * 3];
        for (i, spec) in specs().iter().enumerate() {
            let settings = settings(spec);
            let inputs: Vec<_> = (spec.inputs.iter().enumerate())
                .map(|(i, p)| {
                    let main = i == 0 || !matches!(p.0, "heightmap");
                    let odd = matches!(p.1, "dx" | "dy" | "dr" | "envelope" | "mask" | "noise");
                    let needed = main && !odd || p.1.contains("elevation") || p.1 == "input 2";
                    needed.then(|| sample(p.0, p.1, i, n))
                })
                .collect();
            let out = nodes::compute(&Node::new(spec, &settings, &inputs, n));
            let Some(value) = out.iter().flatten().next() else {
                continue;
            };
            let picture = texture::picture_of(value, side);
            for (k, c) in picture.data.iter().enumerate() {
                let x = i % columns * side + k % side;
                let y = i / columns * side + k / side;
                let at = (y * side * columns + x) * 3;
                if k % side > 0 && k / side > 0 {
                    for (to, v) in image[at..at + 3].iter_mut().zip(c) {
                        *to = (v.clamp(0., 1.) * 255.) as u8;
                    }
                }
            }
        }
        let file = std::fs::File::create(path).unwrap();
        let mut png = png::Encoder::new(file, (side * columns) as u32, (side * rows) as u32);
        png.set_color(png::ColorType::Rgb);
        let mut writer = png.write_header().unwrap();
        writer.write_image_data(&image).unwrap();
    }

    /// What export nodes write can be read back.
    #[test]
    fn files_survive_the_way_out_and_back() {
        let folder = std::env::temp_dir().join(format!("astra-files-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let n = 32;
        let spec = |name: &str| {
            specs()
                .iter()
                .find(|s| s.name == name)
                .expect("a known node")
        };
        let with = |spec: &Spec, file: &std::path::Path, more: &[(&str, Setting)]| {
            let mut all = settings(spec);
            for (name, value) in &mut all {
                if *name == "File" {
                    *value = Setting::Text(file.display().to_string());
                }
                if let Some((_, v)) = more.iter().find(|m| m.0 == *name) {
                    *value = v.clone();
                }
            }
            all
        };
        for (out, back, end) in [
            ("ExportHeightmap", "ImportHeightmap", "png"),
            ("ExportTexture", "ImportTexture", "png"),
            ("ExportCloud", "CloudFromCsv", "csv"),
            ("ExportPath", "PathFromCsv", "csv"),
        ] {
            let (out, back) = (spec(out), spec(back));
            let value = match sample(out.inputs[0].0, "", 0, n) {
                Value::Height(f) => Arc::unwrap_or_clone(f).normalized().into(),
                other => other,
            };
            let prefix = ("Add Project Name as Prefix", Setting::Flag(true));
            let all = with(out, &folder.join(out.name), &[prefix]);
            let inputs = [Some(value.clone())];
            let path = files::export(&Node::new(out, &all, &inputs, n), "dunes", World::default())
                .unwrap();
            let expected = folder.join(format!("dunes_{}.{end}", out.name));
            assert_eq!(path, expected);
            let all = with(back, &path, &[]);
            let read = nodes::compute(&Node::new(back, &all, &[], n));
            let close = |a: &[f32], b: &[f32]| {
                assert_eq!(a.len(), b.len());
                assert!(a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.006), "{end}");
            };
            match (&value, read[0].as_ref().unwrap()) {
                (Value::Height(a), Value::Height(b)) => close(&a.data, &b.data),
                (Value::Texture(a), Value::Texture(b)) => {
                    close(a.data.as_flattened(), b.data.as_flattened());
                }
                (Value::Cloud(a), Value::Cloud(b)) => close(a.as_flattened(), b.as_flattened()),
                (Value::Path(a), Value::Path(b)) => {
                    close(a.points.as_flattened(), b.points.as_flattened());
                }
                _ => panic!("another type came back"),
            }
        }
        for (name, choices) in [
            ("ExportAsset", 3),
            ("ExportTiled", 1),
            ("ExportInstances", 1),
            ("ExportWorld", 1),
            ("ExportNormalMap", 1),
            ("ExportHeightmap", 3),
            ("ExportCloudToPly", 1),
            ("ExportPointsToPly", 1),
        ] {
            let spec = spec(name);
            let inputs: Vec<_> = (spec.inputs.iter().enumerate())
                .map(|(i, p)| Some(sample(p.0, "", i, n)))
                .collect();
            for format in 0..choices {
                let more = [
                    ("Export Format", Setting::Choice(format)),
                    ("File Format", Setting::Choice(format)),
                    ("Mesh Type", Setting::Choice(format % 2)),
                ];
                let all = with(spec, &folder.join(format!("{name}{format}")), &more);
                let path = files::export(&Node::new(spec, &all, &inputs, n), "p", World::default())
                    .unwrap();
                assert!(std::fs::metadata(path).unwrap().len() > 60, "{name}");
            }
            let all = settings(spec);
            let node = Node::new(spec, &all, &inputs, n);
            assert!(
                files::export(&node, "p", World::default()).is_err(),
                "no file chosen"
            );
        }
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
