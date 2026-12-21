//! The project: the graph, the settings of its nodes, its history and what it computed.
use super::eval::{Job, Results, Setting, Step};
use super::field::Value;
use super::library::{self, Kind, specs};
use astra::canvas::{Camera, Selection};
use astra::nodegraph::{Comment, Edit, Fragment, Graph, Group, Link, Node, Port, Socket};
use astra::reactive::{Scope, Signal, effect, signal};
use astra::style::{GraphStyle, Styles, Theme};
use astra::{Point, Rect, Vec2};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::ops::RangeInclusive;
use std::rc::Rc;

/// The value of a setting, bound to the widget that edits it.
#[derive(Clone, Copy)]
pub enum Control {
    Number(Signal<f64>),
    Flag(Signal<bool>),
    Choice(Signal<usize>),
    Range(Signal<(f64, f64)>),
    Text(Signal<String>),
}
impl Control {
    fn new(kind: Kind, name: &str) -> Self {
        match kind {
            Kind::Float | Kind::Integer | Kind::Seed | Kind::Frequency => {
                Control::Number(signal(number(kind, name).0))
            }
            Kind::Flag => Control::Flag(signal(false)),
            Kind::Choice => Control::Choice(signal(0)),
            Kind::Range => Control::Range(signal((0., 1.))),
            Kind::Text => Control::Text(signal(String::new())),
        }
    }
    pub fn setting(self) -> Option<Setting> {
        Some(match self {
            Control::Number(s) => Setting::Number(s.get()),
            Control::Flag(s) => Setting::Flag(s.get()),
            Control::Choice(s) => Setting::Choice(s.get()),
            Control::Range(s) => {
                let (lo, hi) = s.get();
                Setting::Range(lo, hi)
            }
            Control::Text(_) => return None,
        })
    }
    fn set(self, setting: Setting) {
        match (self, setting) {
            (Control::Number(s), Setting::Number(v)) => s.set_if_changed(v),
            (Control::Flag(s), Setting::Flag(v)) => s.set_if_changed(v),
            (Control::Choice(s), Setting::Choice(v)) => s.set_if_changed(v),
            (Control::Range(s), Setting::Range(a, b)) => s.set_if_changed((a, b)),
            _ => {}
        }
    }
}

/// Default, range and decimals of a number. Defaults and ranges of the hydraulic nodes
/// are those the reference capture shows.
pub fn number(kind: Kind, name: &str) -> (f64, RangeInclusive<f64>, usize) {
    match (kind, name) {
        (Kind::Seed, _) => (0., 0.0..=9999., 0),
        (Kind::Integer, "Octaves") => (8., 1.0..=12., 0),
        (Kind::Integer, _) => (4., 1.0..=64., 0),
        (_, "kw") => (4., 0.5..=32., 3),
        (Kind::Frequency, _) => (2., 0.5..=32., 3),
        (_, "Particle Density") => (0.5, 0.0..=4., 3),
        (_, "Sediment Capacity") => (5., 0.0..=40., 3),
        (_, "Erosion Rate") => (0.05, 0.0..=0.3, 3),
        (_, "Deposition Rate") => (0.2, 0.0..=0.3, 3),
        (_, "Particle Inertia Factor") => (0.2, 0.0..=0.9, 3),
        (_, "Ridge Spatial Frequency") => (32., 1.0..=128., 3),
        (_, "Ridge Height") => (0.1, 0.0..=1., 3),
        (_, "Bedrock Elevation Gap") => (0.05, 0.0..=1., 3),
        (_, "Bedrock Slope Gap") => (0., 0.0..=1., 3),
        (_, "Bedrock Slope Limit") => (2., 0.0..=10., 3),
        (_, "Velocity Drag Rate" | "Evaporation Rate") => (0.001, 0.0..=0.05, 3),
        (_, "Directional Bias Angle") => (0., -180.0..=180., 0),
        (_, "angle" | "Angle") => (30., -180.0..=180., 0),
        (_, "mask_radius") => (0.01, 0.0..=0.2, 3),
        (_, "Persistence") => (0.5, 0.0..=1., 3),
        (_, "Lacunarity") => (2., 1.0..=4., 3),
        (_, "Mix Factor" | "mask_gain" | "Slope" | "gamma") => (1., 0.0..=4., 3),
        (_, "Gain" | "Gamma" | "input1_weight" | "input2_weight") => (1., 0.01..=4., 3),
        (_, "Smoothing Radius" | "Prefilter Radius" | "shift") => (0., 0.0..=0.2, 3),
        (_, "Weight") => (0.7, 0.0..=1., 3),
        (_, "radius" | "Deposition Radius") => (0.02, 0.0..=0.2, 3),
        (_, "Erosion Strength") => (0.04, 0.0..=0.3, 3),
        (_, "Elevation") => (0.35, 0.0..=1., 3),
        (_, "Duration") => (0.3, 0.0..=1., 3),
        _ => (0.5, 0.0..=1., 3),
    }
}

/// The settings of one node.
pub struct Settings {
    pub spec: usize,
    pub items: Vec<(Kind, &'static str, Control)>,
    backup: RefCell<Vec<Option<Setting>>>,
}
impl Settings {
    pub fn new(spec: usize) -> Self {
        let items: Vec<_> = specs()[spec]
            .settings
            .iter()
            .map(|&(kind, name)| (kind, name, Control::new(kind, name)))
            .collect();
        let settings = Self {
            spec,
            items,
            backup: RefCell::default(),
        };
        // As the reference shows a new hydraulic node.
        if specs()[spec].name == "HydraulicParticle" {
            for name in ["Enable Ridge Forcing", "Enable Bedrock Resistance"] {
                if let Some(Control::Flag(on)) = settings.get(name) {
                    on.set(true);
                }
            }
        }
        settings.back_up();
        settings
    }
    pub fn get(&self, name: &str) -> Option<Control> {
        self.items.iter().find(|i| i.1 == name).map(|i| i.2)
    }
    fn values(&self) -> Vec<Option<Setting>> {
        self.items
            .iter()
            .map(|(_, _, c)| astra::reactive::untrack(|| c.setting()))
            .collect()
    }
    fn restore(&self, values: &[Option<Setting>]) {
        for ((_, _, control), value) in self.items.iter().zip(values) {
            if let Some(value) = value {
                control.set(*value);
            }
        }
    }
    pub fn back_up(&self) {
        *self.backup.borrow_mut() = self.values();
    }
    /// Swaps the settings with the backup.
    pub fn revert(&self) {
        let now = self.values();
        let backup = self.backup.replace(now);
        self.restore(&backup);
    }
    pub fn reset(&self) {
        let scope = Scope::new();
        self.restore(&scope.run(|| Self::new(self.spec)).values());
        scope.dispose();
    }
    /// One `name = value` line per setting.
    pub fn to_text(&self) -> String {
        let mut out = String::new();
        for ((_, name, _), value) in self.items.iter().zip(self.values()) {
            let value = match value {
                Some(Setting::Number(v)) => v.to_string(),
                Some(Setting::Flag(v)) => v.to_string(),
                Some(Setting::Choice(v)) => v.to_string(),
                Some(Setting::Range(a, b)) => format!("{a} {b}"),
                None => continue,
            };
            out += &format!("{name} = {value}\n");
        }
        out
    }
    /// Reads what [`to_text`](Self::to_text) wrote, skipping what it does not know.
    pub fn read_text(&self, text: &str) {
        for (name, value) in text.lines().filter_map(|l| l.split_once(" = ")) {
            let Some(control) = self.get(name) else {
                continue;
            };
            let mut numbers = value.split(' ').map(|v| v.parse::<f64>().ok());
            let first = numbers.next().flatten().filter(|v| v.is_finite());
            match control {
                Control::Number(_) => first.map(Setting::Number),
                Control::Flag(_) => value.parse().ok().map(Setting::Flag),
                Control::Choice(_) => value.parse().ok().map(Setting::Choice),
                Control::Range(_) => first
                    .zip(numbers.next().flatten())
                    .map(|(a, b)| Setting::Range(a, b)),
                Control::Text(_) => None,
            }
            .into_iter()
            .for_each(|setting| control.set(setting));
        }
    }
}

pub const RESOLUTIONS: [(&str, usize); 4] =
    [("512", 512), ("1k", 1024), ("2k", 2048), ("4k", 4096)];

/// The choice of a layer that shows none of its ports.
const NOTHING: usize = usize::MAX;

/// A layer of the viewer: its name and the port types it can show.
pub const LAYERS: [(&str, &[&str]); 6] = [
    ("color", &["texture", "heightmap"]),
    ("elevation", &["heightmap"]),
    ("normal_map", &["texture"]),
    ("path", &["path"]),
    ("points", &["cloud"]),
    ("water_depth", &["heightmap"]),
];

#[derive(Clone)]
struct Revision {
    graph: Rc<Graph>,
    selected: Selection,
}
#[derive(Default)]
struct History {
    past: VecDeque<Revision>,
    future: Vec<Revision>,
}

#[derive(Clone, Copy)]
pub struct Document {
    scope: Scope,
    pub graph: Signal<Rc<Graph>>,
    pub selection: Signal<Selection>,
    pub camera: Signal<Option<Camera>>,
    history: Signal<History>,
    settings: Signal<HashMap<u64, Rc<Settings>>>,
    pub straight: Signal<bool>,
    /// Where the canvas is and what it shows.
    pub view: Signal<Option<(Rect, Camera)>>,
    /// Index into [`RESOLUTIONS`].
    pub resolution: Signal<usize>,
    /// The node the viewer stays with, and the node it shows.
    pub pinned: Signal<Option<u64>>,
    pub shown: Signal<Option<u64>>,
    /// The same for the settings panel.
    pub held: Signal<Option<u64>>,
    pub edited: Signal<Option<u64>>,
    /// What each layer of the viewer shows: an index into its ports, or [`NOTHING`].
    pub layers: [Signal<usize>; 6],
    pub visible: [Signal<bool>; 6],
    pub results: Signal<Results>,
    /// Counts requests to compute everything again.
    pub round: Signal<u64>,
    /// Shown in the status bar.
    pub status: Signal<String>,
    pub progress: Signal<f32>,
}

fn metrics() -> GraphStyle {
    thread_local! {
        static STYLE: GraphStyle = GraphStyle::resolve(&Styles::new(Theme::reference_dark()));
    }
    STYLE.with(Clone::clone)
}

fn make_node(id: u64, spec: usize, at: Point) -> Node {
    let s = &specs()[spec];
    let ports = |list: &[(&str, &str)]| {
        list.iter()
            .map(|&(t, n)| Port::named(t, n))
            .collect::<Vec<_>>()
    };
    let style = metrics();
    let count = s.inputs.len() + s.outputs.len();
    let size = style
        .rows
        .map(|r| r.size(style.header, count, true))
        .unwrap_or_default();
    Node {
        id,
        title: s.name.into(),
        category: s.category.into(),
        rect: Rect::from_xywh(at.x, at.y, size.width, size.height),
        inputs: ports(&s.inputs),
        outputs: ports(&s.outputs),
    }
}

/// A project to start from: nodes, links by port name, settings and the selected node.
pub type Example = (
    &'static [(&'static str, f32, f32)],
    &'static [(usize, &'static str, usize, &'static str)],
    &'static [(usize, &'static str, f64)],
    u64,
);
/// The graph of the reference capture.
pub const EROSION: Example = (
    &[("NoiseFbm", 0., 0.), ("HydraulicParticle", 212.8, -13.7)],
    &[(0, "output", 1, "input")],
    &[],
    1,
);
pub const TEXTURED: Example = (
    &[
        ("MountainInselberg", 0., 0.),
        ("NoiseRidged", 0., 280.),
        ("Blend", 220., 90.),
        ("HydraulicParticle", 440., 60.),
        ("HydraulicStreamLog", 660., 80.),
        ("ColorizeGradient", 880., -90.),
        ("FloodingUniformLevel", 880., 210.),
        ("Preview", 1100., 40.),
    ],
    &[
        (0, "out", 2, "input 1"),
        (1, "output", 2, "input 2"),
        (2, "output", 3, "input"),
        (3, "output", 4, "input"),
        (4, "output", 5, "level"),
        (4, "output", 6, "input"),
        (4, "output", 7, "elevation"),
        (5, "texture", 7, "texture"),
        (6, "water_depth", 7, "water_depth"),
    ],
    &[
        (2, "Method", 6.),
        (1, "Spatial Frequency", 3.),
        (6, "Elevation", 0.12),
    ],
    7,
);
pub const DUNES: Example = (
    &[
        ("NoiseFbm", 0., 0.),
        ("WaveDune", 220., 20.),
        ("Thermal", 440., 20.),
        ("Preview", 660., -20.),
    ],
    &[
        (0, "output", 1, "dr"),
        (1, "output", 2, "input"),
        (2, "output", 3, "elevation"),
    ],
    &[
        (0, "Spatial Frequency", 1.),
        (0, "Octaves", 2.),
        (1, "kw", 9.),
        (2, "Slope", 1.8),
    ],
    2,
);

impl Document {
    pub fn new() -> Self {
        let scope = Scope::new();
        let document = scope.run(|| Self {
            scope,
            graph: signal(Rc::new(
                Graph::new(vec![], vec![]).expect("an empty graph is valid"),
            )),
            selection: signal(Selection::new()),
            camera: signal(None),
            history: signal(History::default()),
            settings: signal(HashMap::new()),
            straight: signal(false),
            view: signal(None),
            resolution: signal(1),
            pinned: signal(None),
            shown: signal(None),
            held: signal(None),
            edited: signal(None),
            layers: std::array::from_fn(|_| signal(NOTHING)),
            visible: std::array::from_fn(|_| signal(true)),
            results: signal(Results::new()),
            round: signal(0),
            status: signal(String::new()),
            progress: signal(0.),
        });
        document.load(&EROSION);
        // Where the reference capture has its canvas.
        document
            .camera
            .set(Some(Camera::new(Point::new(284.2, 136.8), 1.17)));
        scope.run(|| {
            effect(move || {
                let selected = document.selected();
                for (node, fixed) in [
                    (document.shown, document.pinned),
                    (document.edited, document.held),
                ] {
                    let target = fixed.get().or(selected);
                    let graph = document.graph.get();
                    if let Some(id) = target.filter(|&id| graph.node(id).is_some()) {
                        node.set_if_changed(Some(id));
                    } else if node
                        .get_untracked()
                        .is_some_and(|id| graph.node(id).is_none())
                    {
                        node.set(None);
                    }
                }
            });
            effect(move || {
                if let Some(id) = document.shown.get() {
                    document.choose_layers(id);
                }
            })
        });
        document
    }

    fn selected(self) -> Option<u64> {
        let graph = self.graph.get();
        self.selection
            .get()
            .iter()
            .copied()
            .find(|&id| graph.node(id).is_some())
    }

    pub fn load(self, example: &Example) {
        let (cards, wires, values, selected) = example;
        let find = |name| library::find(name).expect("examples use known nodes");
        let nodes: Vec<Node> = cards
            .iter()
            .enumerate()
            .map(|(i, &(name, x, y))| make_node(i as u64, find(name), Point::new(x, y)))
            .collect();
        let links = wires
            .iter()
            .map(|&(from, output, to, input)| {
                let port = |ports: &[Port], name: &str| {
                    ports
                        .iter()
                        .position(|p| p.label == name)
                        .expect("examples use known ports")
                };
                Link {
                    from: Socket {
                        node: from as u64,
                        port: port(&nodes[from].outputs, output),
                    },
                    to: Socket {
                        node: to as u64,
                        port: port(&nodes[to].inputs, input),
                    },
                }
            })
            .collect();
        let graph = Graph::new(nodes, links).expect("examples are valid");
        self.open(graph, Selection::from([*selected]));
        for &(node, name, value) in *values {
            let settings = self.settings(node as u64).expect("just added");
            let name = settings
                .items
                .iter()
                .find(|i| i.1.starts_with(name))
                .map(|i| i.2);
            match name {
                Some(Control::Number(s)) => s.set(value),
                Some(Control::Choice(s)) => s.set(value as usize),
                _ => {}
            }
        }
    }
    fn open(self, graph: Graph, selected: Selection) {
        self.settings.update(HashMap::clear);
        self.add_settings(graph.nodes());
        self.history.set(History::default());
        for s in [self.pinned, self.held, self.shown, self.edited] {
            s.set(None);
        }
        self.camera.set(None);
        self.graph.set(Rc::new(graph));
        self.selection.set(selected);
    }
    pub fn clear(self) {
        if let Ok(graph) = Graph::new(vec![], vec![]) {
            self.open(graph, Selection::new());
        }
    }

    pub fn settings(self, id: u64) -> Option<Rc<Settings>> {
        self.settings.with(|s| s.get(&id).cloned())
    }
    fn add_settings(self, nodes: &[Node]) {
        self.settings.update(|all| {
            for node in nodes {
                if let Some(spec) = library::find(&node.title) {
                    all.entry(node.id)
                        .or_insert_with(|| Rc::new(self.scope.run(|| Settings::new(spec))));
                }
            }
        });
    }

    /// Everything the computation depends on.
    pub fn job(self) -> Job {
        let graph = self.graph.get();
        let steps = order(&graph)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|id| {
                let node = graph.node(id)?;
                let settings = self.settings(id)?;
                Some(Step {
                    id,
                    spec: settings.spec,
                    settings: settings
                        .items
                        .iter()
                        .filter_map(|(_, name, c)| Some((*name, c.setting()?)))
                        .collect(),
                    inputs: (0..node.inputs.len())
                        .map(|port| {
                            graph
                                .links()
                                .iter()
                                .find(|l| l.to == Socket { node: id, port })
                                .map(|l| (l.from.node, l.from.port))
                        })
                        .collect(),
                })
            })
            .collect();
        Job {
            steps,
            resolution: RESOLUTIONS[self.resolution.get()].1,
            round: self.round.get(),
        }
    }

    /// Ports of the node in the viewer that `layer` can show: whether each is an input,
    /// its index and its name.
    pub fn ports(self, layer: usize) -> Vec<(bool, usize, String)> {
        let graph = self.graph.get();
        let Some(node) = self.shown.get().and_then(|id| graph.node(id)) else {
            return Vec::new();
        };
        let fits = |input: bool, ports: &[Port]| {
            ports
                .iter()
                .enumerate()
                .filter(|(_, p)| LAYERS[layer].1.contains(&p.kind.as_str()))
                .map(|(i, p)| (input, i, p.label.clone()))
                .collect::<Vec<_>>()
        };
        let mut ports = fits(false, &node.outputs);
        ports.extend(fits(true, &node.inputs));
        ports
    }
    fn choose_layers(self, _: u64) {
        for (layer, choice) in self.layers.iter().enumerate() {
            let ports = astra::reactive::untrack(|| self.ports(layer));
            let find = |name: &str| ports.iter().position(|p| p.2 == name);
            let found = match LAYERS[layer].0 {
                "color" => find("texture").or_else(|| find("mask")),
                "elevation" => find("elevation").or_else(|| find("output")).or_else(|| {
                    // A node that only makes a texture still shows what it lies on.
                    find("level").or((!ports.is_empty()).then_some(0))
                }),
                "normal_map" => find("normal map"),
                "path" => find("path"),
                "points" => find("cloud"),
                _ => find("water_depth"),
            };
            choice.set_if_changed(found.unwrap_or(NOTHING));
        }
    }
    /// What a layer of the viewer shows.
    pub fn layer(self, layer: usize) -> Option<Value> {
        if !self.visible[layer].get() {
            return None;
        }
        let (input, port, _) = self
            .ports(layer)
            .into_iter()
            .nth(self.layers[layer].get())?;
        let id = self.shown.get()?;
        self.results.with(|results| {
            let computed = results.get(&id)?;
            let side = if input {
                &computed.inputs
            } else {
                &computed.outputs
            };
            side.get(port)?.clone()
        })
    }

    pub fn can_undo(self) -> bool {
        self.history.with(|h| !h.past.is_empty())
    }
    pub fn can_redo(self) -> bool {
        self.history.with(|h| !h.future.is_empty())
    }

    fn place(rect: Rect, nodes: &[Node], comments: &[Comment]) -> Rect {
        let mut spot = rect;
        // Below whatever is in the way.
        while let Some(y) = nodes
            .iter()
            .map(|n| n.rect)
            .chain(comments.iter().map(|c| c.rect))
            .filter(|r| r.inflate(12., 24.).overlaps(spot))
            .map(|r| r.max.y + 32.)
            .max_by(f32::total_cmp)
            .filter(|&y| y > spot.y())
        {
            spot = Rect::from_xywh(rect.x(), y, rect.width(), rect.height());
        }
        spot
    }

    /// Adds a node at a point of the scene.
    pub fn add(self, spec: usize, at: Point) {
        self.apply(Edit::Add(spec, at));
    }

    pub fn apply(self, edit: Edit) {
        let current = Revision {
            graph: self.graph.get_untracked(),
            selected: self.selection.get_untracked(),
        };
        if matches!(edit, Edit::Undo | Edit::Redo) {
            let mut next = None;
            self.history.update(|h| {
                if edit == Edit::Undo {
                    next = h.past.pop_back();
                    if next.is_some() {
                        h.future.push(current);
                    }
                } else {
                    next = h.future.pop();
                    if next.is_some() {
                        h.past.push_back(current);
                    }
                }
            });
            if let Some(revision) = next {
                self.graph.set(revision.graph);
                self.selection.set_if_changed(revision.selected);
            }
            return;
        }
        let mut nodes = current.graph.nodes().to_vec();
        let mut links = current.graph.links().to_vec();
        let mut comments = current.graph.comments().to_vec();
        let mut groups = current.graph.groups().to_vec();
        let mut selected = current.selected.clone();
        // Settings outlive deleted nodes for undo, so their ids are not reused either.
        let id = self.settings.with(|s| {
            s.keys()
                .copied()
                .chain(comments.iter().map(|c| c.id))
                .max()
                .map_or(0, |id| id + 1)
        });
        match edit {
            Edit::Move(ids, delta) => {
                for rect in nodes
                    .iter_mut()
                    .map(|n| (n.id, &mut n.rect))
                    .chain(comments.iter_mut().map(|c| (c.id, &mut c.rect)))
                    .filter(|(id, _)| ids.contains(id))
                    .map(|(_, rect)| rect)
                {
                    *rect = rect.translate(delta);
                }
            }
            Edit::Connect(link) => {
                if !current.graph.compatible(link) || links.contains(&link) {
                    return;
                }
                links.retain(|l| l.to != link.to);
                links.push(link);
            }
            Edit::Disconnect(link) => links.retain(|l| *l != link),
            Edit::Delete(ids) => {
                nodes.retain(|n| !ids.contains(&n.id));
                comments.retain(|c| !ids.contains(&c.id));
                groups.retain_mut(|g| {
                    g.members.retain(|id| !ids.contains(id));
                    g.members.len() >= 2
                });
                links.retain(|l| !ids.contains(&l.from.node) && !ids.contains(&l.to.node));
                selected.retain(|id| !ids.contains(id));
            }
            Edit::Duplicate(_) | Edit::Paste(..) => {
                let (fragment, delta) = match edit {
                    Edit::Duplicate(ids) => (current.graph.fragment(&ids), Vec2::new(30., 30.)),
                    Edit::Paste(mut fragment, at) => {
                        for n in &mut fragment.nodes {
                            let Some(spec) = library::find(&n.title) else {
                                return;
                            };
                            *n = make_node(n.id, spec, n.rect.min);
                        }
                        let Some(bounds) = fragment.bounds() else {
                            return;
                        };
                        let target = bounds.translate(at - bounds.center());
                        let spot = Self::place(target, &nodes, &comments);
                        (fragment, spot.min - bounds.min)
                    }
                    _ => unreachable!(),
                };
                let sources: Vec<u64> = fragment.nodes.iter().map(|n| n.id).collect();
                let Some(copy) = fragment.placed(id, delta) else {
                    return;
                };
                self.add_settings(&copy.nodes);
                for (source, node) in sources.into_iter().zip(&copy.nodes) {
                    if let (Some(from), Some(to)) = (self.settings(source), self.settings(node.id))
                        && from.spec == to.spec
                    {
                        to.restore(&from.values());
                    }
                }
                selected = copy
                    .nodes
                    .iter()
                    .map(|n| n.id)
                    .chain(copy.comments.iter().map(|c| c.id))
                    .collect();
                nodes.extend(copy.nodes);
                comments.extend(copy.comments);
                groups.extend(copy.groups);
                links.extend(copy.links);
            }
            Edit::Group(mut members, title) => {
                members.retain(|&id| current.graph.node(id).is_some());
                if members.len() < 2 {
                    return;
                }
                groups.retain(|g| g.members.is_disjoint(&members));
                groups.push(Group { title, members });
            }
            Edit::Ungroup(ids) => groups.retain(|g| g.members.is_disjoint(&ids)),
            Edit::Comment(at, text) => {
                let rect = Rect::from_xywh(at.x - 92., at.y - 35., 184., 70.);
                let rect = Self::place(rect, &nodes, &comments);
                comments.push(Comment { id, text, rect });
                selected = Selection::from([id]);
            }
            Edit::SetComment(id, text) => {
                if let Some(note) = comments.iter_mut().find(|c| c.id == id) {
                    note.text = text;
                }
            }
            Edit::Add(kind, at) | Edit::AddConnected { kind, at, .. } if kind < specs().len() => {
                if let Edit::AddConnected {
                    socket,
                    input,
                    port,
                    ..
                } = edit
                {
                    let new = Socket { node: id, port };
                    let (from, to) = if input { (new, socket) } else { (socket, new) };
                    links.retain(|l| l.to != to);
                    links.push(Link { from, to });
                }
                let mut node = make_node(id, kind, Point::ZERO);
                let rect = node.rect.translate(at - node.rect.center());
                node.rect = Self::place(rect, &nodes, &comments);
                self.add_settings(std::slice::from_ref(&node));
                nodes.push(node);
                selected = Selection::from([id]);
            }
            _ => return,
        }
        let Ok(graph) = Graph::annotated(nodes, links, groups, comments) else {
            return;
        };
        if graph.fragment(&everything(&graph))
            == current.graph.fragment(&everything(&current.graph))
        {
            return;
        }
        if order(&graph).is_none() {
            self.status.set("A connection cannot form a loop".into());
            return;
        }
        self.history.update(|h| {
            h.future.clear();
            if h.past.len() >= 100 {
                h.past.pop_front();
            }
            h.past.push_back(current);
        });
        self.graph.set(Rc::new(graph));
        self.selection.set_if_changed(selected);
    }

    pub fn select_all(self) {
        self.selection.set(everything(&self.graph.get_untracked()));
    }

    /// The graph and its settings as text.
    pub fn to_text(self) -> Option<String> {
        let graph = self.graph.get_untracked();
        let mut out = graph.fragment(&everything(&graph)).clipboard_text()?;
        for node in graph.nodes() {
            if let Some(settings) = self.settings(node.id) {
                out += &format!("\n[{}]\n{}", node.id, settings.to_text());
            }
        }
        Some(out)
    }
    /// Opens what [`to_text`](Self::to_text) wrote.
    pub fn read_text(self, text: &str) -> Result<(), &'static str> {
        const FOREIGN: &str = "This is not an Astra terrain project.";
        let mut parts = text.split("\n[");
        let fragment = parts
            .next()
            .and_then(Fragment::from_clipboard)
            .ok_or(FOREIGN)?;
        let nodes: Option<Vec<Node>> = fragment
            .nodes
            .iter()
            .map(|n| Some(make_node(n.id, library::find(&n.title)?, n.rect.min)))
            .collect();
        let nodes = nodes.ok_or("The project uses a node this version does not have.")?;
        let graph = Graph::annotated(nodes, fragment.links, fragment.groups, fragment.comments)
            .ok()
            .filter(|g| order(g).is_some())
            .ok_or(FOREIGN)?;
        let first = graph.nodes().last().map(|n| n.id);
        self.open(graph, first.into_iter().collect());
        for part in parts {
            if let Some((id, lines)) = part.split_once("]\n")
                && let Some(settings) = id.parse().ok().and_then(|id| self.settings(id))
            {
                settings.read_text(lines);
            }
        }
        Ok(())
    }
}

fn everything(graph: &Graph) -> Selection {
    graph
        .nodes()
        .iter()
        .map(|n| n.id)
        .chain(graph.comments().iter().map(|c| c.id))
        .collect()
}

/// Nodes after everything they depend on, or `None` if there is a loop.
fn order(graph: &Graph) -> Option<Vec<u64>> {
    fn visit(
        id: u64,
        sources: &HashMap<u64, Vec<u64>>,
        open: &mut HashSet<u64>,
        done: &mut Vec<u64>,
        seen: &mut HashSet<u64>,
    ) -> bool {
        if seen.contains(&id) {
            return true;
        }
        if !open.insert(id) {
            return false;
        }
        for &source in sources.get(&id).into_iter().flatten() {
            if !visit(source, sources, open, done, seen) {
                return false;
            }
        }
        seen.insert(id);
        done.push(id);
        true
    }
    let mut sources: HashMap<u64, Vec<u64>> = HashMap::new();
    for link in graph.links() {
        sources
            .entry(link.to.node)
            .or_default()
            .push(link.from.node);
    }
    let (mut open, mut done, mut seen) = (HashSet::new(), Vec::new(), HashSet::new());
    graph
        .nodes()
        .iter()
        .all(|n| visit(n.id, &sources, &mut open, &mut done, &mut seen))
        .then_some(done)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn contents(document: Document) -> Fragment {
        let graph = document.graph.get();
        graph.fragment(&everything(&graph))
    }

    #[test]
    fn a_project_survives_saving_and_opening() {
        let document = Document::new();
        document.load(&TEXTURED);
        let level = |d: Document| match d.settings(6).unwrap().get("Elevation") {
            Some(Control::Number(s)) => s,
            _ => panic!("no level"),
        };
        level(document).set(0.42);
        let text = document.to_text().unwrap();
        let opened = Document::new();
        opened.read_text(&text).unwrap();
        assert_eq!(level(opened).get(), 0.42);
        assert_eq!(contents(opened), contents(document));
        assert_eq!(opened.job(), document.job());
        assert!(opened.read_text("hello").is_err());
    }

    #[test]
    fn every_example_opens_and_computes() {
        for example in [&EROSION, &TEXTURED, &DUNES] {
            let document = Document::new();
            document.load(example);
            let job = document.job();
            assert_eq!(job.steps.len(), document.graph.get().nodes().len());
            assert!(document.shown.get().is_some());
            for setting in example.2 {
                let settings = document.settings(setting.0 as u64).unwrap();
                assert!(settings.items.iter().any(|i| i.1.starts_with(setting.1)));
            }
        }
    }

    #[test]
    fn edits_undo_and_loops_are_refused() {
        let document = Document::new();
        let before = contents(document);
        document.apply(Edit::Duplicate(Selection::from([1])));
        assert_eq!(document.graph.get().nodes().len(), 3);
        document.apply(Edit::Connect(Link {
            from: Socket { node: 1, port: 0 },
            to: Socket { node: 0, port: 0 },
        }));
        assert_eq!(document.graph.get().links().len(), 1, "a loop");
        document.apply(Edit::Undo);
        assert_eq!(contents(document), before);
        document.apply(Edit::Redo);
        assert_eq!(document.graph.get().nodes().len(), 3);
    }

    #[test]
    fn revert_swaps_with_the_backup() {
        let document = Document::new();
        let settings = document.settings(1).unwrap();
        let Some(Control::Number(rate)) = settings.get("Erosion Rate") else {
            panic!("no rate");
        };
        rate.set(0.1);
        settings.back_up();
        rate.set(0.2);
        settings.revert();
        assert_eq!(rate.get(), 0.1);
        settings.revert();
        assert_eq!(rate.get(), 0.2);
        settings.reset();
        assert_eq!(rate.get(), 0.05);
    }
}
