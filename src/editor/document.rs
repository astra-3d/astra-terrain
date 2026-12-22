//! The project: the graph, the settings of its nodes, its history and what it computed.
use super::defaults::{self, CANVAS};
use super::eval::{Job, Results, Step};
use super::field::{Field, Value};
use super::library::{self, Kind, specs};
use super::nodes::Setting;
use super::units::World;
use astra::canvas::{Camera, Selection};
use astra::nodegraph::{Comment, Edit, Fragment, Graph, Group, Link, Node, Port, Route, Socket};
use astra::reactive::{Scope, Signal, batch, effect, signal, untrack};
use astra::style::{GraphStyle, SplitCards, Styles, Theme};
use astra::widgets::{Curve, GRADIENT_PRESETS, Gradient};
use astra::{Color, Point, Rect, Size, Vec2};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// A painted heightmap as its editor has it, row by row from the top.
pub type Strokes = [[f32; CANVAS]; CANVAS];

/// The value of a setting, bound to the widget that edits it. Editors count y upwards;
/// [`Setting`] counts it down, like the rows of a heightmap.
#[derive(Clone, Copy)]
pub enum Control {
    Number(Signal<f64>),
    Flag(Signal<bool>),
    Choice(Signal<usize>),
    Range(Signal<(f64, f64)>),
    Text(Signal<String>),
    File(Signal<PathBuf>),
    Place(Signal<Point>),
    Points(Signal<Vec<Point>>),
    Canvas(Signal<Strokes>),
    Gradient(Signal<Gradient>),
    Color(Signal<Color>),
    Curve(Signal<Curve>),
}
impl Control {
    fn new(node: &str, kind: Kind, name: &str) -> Self {
        let control = match kind {
            Kind::Float | Kind::Integer | Kind::Seed | Kind::Frequency => {
                Control::Number(signal(0.))
            }
            Kind::Flag => Control::Flag(signal(false)),
            Kind::Choice => Control::Choice(signal(0)),
            Kind::Range => Control::Range(signal((0., 1.))),
            Kind::Text => Control::Text(signal(String::new())),
            Kind::File => Control::File(signal(PathBuf::new())),
            Kind::Vector => Control::Place(signal(Point::ZERO)),
            Kind::Points => Control::Points(signal(Vec::new())),
            Kind::Canvas => Control::Canvas(signal([[0.; CANVAS]; CANVAS])),
            Kind::Gradient => Control::Gradient(signal(GRADIENT_PRESETS[0].gradient())),
            Kind::Color => Control::Color(signal(Color::WHITE)),
            Kind::Curve => {
                let line = [Point::new(0., 0.), Point::new(1., 1.)];
                Control::Curve(signal(Curve::new(line).expect("both ends are there")))
            }
        };
        control.set(defaults::setting(node, kind, name));
        control
    }
    pub fn setting(self) -> Setting {
        match self {
            Control::Number(s) => Setting::Number(s.get()),
            Control::Flag(s) => Setting::Flag(s.get()),
            Control::Choice(s) => Setting::Choice(s.get()),
            Control::Range(s) => {
                let (lo, hi) = s.get();
                Setting::Range(lo, hi)
            }
            Control::Text(s) => Setting::Text(s.get()),
            Control::File(s) => Setting::Text(s.with(|p| p.display().to_string())),
            Control::Place(s) => {
                let p = s.get();
                Setting::Place([p.x, 1. - p.y])
            }
            Control::Points(s) => {
                Setting::Points(s.with(|all| all.iter().map(|p| [p.x, 1. - p.y, 1.]).collect()))
            }
            Control::Canvas(s) => Setting::Canvas(Arc::new(Field {
                n: CANVAS,
                data: s.with(|rows| rows.as_flattened().to_vec()),
            })),
            Control::Gradient(s) => Setting::Gradient(s.with(|g| {
                (g.stops().iter())
                    .map(|&(t, c)| (t, [c.r, c.g, c.b, c.a]))
                    .collect()
            })),
            Control::Color(s) => {
                let c = s.get();
                Setting::Color([c.r, c.g, c.b, c.a])
            }
            Control::Curve(s) => {
                Setting::Curve(s.with(|c| (0..=64).map(|i| c.sample(i as f32 / 64.)).collect()))
            }
        }
    }
    fn set(self, setting: Setting) {
        match (self, setting) {
            (Control::Number(s), Setting::Number(v)) => s.set_if_changed(v),
            (Control::Flag(s), Setting::Flag(v)) => s.set_if_changed(v),
            (Control::Choice(s), Setting::Choice(v)) => s.set_if_changed(v),
            (Control::Range(s), Setting::Range(a, b)) => s.set_if_changed((a, b)),
            (Control::Text(s), Setting::Text(v)) => s.set_if_changed(v),
            (Control::File(s), Setting::Text(v)) => s.set_if_changed(v.into()),
            (Control::Place(s), Setting::Place([x, y])) => {
                s.set_if_changed(Point::new(x, 1. - y));
            }
            (Control::Points(s), Setting::Points(v)) => {
                s.set_if_changed(v.iter().map(|p| Point::new(p[0], 1. - p[1])).collect());
            }
            (Control::Canvas(s), Setting::Canvas(v)) => {
                let mut rows = [[0.; CANVAS]; CANVAS];
                for (to, from) in rows.as_flattened_mut().iter_mut().zip(&v.data) {
                    *to = *from;
                }
                s.set_if_changed(rows);
            }
            (Control::Gradient(s), Setting::Gradient(v)) => {
                let stops: Vec<_> = (v.iter())
                    .map(|&(t, [r, g, b, a])| (t, Color::rgba(r, g, b, a)))
                    .collect();
                if let Some(gradient) = Gradient::new(stops) {
                    s.set_if_changed(gradient);
                }
            }
            (Control::Color(s), Setting::Color([r, g, b, a])) => {
                s.set_if_changed(Color::rgba(r, g, b, a));
            }
            (Control::Curve(s), Setting::Curve(v)) => {
                let last = (v.len().max(2) - 1) as f32;
                let points: Vec<_> = (v.iter().enumerate())
                    .map(|(i, &y)| Point::new(i as f32 / last, y))
                    .collect();
                if let Some(curve) = Curve::new(points) {
                    s.set_if_changed(curve);
                }
            }
            _ => {}
        }
    }
    /// One line of text. A curve is written as its points, which [`setting`](Self::setting)
    /// does not keep.
    fn to_text(self) -> String {
        let join = |values: &mut dyn Iterator<Item = f32>| {
            values.map(|v| v.to_string()).collect::<Vec<_>>().join(" ")
        };
        match (self, self.setting()) {
            (Control::Curve(s), _) => s.with(|c| {
                let points = join(&mut c.points().iter().flat_map(|p| [p.x, p.y]));
                format!("{} {points}", u8::from(c.is_smooth()))
            }),
            (_, Setting::Number(v)) => v.to_string(),
            (_, Setting::Flag(v)) => v.to_string(),
            (_, Setting::Choice(v)) => v.to_string(),
            (_, Setting::Range(a, b)) => format!("{a} {b}"),
            (_, Setting::Text(v)) => v.replace(['\n', '\r'], " "),
            (_, Setting::Place(p)) => join(&mut p.into_iter()),
            (_, Setting::Color(c)) => join(&mut c.into_iter()),
            (_, Setting::Points(v)) => join(&mut v.iter().flat_map(|p| [p[0], p[1]])),
            (_, Setting::Gradient(v)) => join(
                &mut v
                    .iter()
                    .flat_map(|(t, c)| [*t].into_iter().chain(c.iter().copied())),
            ),
            (_, Setting::Canvas(v)) => join(&mut v.data.iter().copied()),
            (_, Setting::Curve(_)) => unreachable!("only a curve has one"),
        }
    }
    /// Reads what [`to_text`](Self::to_text) wrote. Anything else leaves it as it is.
    fn read_text(self, text: &str) {
        let numbers: Option<Vec<f64>> = text
            .split_whitespace()
            .map(|v| v.parse().ok().filter(|v: &f64| v.is_finite()))
            .collect();
        let numbers = numbers.unwrap_or_default();
        let small: Vec<f32> = numbers.iter().map(|&v| v as f32).collect();
        let setting = match (self, &small[..]) {
            (Control::Number(_), [_]) => Setting::Number(numbers[0]),
            (Control::Flag(_), _) => match text.trim().parse() {
                Ok(v) => Setting::Flag(v),
                Err(_) => return,
            },
            (Control::Choice(_), [_]) => Setting::Choice(numbers[0].max(0.) as usize),
            (Control::Range(_), [_, _]) => Setting::Range(numbers[0], numbers[1]),
            (Control::Text(_) | Control::File(_), _) => Setting::Text(text.to_owned()),
            (Control::Place(_), &[x, y]) => Setting::Place([x, y]),
            (Control::Color(_), &[r, g, b, a]) => Setting::Color([r, g, b, a]),
            (Control::Points(_), v) => Setting::Points(
                v.as_chunks::<2>()
                    .0
                    .iter()
                    .map(|p| [p[0], p[1], 1.])
                    .collect(),
            ),
            (Control::Gradient(_), v) => Setting::Gradient(
                v.as_chunks::<5>()
                    .0
                    .iter()
                    .map(|c| (c[0], [c[1], c[2], c[3], c[4]]))
                    .collect(),
            ),
            (Control::Canvas(_), v) if v.len() == CANVAS * CANVAS => {
                Setting::Canvas(Arc::new(Field {
                    n: CANVAS,
                    data: small,
                }))
            }
            (Control::Curve(s), [smooth, points @ ..]) => {
                let points: Vec<_> = (points.as_chunks::<2>().0.iter())
                    .map(|p| Point::new(p[0], p[1]))
                    .collect();
                if let Some(curve) = Curve::new(points) {
                    s.set_if_changed(curve.smooth(*smooth > 0.));
                }
                return;
            }
            _ => return,
        };
        self.set(setting);
    }
}

/// The settings of one node.
pub struct Settings {
    pub spec: usize,
    pub items: Vec<(Kind, &'static str, Control)>,
    backup: RefCell<Vec<String>>,
    defaults: Vec<String>,
}
impl Settings {
    pub fn new(spec: usize) -> Self {
        let items: Vec<_> = specs()[spec]
            .settings
            .iter()
            .map(|&(kind, name)| (kind, name, Control::new(specs()[spec].name, kind, name)))
            .collect();
        let mut settings = Self {
            spec,
            items,
            backup: RefCell::default(),
            defaults: Vec::new(),
        };
        settings.back_up();
        settings.defaults = settings.values();
        settings
    }
    pub fn get(&self, name: &str) -> Option<Control> {
        self.items.iter().find(|i| i.1 == name).map(|i| i.2)
    }
    /// The values as text, which keeps everything an editor shows.
    fn values(&self) -> Vec<String> {
        self.items
            .iter()
            .map(|(_, _, c)| untrack(|| c.to_text()))
            .collect()
    }
    fn restore(&self, values: &[String]) {
        for ((_, _, control), value) in self.items.iter().zip(values) {
            control.read_text(value);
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
        self.restore(&self.defaults);
    }
    fn index(&self, name: &str) -> Option<usize> {
        self.items.iter().position(|i| i.1 == name)
    }
    /// Whether a setting differs from its default.
    pub fn changed(&self, name: &str) -> bool {
        self.index(name)
            .is_some_and(|i| self.items[i].2.to_text() != self.defaults[i])
    }
    pub fn reset_one(&self, name: &str) {
        if let Some(i) = self.index(name) {
            self.items[i].2.read_text(&self.defaults[i]);
        }
    }
    /// One `name = value` line per setting.
    pub fn to_text(&self) -> String {
        (self.items.iter().zip(self.values()))
            .map(|((_, name, _), value)| format!("{name} = {value}\n"))
            .collect()
    }
    /// Reads what [`to_text`](Self::to_text) wrote, skipping what it does not know.
    pub fn read_text(&self, text: &str) {
        for (name, value) in text.lines().filter_map(|l| l.split_once(" = ")) {
            if let Some(control) = self.get(name) {
                control.read_text(value);
            }
        }
    }
}

pub const RESOLUTIONS: [(&str, usize); 4] =
    [("512", 512), ("1k", 1024), ("2k", 2048), ("4k", 4096)];

/// The choice of a layer that shows none of its ports.
const NOTHING: usize = usize::MAX;

/// The ports that carry what was built, which the viewer shows beside the points.
pub const BUILT: [&str; 2] = ["bridges", "houses"];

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
    values: Values,
    /// The world, if this step changed it. All graphs share it, so other steps leave it.
    world: Option<World>,
}
/// The settings of every node as text. Nodes that did not change share theirs.
type Values = Rc<HashMap<u64, Rc<Vec<String>>>>;
/// What the history knows of the settings.
#[derive(Clone, Default)]
struct Known {
    values: Values,
    world: Option<World>,
    /// The setting that changed last, and when.
    last: Option<((u64, usize), Instant)>,
}
/// Changes of one setting that follow each other faster than this undo as one.
const GESTURE: Duration = Duration::from_millis(700);
#[derive(Clone, Default)]
struct History {
    past: VecDeque<Revision>,
    future: Vec<Revision>,
}

/// A graph of the project. The parts of the open one are kept in [`Document`] instead.
/// Nodes have different numbers in all graphs of a project.
#[derive(Clone)]
struct Sheet {
    name: String,
    graph: Rc<Graph>,
    selection: Selection,
    camera: Option<Camera>,
    history: History,
}
impl Sheet {
    fn new(name: impl Into<String>, graph: Graph, selection: Selection) -> Self {
        Self {
            name: name.into(),
            graph: Rc::new(graph),
            selection,
            camera: None,
            history: History::default(),
        }
    }
}
fn empty() -> Graph {
    Graph::new(vec![], vec![]).expect("an empty graph is valid")
}
/// The name of the first graph.
const MAIN: &str = "Main Terrain";
/// The name of a project that was never saved.
const UNTITLED: &str = "Untitled";

#[derive(Clone, Copy)]
pub struct Document {
    scope: Scope,
    /// Its file name without the ending, and the file.
    pub project: Signal<String>,
    pub file: Signal<Option<PathBuf>>,
    sheets: Signal<Vec<Sheet>>,
    /// Which graph is open.
    pub sheet: Signal<usize>,
    pub graph: Signal<Rc<Graph>>,
    pub selection: Signal<Selection>,
    pub camera: Signal<Option<Camera>>,
    history: Signal<History>,
    known: Signal<Known>,
    settings: Signal<HashMap<u64, Rc<Settings>>>,
    pub straight: Signal<bool>,
    /// Where the canvas is and what it shows.
    pub view: Signal<Option<(Rect, Camera)>>,
    /// Index into [`RESOLUTIONS`].
    pub resolution: Signal<usize>,
    /// Edge of the map in kilometres, and metres from height 0 to 1: a [`World`].
    pub size: Signal<f64>,
    pub peak: Signal<f64>,
    /// The relief at which limits on slopes hold: see [`World::slopes`].
    slopes: Signal<Option<f64>>,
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
    /// Counts requests to write the files of all export nodes.
    pub export: Signal<u64>,
    /// Shown in the status bar.
    pub status: Signal<String>,
    /// The status, if it tells of something that went wrong.
    pub trouble: Signal<String>,
    /// How much of the graph is computed, from 0 to 1.
    pub progress: Signal<f32>,
    /// The node that is being computed.
    pub busy: Signal<Option<u64>>,
}

/// Sizes of cards, which are part of the graph and not of the theme.
fn cards() -> SplitCards {
    thread_local! {
        static CARDS: SplitCards = GraphStyle::resolve(&Styles::new(Theme::editor_dark()))
            .split
            .expect("the editor look has them");
    }
    CARDS.with(Clone::clone)
}
/// Whether cards of a category show what their node made.
pub fn pictured(category: &str) -> bool {
    !matches!(
        category.split('/').next(),
        Some("Operator" | "Math" | "Converter" | "Routing")
    )
}

/// The size of a card with or without its picture.
fn card(spec: usize, picture: bool) -> Size {
    let s = &specs()[spec];
    let names = |list: &[(&'static str, &'static str)]| -> Vec<_> {
        list.iter().map(|&(_, n)| n).collect()
    };
    cards().size(s.name.len(), &names(&s.inputs), &names(&s.outputs), picture)
}
/// Gives a card its picture or takes it away.
fn fold(node: &mut Node, spec: usize, folded: bool) {
    let size = card(spec, !folded);
    node.folded = folded;
    node.rect = Rect::from_xywh(node.rect.x(), node.rect.y(), size.width, size.height);
}

fn make_node(id: u64, spec: usize, at: Point) -> Node {
    let s = &specs()[spec];
    let ports = |list: &[(&str, &str)]| {
        list.iter()
            .map(|&(t, n)| Port::named(t, n))
            .collect::<Vec<_>>()
    };
    let size = card(spec, pictured(s.category));
    Node {
        id,
        title: s.name.into(),
        category: s.category.into(),
        rect: Rect::from_xywh(at.x, at.y, size.width, size.height),
        inputs: ports(&s.inputs),
        outputs: ports(&s.outputs),
        folded: !pictured(s.category),
    }
}

/// A project to start from.
pub struct Example {
    pub name: &'static str,
    pub about: &'static str,
    /// The nodes that matter in it.
    pub keys: [&'static str; 2],
    nodes: &'static [(&'static str, f32, f32)],
    /// By the names of ports.
    links: &'static [(usize, &'static str, usize, &'static str)],
    /// Points on the way of links, by the number of the link.
    routes: &'static [(usize, &'static [(f32, f32)])],
    values: &'static [(usize, &'static str, f64)],
    groups: &'static [(&'static str, &'static [u64])],
    selected: u64,
    /// The node the viewer stays with.
    shown: u64,
    /// Its size in kilometres and its height in metres.
    world: (f64, f64),
}
const EROSION: Example = Example {
    name: "Hydraulic erosion",
    about: "Rain carves valleys into rough hills and leaves sediment at their feet.",
    keys: ["HydraulicParticle", "HydraulicStreamLog"],
    nodes: &[
        ("NoiseFbm", 16., 144.),
        ("HydraulicParticle", 256., 144.),
        ("HydraulicStreamLog", 496., 144.),
        ("Preview", 752., 144.),
    ],
    links: &[
        (0, "output", 1, "input"),
        (1, "output", 2, "input"),
        (2, "output", 3, "elevation"),
    ],
    routes: &[],
    values: &[(0, "Seed", 2.0)],
    groups: &[("Hydraulic erosion", &[1, 2])],
    selected: 1,
    shown: 3,
    world: (4., 900.),
};
const TEXTURED: Example = Example {
    name: "Textured mountain with a lake",
    about: "Height decides the colour of a mountain, and a lake fills the ground around it.",
    keys: ["ColorizeGradient", "FloodingUniformLevel"],
    nodes: &[
        ("MountainCone", 16., 64.),
        ("NoiseRidged", 16., 240.),
        ("Blend", 240., 176.),
        ("HydraulicParticle", 384., 144.),
        ("HydraulicStreamLog", 624., 144.),
        ("ColorizeGradient", 880., 240.),
        ("FloodingUniformLevel", 880., 64.),
        ("Preview", 1136., 144.),
    ],
    links: &[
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
    routes: &[
        (4, &[(848., 182.)]),
        (5, &[(848., 182.)]),
        (6, &[(848., 182.), (864., 32.), (1104., 32.)]),
    ],
    values: &[
        (2, "Method", 11.0),
        (1, "Spatial Frequency", 3.0),
        (6, "Elevation", 0.12),
    ],
    groups: &[("Base terrain", &[0, 1]), ("Hydraulic erosion", &[3, 4])],
    selected: 3,
    shown: 7,
    world: (4., 900.),
};
const DUNES: Example = Example {
    name: "Dunes",
    about: "Waves of sand follow a slow noise, and steep faces slide until they rest.",
    keys: ["WaveDune", "Thermal"],
    nodes: &[
        ("NoiseFbm", 16., 64.),
        ("WaveDune", 256., 64.),
        ("Thermal", 496., 64.),
        ("Preview", 752., 64.),
    ],
    links: &[
        (0, "output", 1, "dr"),
        (1, "output", 2, "input"),
        (2, "output", 3, "elevation"),
    ],
    routes: &[],
    values: &[
        (0, "Spatial Frequency", 1.0),
        (0, "Octaves", 2.0),
        (1, "kw", 9.0),
        (2, "Slope", 1.8),
    ],
    groups: &[],
    selected: 2,
    shown: 3,
    world: (4., 900.),
};
const RIVER: Example = Example {
    name: "River through the hills",
    about: "A river finds its way down, winds and digs its bed into the hills.",
    keys: ["PathMeanderize", "FlatbedCarve"],
    nodes: &[
        ("NoiseFbm", 16., 64.),
        ("FindCutPath", 256., 240.),
        ("PathMeanderize", 496., 240.),
        ("FlatbedCarve", 752., 64.),
        ("HydraulicStreamLog", 992., 64.),
        ("Preview", 1248., 144.),
    ],
    links: &[
        (0, "output", 1, "input"),
        (1, "path", 2, "input"),
        (0, "output", 3, "input"),
        (2, "output", 3, "path"),
        (3, "output", 4, "input"),
        (4, "output", 5, "elevation"),
        (2, "output", 5, "path"),
    ],
    routes: &[],
    values: &[(0, "Spatial Frequency", 2.0), (0, "Seed", 3.0)],
    groups: &[("River bed", &[1, 2])],
    selected: 3,
    shown: 5,
    world: (4., 900.),
};
const ROCKS: Example = Example {
    name: "Scattered rocks",
    about: "Points spread over the ground, and every one of them gets a rock.",
    keys: ["CloudRandomDistance", "Stamping"],
    nodes: &[
        ("KernelPrim", 16., 64.),
        ("CloudRandomDistance", 16., 240.),
        ("Stamping", 288., 144.),
        ("NoiseFbm", 288., 320.),
        ("Blend", 528., 208.),
        ("Preview", 688., 176.),
    ],
    links: &[
        (0, "kernel", 2, "kernel"),
        (1, "cloud", 2, "cloud"),
        (2, "output", 4, "input 1"),
        (3, "output", 4, "input 2"),
        (4, "output", 5, "elevation"),
        (1, "cloud", 5, "cloud"),
    ],
    routes: &[],
    values: &[(4, "input1_weight", 0.25)],
    groups: &[("Rocks", &[0, 1])],
    selected: 2,
    shown: 5,
    world: (4., 900.),
};
const ISLAND: Example = Example {
    name: "Island",
    about: "A mountain rises from the sea bed and gets its beaches and water.",
    keys: ["Island", "ColorizeGradient"],
    nodes: &[
        ("IslandLandMask", 16., 144.),
        ("Island", 256., 144.),
        ("ColorizeGradient", 512., 64.),
        ("Preview", 768., 144.),
    ],
    links: &[
        (0, "out", 1, "land_mask"),
        (1, "out", 2, "level"),
        (1, "out", 3, "elevation"),
        (1, "water_depth", 3, "water_depth"),
        (2, "texture", 3, "texture"),
    ],
    routes: &[],
    values: &[],
    groups: &[],
    selected: 1,
    shown: 3,
    world: (4., 900.),
};
const WORLD: Example = Example {
    name: "Open world",
    about: "A painted continent with rivers, lakes, towns, roads, bridges, biomes and a forest.",
    keys: ["WorldSketch", "RoadNetwork"],
    nodes: &[
        ("WorldSketch", 16., 64.),
        ("RegionMap", 16., 272.),
        ("NoiseRidged", 16., 480.),
        ("NoiseFbm", 16., 672.),
        ("BasaltField", 272., 480.),
        ("Badlands", 272., 672.),
        ("RegionBlend", 560., 208.),
        ("HydraulicStreamLog", 816., 208.),
        ("FloodingUniformLevel", 816., 432.),
        ("RiverNetwork", 1088., 208.),
        ("PlaceSites", 1344., 432.),
        ("FlattenSite", 1600., 208.),
        ("RoadNetwork", 1840., 208.),
        ("BiomeMap", 2096., 64.),
        ("LayerWeights", 2352., 64.),
        ("MixTexture", 2608., 64.),
        ("Preview", 2864., 208.),
        ("BiomeMask", 2352., 400.),
        ("ScatterObjects", 2608., 432.),
        ("ExportWorld", 2864., 480.),
        ("TownLayout", 1840., 448.),
    ],
    links: &[
        (0, "elevation", 6, "background"),
        (0, "land_mask", 6, "mask"),
        (1, "regions", 6, "regions"),
        (2, "output", 6, "region 1"),
        (3, "output", 6, "region 2"),
        (4, "out", 6, "region 3"),
        (5, "out", 6, "region 4"),
        (6, "output", 7, "input"),
        (7, "output", 8, "input"),
        (7, "output", 9, "elevation"),
        (8, "water_depth", 9, "water_depth"),
        (9, "elevation", 10, "elevation"),
        (9, "water_depth", 10, "water_depth"),
        (9, "elevation", 11, "input"),
        (10, "sites", 11, "sites"),
        (9, "water_depth", 11, "water_depth"),
        (11, "output", 12, "elevation"),
        (10, "sites", 12, "sites"),
        (9, "water_depth", 12, "water_depth"),
        (12, "elevation", 20, "elevation"),
        (10, "sites", 20, "sites"),
        (9, "water_depth", 20, "water_depth"),
        (12, "road_mask", 20, "road_mask"),
        (20, "elevation", 13, "elevation"),
        (9, "water_depth", 13, "water_depth"),
        (20, "elevation", 14, "elevation"),
        (9, "water_depth", 14, "water_depth"),
        (13, "biomes", 14, "biomes"),
        (14, "texture", 15, "texture1"),
        (12, "texture", 15, "texture2"),
        (20, "texture", 15, "texture3"),
        (20, "elevation", 16, "elevation"),
        (9, "water_depth", 16, "water_depth"),
        (15, "texture", 16, "texture"),
        (18, "cloud", 16, "cloud"),
        (13, "biomes", 17, "biomes"),
        (17, "mask", 18, "density"),
        (20, "elevation", 18, "elevation"),
        (9, "water_depth", 18, "water_depth"),
        (20, "built_mask", 18, "mask avoid"),
        (20, "elevation", 19, "elevation"),
        (14, "splatmap", 19, "splatmap"),
        (15, "texture", 19, "texture"),
        (18, "cloud", 19, "objects"),
        (12, "bridges", 16, "bridges"),
        (12, "bridges", 19, "bridges"),
        (20, "houses", 16, "houses"),
        (20, "houses", 19, "houses"),
        (14, "grass", 19, "grass"),
        (14, "rock", 19, "rock"),
        (14, "sand", 19, "sand"),
        (14, "snow", 19, "snow"),
        (9, "water_depth", 19, "water_depth"),
        (12, "road_mask", 19, "roads"),
        (20, "built_mask", 19, "built"),
        (18, "coverage", 19, "forest"),
    ],
    routes: &[],
    values: &[
        (2, "Spatial Frequency", 8.0),
        (3, "Spatial Frequency", 5.0),
        (8, "Elevation", 0.15),
        (9, "Lake Count", 4.0),
        (9, "Lake Size", 0.045),
        (14, "Rock Slope", 4.2),
        (17, "Biome", 4.0),
    ],
    groups: &[
        ("World", &[0, 1]),
        ("Regions", &[2, 3, 4, 5]),
        ("Towns and roads", &[10, 11, 12, 20]),
        ("Biomes", &[13, 14, 17, 18]),
    ],
    selected: 13,
    shown: 16,
    world: (8., 1600.),
};
/// All examples, in the order the welcome window shows them.
pub const EXAMPLES: [Example; 7] = [EROSION, TEXTURED, DUNES, RIVER, ROCKS, ISLAND, WORLD];

impl Document {
    pub fn new() -> Self {
        let scope = Scope::new();
        let document = scope.run(|| Self {
            scope,
            project: signal(UNTITLED.into()),
            file: signal(None),
            sheets: signal(vec![Sheet::new(MAIN, empty(), Selection::new())]),
            sheet: signal(0),
            graph: signal(Rc::new(empty())),
            selection: signal(Selection::new()),
            camera: signal(None),
            history: signal(History::default()),
            known: signal(Known::default()),
            settings: signal(HashMap::new()),
            straight: signal(false),
            view: signal(None),
            resolution: signal(1),
            size: signal(World::default().size),
            peak: signal(World::default().height),
            slopes: signal(World::default().slopes),
            pinned: signal(None),
            shown: signal(None),
            held: signal(None),
            edited: signal(None),
            layers: std::array::from_fn(|_| signal(NOTHING)),
            visible: std::array::from_fn(|_| signal(true)),
            results: signal(Results::new()),
            round: signal(0),
            export: signal(0),
            status: signal(String::new()),
            trouble: signal(String::new()),
            progress: signal(0.),
            busy: signal(None),
        });
        document.load(&TEXTURED);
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
                if document.shown.get().is_some() {
                    document.choose_layers();
                }
            });
            effect(move || {
                if document.steps(document.tags()).is_none() {
                    document.status.set(
                        "The tags form a loop, so Receive nodes get nothing until it is gone"
                            .into(),
                    );
                }
            })
        });
        document
    }

    pub fn world(self) -> World {
        World {
            size: self.size.get(),
            height: self.peak.get(),
            slopes: self.slopes.get(),
        }
    }
    /// Whether limits on slopes keep their angle when the size of the world changes.
    pub fn holds_slopes(self) -> bool {
        self.slopes.get().is_some()
    }
    pub fn hold_slopes(self, on: bool) {
        let world = untrack(|| self.world());
        self.slopes.set(world.holding(on).slopes);
    }
    fn set_world(self, world: World) {
        self.size.set_if_changed(world.size);
        self.peak.set_if_changed(world.height);
        self.slopes.set_if_changed(world.slopes);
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
        let find = |name| library::find(name).expect("examples use known nodes");
        let nodes: Vec<Node> = (example.nodes.iter().enumerate())
            .map(|(i, &(name, x, y))| make_node(i as u64, find(name), Point::new(x, y)))
            .collect();
        let links: Vec<Link> = example
            .links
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
        let groups = (example.groups.iter())
            .map(|&(title, members)| Group {
                title: title.into(),
                members: members.iter().copied().collect(),
            })
            .collect();
        let routes = (example.routes.iter())
            .map(|&(link, points)| Route {
                link: links[link],
                points: points.iter().map(|&(x, y)| Point::new(x, y)).collect(),
            })
            .collect();
        let graph = Graph::annotated(nodes, links, groups, vec![])
            .expect("examples are valid")
            .routed(routes);
        let selected = [example.selected].into();
        self.open(vec![Sheet::new(MAIN, graph, selected)]);
        self.project.set(example.name.into());
        let (size, height) = example.world;
        self.set_world(World::new(size, height));
        self.pinned.set(Some(example.shown));
        for &(node, name, value) in example.values {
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
    /// Replaces the project with graphs, of which there is at least one.
    fn open(self, sheets: Vec<Sheet>) {
        batch(|| {
            self.settings.update(HashMap::clear);
            self.known.set(Known::default());
            for sheet in &sheets {
                self.add_settings(sheet.graph.nodes());
            }
            self.set_world(World::default());
            self.project.set(UNTITLED.into());
            self.file.set(None);
            self.sheet.set(0);
            self.show(&sheets[0]);
            self.sheets.set(sheets);
        });
    }
    /// Puts a graph on the canvas.
    fn show(self, sheet: &Sheet) {
        for s in [self.pinned, self.held, self.shown, self.edited] {
            s.set(None);
        }
        self.history.set(sheet.history.clone());
        self.camera.set(sheet.camera);
        self.graph.set(sheet.graph.clone());
        self.selection.set(sheet.selection.clone());
    }
    /// Ends a document that is not shown any more.
    pub fn discard(self) {
        self.scope.dispose();
    }
    pub fn clear(self) {
        self.open(vec![Sheet::new(MAIN, empty(), Selection::new())]);
    }

    /// Names of the graphs.
    pub fn sheet_names(self) -> Vec<String> {
        self.sheets
            .with(|all| all.iter().map(|s| s.name.clone()).collect())
    }
    fn count(self) -> usize {
        untrack(|| self.sheets.with(Vec::len))
    }
    /// Takes the open graph off the canvas.
    fn store(self) {
        let camera = self.view.get_untracked().map(|(_, camera)| camera);
        self.sheets.update(|all| {
            let sheet = &mut all[self.sheet.get_untracked()];
            sheet.graph = self.graph.get_untracked();
            sheet.selection = self.selection.get_untracked();
            sheet.camera = self.camera.get_untracked().and(camera);
            sheet.history = self.history.get_untracked();
        });
    }
    pub fn open_sheet(self, index: usize) {
        if index != self.sheet.get_untracked() && index < self.count() {
            batch(|| {
                self.store();
                self.sheet.set(index);
                self.show(&self.sheets.get_untracked()[index]);
            });
        }
    }
    pub fn add_sheet(self) {
        let names = untrack(|| self.sheet_names());
        let name = (2..)
            .map(|i| format!("Graph {i}"))
            .find(|name| !names.contains(name))
            .expect("there are more numbers than graphs");
        let sheet = Sheet::new(name, empty(), Selection::new());
        self.sheets.update(|all| all.push(sheet));
        self.open_sheet(names.len());
    }
    pub fn rename_sheet(self, name: &str) {
        let name = name.trim().replace(['\n', '\r'], " ");
        if !name.is_empty() {
            let open = self.sheet.get_untracked();
            self.sheets.update(|all| all[open].name = name);
        }
    }
    /// Removes the open graph, unless it is the only one.
    pub fn remove_sheet(self) {
        let open = self.sheet.get_untracked();
        if self.count() > 1 {
            let next = open.saturating_sub(1);
            batch(|| {
                self.sheets.update(|all| {
                    all.remove(open);
                });
                self.sheet.set(next);
                self.show(&self.sheets.get_untracked()[next]);
            });
        }
    }
    /// Every graph as it is now.
    fn graphs(self) -> Vec<Rc<Graph>> {
        let open = self.sheet.get();
        let mut graphs: Vec<_> = self
            .sheets
            .with(|all| all.iter().map(|s| s.graph.clone()).collect());
        if let Some(graph) = graphs.get_mut(open) {
            *graph = self.graph.get();
        }
        graphs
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

    /// Which Broadcast node each Receive node listens to: the first with its tag.
    fn tags(self) -> HashMap<u64, u64> {
        let tag = |id| match self.settings(id)?.get("tag")? {
            Control::Text(tag) => Some(tag.get()),
            _ => None,
        };
        let graphs = self.graphs();
        let named = |title: &'static str| {
            let nodes = graphs.iter().flat_map(|g| g.nodes());
            nodes.filter(move |n| n.title == title).map(|n| n.id)
        };
        let mut senders = HashMap::new();
        for id in named("Broadcast") {
            if let Some(tag) = tag(id) {
                senders.entry(tag).or_insert(id);
            }
        }
        named("Receive")
            .filter_map(|id| Some((id, *senders.get(&tag(id)?)?)))
            .collect()
    }
    /// The nodes of the open graph and those of others they listen to, in an order that
    /// can be computed, or `None` if there is a loop.
    fn steps(self, tags: HashMap<u64, u64>) -> Option<Vec<Step>> {
        let graphs = self.graphs();
        let open = self.graph.get();
        let world = self.world();
        let mut inputs: HashMap<Socket, (u64, usize)> = HashMap::new();
        for link in graphs.iter().flat_map(|g| g.links()) {
            inputs.insert(link.to, (link.from.node, link.from.port));
        }
        for (receiver, sender) in tags {
            inputs.insert(
                Socket {
                    node: receiver,
                    port: 0,
                },
                (sender, 0),
            );
        }
        let start: Vec<u64> = open.nodes().iter().map(|n| n.id).collect();
        let edges = inputs.iter().map(|(to, from)| (to.node, from.0));
        let steps = order(&start, edges)?.into_iter().filter_map(|id| {
            let settings = self.settings(id)?;
            let spec = &specs()[settings.spec];
            let ports = spec.inputs.len().max(usize::from(spec.name == "Receive"));
            Some(Step {
                id,
                spec: settings.spec,
                settings: settings
                    .items
                    .iter()
                    .map(|&(kind, name, c)| {
                        let value = match c.setting() {
                            Setting::Number(v) => {
                                Setting::Number(world.applied(spec.name, kind, name, v))
                            }
                            other => other,
                        };
                        (name, value)
                    })
                    .collect(),
                inputs: (0..ports)
                    .map(|port| inputs.get(&Socket { node: id, port }).copied())
                    .collect(),
            })
        });
        Some(steps.collect())
    }
    /// Everything the computation depends on.
    pub fn job(self) -> Job {
        let steps = self
            .steps(self.tags())
            .or_else(|| self.steps(HashMap::new()));
        Job {
            steps: steps.unwrap_or_default(),
            resolution: RESOLUTIONS[self.resolution.get()].1,
            round: self.round.get(),
            export: self.export.get(),
            project: self.project.get(),
            world: self.world(),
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
                // They are drawn as what they are.
                .filter(|(_, p)| !BUILT.contains(&p.label.as_str()))
                .map(|(i, p)| (input, i, p.label.clone()))
                .collect::<Vec<_>>()
        };
        let mut ports = fits(false, &node.outputs);
        ports.extend(fits(true, &node.inputs));
        ports
    }
    fn choose_layers(self) {
        for (layer, choice) in self.layers.iter().enumerate() {
            let ports = untrack(|| self.ports(layer));
            let find = |name: &str| ports.iter().position(|p| p.2 == name);
            let like = |part: &str| ports.iter().position(|p| p.2.contains(part));
            let first = (!ports.is_empty()).then_some(0);
            let found = match LAYERS[layer].0 {
                "color" => find("texture")
                    .or_else(|| like("texture"))
                    .or_else(|| find("mask")),
                "elevation" => find("elevation").or_else(|| find("output")).or_else(|| {
                    // A node that only makes a texture still shows what it lies on.
                    find("level").or(first)
                }),
                "normal_map" => like("normal"),
                "path" | "points" => first,
                _ => find("water_depth"),
            };
            choice.set_if_changed(found.unwrap_or(NOTHING));
        }
    }
    /// Whether there is anything that a layer could show.
    pub fn has(self, layer: usize) -> bool {
        let ports = self.ports(layer);
        let Some(id) = self.shown.get() else {
            return false;
        };
        self.results.with(|results| {
            results.get(&id).is_some_and(|made| {
                ports.iter().any(|&(input, port, _)| {
                    let side = if input { &made.inputs } else { &made.outputs };
                    side.get(port).is_some_and(Option::is_some)
                })
            })
        })
    }
    /// The bridges or houses, one of [`BUILT`], that go into the node in the viewer or come
    /// out of it.
    pub fn built(self, name: &str) -> Option<Value> {
        if !self.visible[4].get() {
            return None;
        }
        let id = self.shown.get()?;
        let graph = self.graph.get();
        let node = graph.node(id)?;
        let place = |ports: &[Port]| ports.iter().position(|p| p.label == name);
        let (output, input) = (place(&node.outputs), place(&node.inputs));
        self.results.with(|results| {
            let computed = results.get(&id)?;
            match (output, input) {
                (Some(port), _) => computed.outputs.get(port)?.clone(),
                (_, Some(port)) => computed.inputs.get(port)?.clone(),
                _ => None,
            }
        })
    }
    /// Which of the shapes of `OBJECTS` in the scatter node the points in the viewer
    /// have, if they are objects.
    pub fn objects(self) -> Option<usize> {
        const POINTS: usize = 4;
        let (input, port, _) = self
            .ports(POINTS)
            .into_iter()
            .nth(self.layers[POINTS].get())?;
        let mut id = self.shown.get()?;
        let graph = self.graph.get();
        if input {
            let mut links = graph.links().iter();
            id = links
                .find(|l| l.to.node == id && l.to.port == port)?
                .from
                .node;
        }
        if graph.node(id)?.title != "ScatterObjects" {
            return None;
        }
        let spec = &library::specs()[library::find("ScatterObjects")?];
        let place = spec.settings.iter().position(|s| s.1 == "Show As")?;
        match self.settings(id)?.items.get(place)?.2.setting() {
            Setting::Choice(shape) => Some(shape),
            _ => None,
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

    /// Says what went wrong.
    pub fn fail(self, text: String) {
        self.trouble.set(text.clone());
        self.status.set(text);
    }
    /// The settings now.
    fn values(self) -> Values {
        let known = self.known.get_untracked().values;
        untrack(|| {
            self.settings.with(|all| {
                let values = all.iter().map(|(id, settings)| {
                    let now = settings.values();
                    let same = known.get(id).filter(|before| ***before == now);
                    (*id, same.cloned().unwrap_or_else(|| Rc::new(now)))
                });
                Rc::new(values.collect())
            })
        })
    }
    /// Puts settings that changed since the last time into the history, for undo.
    pub fn note_settings(self, now: Instant) {
        let known = self.known.get_untracked();
        let values = self.values();
        // Nodes that are new came with their settings.
        let changed = values.iter().find_map(|(id, new)| {
            let old = known.values.get(id)?;
            let place = old.iter().zip(&**new).position(|(a, b)| a != b)?;
            Some((*id, place))
        });
        // The world counts as a setting of a node that does not exist.
        const WORLD: (u64, usize) = (u64::MAX, 0);
        let world = untrack(|| self.world());
        let was = known.world.filter(|&w| w != world);
        let changed = if was.is_some() { Some(WORLD) } else { changed };
        let mut last = known.last;
        if let Some(which) = changed {
            let goes_on = known
                .last
                .is_some_and(|(before, at)| before == which && now.duration_since(at) < GESTURE);
            if !goes_on {
                self.remember(Revision {
                    graph: self.graph.get_untracked(),
                    selected: self.selection.get_untracked(),
                    values: known.values,
                    world: was,
                });
            }
            last = Some((which, now));
        }
        self.known.set(Known {
            values,
            world: Some(world),
            last,
        });
    }
    fn remember(self, revision: Revision) {
        self.history.update(|h| {
            h.future.clear();
            if h.past.len() >= 100 {
                h.past.pop_front();
            }
            h.past.push_back(revision);
        });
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
        self.note_settings(Instant::now());
        // Whatever comes next is a step of its own.
        self.known.update(|k| k.last = None);
        let current = Revision {
            graph: self.graph.get_untracked(),
            selected: self.selection.get_untracked(),
            values: self.known.get_untracked().values,
            world: None,
        };
        if matches!(edit, Edit::Undo | Edit::Redo) {
            let mut next = None;
            let world = untrack(|| self.world());
            // Going back over a change of the world needs the way forward too.
            let swapped = |to: &Option<Revision>| Revision {
                world: to.as_ref().and_then(|r| r.world).map(|_| world),
                ..current.clone()
            };
            let current_values = current.values.clone();
            self.history.update(|h| {
                if edit == Edit::Undo {
                    next = h.past.pop_back();
                    if next.is_some() {
                        h.future.push(swapped(&next));
                    }
                } else {
                    next = h.future.pop();
                    if next.is_some() {
                        h.past.push_back(swapped(&next));
                    }
                }
            });
            if let Some(revision) = next {
                batch(|| {
                    for node in revision.graph.nodes() {
                        let now = current_values.get(&node.id);
                        if let (Some(settings), Some(values)) = (
                            untrack(|| self.settings(node.id)),
                            revision.values.get(&node.id),
                        ) && now != Some(values)
                        {
                            settings.restore(values);
                        }
                    }
                    if let Some(world) = revision.world {
                        self.set_world(world);
                    }
                    self.graph.set(revision.graph);
                    self.selection.set_if_changed(revision.selected);
                });
                let values = self.values();
                self.known.set(Known {
                    values,
                    world: Some(untrack(|| self.world())),
                    last: None,
                });
            }
            return;
        }
        let mut nodes = current.graph.nodes().to_vec();
        let mut links = current.graph.links().to_vec();
        let mut comments = current.graph.comments().to_vec();
        let mut groups = current.graph.groups().to_vec();
        let mut routes = current.graph.routes();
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
                routes = current.graph.routes_moved(&ids, delta);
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
            Edit::Route(route) => {
                routes.retain(|r| r.link != route.link);
                routes.push(route);
            }
            Edit::Fold(id) => {
                let Some(node) = nodes.iter_mut().find(|n| n.id == id) else {
                    return;
                };
                let Some(spec) = library::find(&node.title) else {
                    return;
                };
                let folded = !node.folded;
                fold(node, spec, folded);
            }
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
                            let folded = n.folded;
                            *n = make_node(n.id, spec, n.rect.min);
                            fold(n, spec, folded);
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
                routes.extend(copy.routes);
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
        let graph = graph.routed(routes);
        if graph.fragment(&everything(&graph))
            == current.graph.fragment(&everything(&current.graph))
        {
            return;
        }
        let links = graph.links().iter().map(|l| (l.to.node, l.from.node));
        let start: Vec<u64> = graph.nodes().iter().map(|n| n.id).collect();
        if order(&start, links).is_none() {
            self.fail("A connection cannot form a loop".into());
            return;
        }
        self.remember(current);
        // The view fits the graph only until someone works on it.
        if self.camera.get_untracked().is_none() {
            self.camera.set(self.view.get_untracked().map(|(_, c)| c));
        }
        self.graph.set(Rc::new(graph));
        self.selection.set_if_changed(selected);
    }

    pub fn select_all(self) {
        self.selection.set(everything(&self.graph.get_untracked()));
    }

    /// The size of the world, then all graphs and their settings as text.
    pub fn to_text(self) -> String {
        let mut out = untrack(|| self.world()).to_text();
        let graphs = untrack(|| self.graphs());
        let names = untrack(|| self.sheet_names());
        for (graph, name) in graphs.iter().zip(names) {
            // An empty graph has no text of its own.
            let nodes = graph.fragment(&everything(graph)).clipboard_text();
            let nodes = nodes.map_or(String::new(), |text| text + "\n");
            out += &format!("[[{name}]]\n{nodes}");
            for node in graph.nodes() {
                if let Some(settings) = self.settings(node.id) {
                    out += &format!("[{}]\n{}", node.id, settings.to_text());
                }
            }
        }
        out
    }
    /// Opens what [`to_text`](Self::to_text) wrote.
    pub fn read_text(self, text: &str) -> Result<(), &'static str> {
        const FOREIGN: &str = "This is not an Astra terrain project.";
        let mut sheets = Vec::new();
        let mut known = HashSet::new();
        let mut lines = text.lines().peekable();
        // Projects from before maps had a size do not say it.
        let world = lines.peek().and_then(|l| World::parse(l));
        if world.is_some() {
            lines.next();
        }
        while let Some(line) = lines.next() {
            let name = line
                .strip_prefix("[[")
                .and_then(|l| l.strip_suffix("]]"))
                .ok_or(FOREIGN)?;
            let mut nodes = Vec::new();
            while let Some(line) = lines.next_if(|l| !l.starts_with('[')) {
                nodes.push(line);
            }
            let nodes = nodes.join("\n");
            let graph = if nodes.is_empty() {
                empty()
            } else {
                let fragment = Fragment::from_clipboard(&nodes).ok_or(FOREIGN)?;
                read_graph(fragment)?.ok_or(FOREIGN)?
            };
            // Numbers must tell nodes of different graphs apart.
            if !graph.nodes().iter().all(|n| known.insert(n.id)) {
                return Err(FOREIGN);
            }
            let last = graph.nodes().last().map(|n| n.id);
            sheets.push(Sheet::new(name, graph, last.into_iter().collect()));
            while lines.next_if(|l| !l.starts_with("[[")).is_some() {}
        }
        if sheets.is_empty() {
            return Err(FOREIGN);
        }
        self.open(sheets);
        self.set_world(world.unwrap_or(World::default().holding(false)));
        let mut node: Option<Rc<Settings>> = None;
        for line in text.lines() {
            let header = line.strip_prefix('[').and_then(|l| l.strip_suffix(']'));
            if let Some(id) = header {
                node = id.parse().ok().and_then(|id| self.settings(id));
            } else if let Some(node) = &node {
                node.read_text(line);
            }
        }
        Ok(())
    }

    /// Writes the project, which takes the name of the file.
    pub fn save(self, path: &std::path::Path) -> Result<(), String> {
        std::fs::write(path, self.to_text()).map_err(|e| e.to_string())?;
        self.named(path);
        self.status.set(format!("Saved {}", path.display()));
        Ok(())
    }
    pub fn open_file(self, path: &std::path::Path) -> Result<(), String> {
        let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
        self.read_text(&text)?;
        self.named(path);
        Ok(())
    }
    fn named(self, path: &std::path::Path) {
        let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned());
        self.project.set(stem.unwrap_or_else(|| UNTITLED.into()));
        self.file.set(Some(path.to_owned()));
    }
}

/// A graph from a file, with nodes as this version makes them. `Ok(None)` if its links are
/// wrong.
fn read_graph(fragment: Fragment) -> Result<Option<Graph>, &'static str> {
    let nodes: Option<Vec<Node>> = fragment
        .nodes
        .iter()
        .map(|n| {
            let spec = library::find(&n.title)?;
            let mut node = make_node(n.id, spec, n.rect.min);
            fold(&mut node, spec, n.folded);
            Some(node)
        })
        .collect();
    let nodes = nodes.ok_or("The project uses a node this version does not have.")?;
    let graph = Graph::annotated(nodes, fragment.links, fragment.groups, fragment.comments);
    let graph = graph.map(|g| g.routed(fragment.routes));
    Ok(graph.ok().filter(|g| {
        let start: Vec<u64> = g.nodes().iter().map(|n| n.id).collect();
        order(&start, g.links().iter().map(|l| (l.to.node, l.from.node))).is_some()
    }))
}

fn everything(graph: &Graph) -> Selection {
    graph
        .nodes()
        .iter()
        .map(|n| n.id)
        .chain(graph.comments().iter().map(|c| c.id))
        .collect()
}

/// The nodes in `start` and all they depend on, each after its sources, or `None` if there
/// is a loop. `edges` are pairs of a node and one it depends on.
fn order(start: &[u64], edges: impl Iterator<Item = (u64, u64)>) -> Option<Vec<u64>> {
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
    for (node, source) in edges {
        sources.entry(node).or_default().push(source);
    }
    // The same order every time, whatever order the edges came in.
    sources.values_mut().for_each(|all| all.sort_unstable());
    let (mut open, mut done, mut seen) = (HashSet::new(), Vec::new(), HashSet::new());
    start
        .iter()
        .all(|&id| visit(id, &sources, &mut open, &mut done, &mut seen))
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
        document.size.set(12.5);
        document.peak.set(2000.);
        document.add_sheet();
        document.rename_sheet("small [one]");
        document.add(library::find("Brush").unwrap(), Point::ZERO);
        document.add(library::find("SpectralEqualizer").unwrap(), Point::ZERO);
        let text = document.to_text();
        document.open_sheet(0);
        let opened = Document::new();
        opened.read_text(&text).unwrap();
        // The name of a project is that of its file.
        opened.project.set(document.project.get());
        assert_eq!(level(opened).get(), 0.42);
        assert_eq!(contents(opened), contents(document));
        assert_eq!(opened.job(), document.job());
        assert_eq!(opened.sheet_names(), [MAIN, "small [one]"]);
        opened.open_sheet(1);
        document.open_sheet(1);
        assert_eq!(opened.job().steps.len(), 2);
        assert_eq!(opened.job(), document.job());
        assert!(opened.read_text("hello").is_err());
        // Without the first line it is a project from before there were sizes.
        let old = text.split_once('\n').unwrap().1;
        opened.read_text(old).unwrap();
        assert_eq!(opened.world(), World::default().holding(false));
    }

    /// The size of the world and the lock of slopes are steps too, and other steps leave them.
    #[test]
    fn the_world_undoes() {
        let document = Document::new();
        document.load(&WORLD);
        let start = Instant::now();
        let at = |ms: u64| document.note_settings(start + Duration::from_millis(ms));
        at(0);
        let before = document.world();
        for i in 1..=4 {
            document.size.set(8. + f64::from(i));
            at(100 * i as u64);
        }
        let larger = document.world();
        document.hold_slopes(false);
        at(2000);
        document.apply(Edit::Duplicate(Selection::from([1])));
        document.apply(Edit::Undo);
        assert!(!document.holds_slopes());
        document.apply(Edit::Undo);
        assert_eq!(document.world(), larger);
        document.apply(Edit::Undo);
        assert_eq!(document.world(), before);
        assert!(!document.can_undo());
        document.apply(Edit::Redo);
        assert_eq!(document.world(), larger);
        document.apply(Edit::Redo);
        assert!(!document.holds_slopes());
    }

    /// A thermal erosion has the same angle in a larger world, unless told otherwise.
    #[test]
    fn slopes_hold_when_the_world_grows() {
        let document = Document::new();
        document.add(library::find("Thermal").unwrap(), Point::ZERO);
        let slope = || {
            let job = document.job();
            let thermal = |s: &&Step| specs()[s.spec].name == "Thermal";
            let step = job.steps.iter().find(thermal).expect("just added");
            let found = step.settings.iter().find(|s| s.0 == "Slope");
            match found.unwrap().1 {
                Setting::Number(v) => v,
                _ => panic!("no number"),
            }
        };
        let before = slope();
        document.size.set(document.size.get() * 4.);
        assert!((slope() - before * 4.).abs() < 1e-9);
        document.hold_slopes(false);
        assert_eq!(slope(), before);
        document.hold_slopes(true);
        assert_eq!(slope(), before);
    }

    /// Points on the way of a link go with both of its nodes, are saved, and leave with it.
    #[test]
    fn links_keep_their_way() {
        let document = Document::new();
        document.load(&TEXTURED);
        let routes = || document.graph.get().routes();
        let points = |routes: &[Route], node: u64| {
            let route = routes.iter().find(|r| r.link.to.node == node);
            route.map_or(vec![], |r| r.points.clone())
        };
        let before = routes();
        assert_eq!(points(&before, 6), [Point::new(848., 182.)]);
        // Nodes 4 and 6 move, node 5 stays.
        let step = Vec2::new(16., -32.);
        document.apply(Edit::Move(Selection::from([4, 6]), step));
        assert_eq!(points(&routes(), 6), [Point::new(864., 150.)]);
        assert_eq!(points(&routes(), 5), points(&before, 5));
        let opened = Document::new();
        opened.read_text(&document.to_text()).unwrap();
        assert_eq!(opened.graph.get().routes(), routes());
        let link = before.iter().find(|r| r.link.to.node == 6).unwrap().link;
        let direct = Route {
            link,
            points: vec![],
        };
        document.apply(Edit::Route(direct));
        assert_eq!(routes().len(), 2);
        document.apply(Edit::Undo);
        document.apply(Edit::Disconnect(link));
        assert_eq!(routes().len(), 2);
        document.apply(Edit::Undo);
        document.apply(Edit::Undo);
        assert_eq!(routes(), before);
    }

    #[test]
    fn cards_fold_and_stay_folded() {
        let document = Document::new();
        document.load(&TEXTURED);
        let node = |d: Document, id| d.graph.get().node(id).unwrap().clone();
        let open = node(document, 3);
        assert!(!open.folded && node(document, 2).folded);
        document.apply(Edit::Fold(3));
        let folded = node(document, 3);
        assert!(folded.folded && folded.rect.height() < open.rect.height());
        assert_eq!(folded.rect.min, open.rect.min);
        let opened = Document::new();
        opened.read_text(&document.to_text()).unwrap();
        assert_eq!(node(opened, 3), folded);
        document.apply(Edit::Fold(3));
        assert_eq!(node(document, 3), open);
    }

    /// Every kind of setting comes back from its text as it was.
    #[test]
    fn all_settings_survive_as_text() {
        for spec in 0..specs().len() {
            let (from, to) = (Settings::new(spec), Settings::new(spec));
            for (kind, name, control) in &from.items {
                control.set(match defaults::setting(specs()[spec].name, *kind, name) {
                    Setting::Number(v) => Setting::Number(v + 0.25),
                    Setting::Flag(v) => Setting::Flag(!v),
                    Setting::Choice(v) => Setting::Choice(v + 1),
                    Setting::Range(a, b) => Setting::Range(a + 0.1, b - 0.1),
                    Setting::Text(_) => Setting::Text("a = [b]".into()),
                    Setting::Place(_) => Setting::Place([0.125, 0.75]),
                    Setting::Points(_) => Setting::Points(vec![[0.25, 0.5, 1.]]),
                    Setting::Color(_) => Setting::Color([0.1, 0.2, 0.3, 0.4]),
                    Setting::Gradient(_) => Setting::Gradient(vec![(0., [0.1; 4]), (1., [0.9; 4])]),
                    Setting::Curve(_) => Setting::Curve(vec![0.5, 0.1, 0.9]),
                    Setting::Canvas(_) => {
                        Setting::Canvas(Field::generate(CANVAS, |x, y| x * y).into())
                    }
                });
            }
            to.read_text(&from.to_text());
            assert_eq!(to.to_text(), from.to_text(), "{}", specs()[spec].name);
            for ((_, name, a), (_, _, b)) in from.items.iter().zip(&to.items) {
                assert_eq!(a.setting(), b.setting(), "{name}");
            }
            to.reset();
            assert_eq!(to.to_text(), Settings::new(spec).to_text());
        }
    }

    /// A Receive node gets what a Broadcast node with its tag has, also from another graph,
    /// and tags that form a loop connect nothing.
    #[test]
    fn tags_connect_graphs() {
        let document = Document::new();
        let tag = |id: u64, value: &str| match document.settings(id).unwrap().get("tag") {
            Some(Control::Text(s)) => s.set(value.into()),
            _ => panic!("no tag"),
        };
        let find = |name| library::find(name).unwrap();
        document.clear();
        document.add(find("NoiseFbm"), Point::ZERO);
        document.add(find("Broadcast"), Point::new(300., 0.));
        document.apply(Edit::Connect(Link {
            from: Socket { node: 0, port: 0 },
            to: Socket { node: 1, port: 0 },
        }));
        tag(1, "hills");
        document.add_sheet();
        document.add(find("Receive"), Point::ZERO);
        assert_eq!(document.job().steps.len(), 1, "another tag");
        tag(2, "hills");
        let job = document.job();
        let ids: Vec<u64> = job.steps.iter().map(|s| s.id).collect();
        assert_eq!(ids, [0, 1, 2]);
        assert_eq!(job.steps[2].inputs, [Some((1, 0))]);
        document.add(find("Broadcast"), Point::new(300., 0.));
        document.apply(Edit::Connect(Link {
            from: Socket { node: 2, port: 0 },
            to: Socket { node: 3, port: 0 },
        }));
        tag(3, "loop");
        tag(2, "loop");
        let job = document.job();
        assert_eq!(job.steps.len(), 2);
        assert_eq!(job.steps[0].inputs, [None]);
        document.open_sheet(0);
        document.open_sheet(1);
        document.remove_sheet();
        assert_eq!(document.sheet_names(), [MAIN]);
        assert_eq!(document.graph.get().nodes().len(), 2);
    }

    #[test]
    fn every_example_opens_and_computes() {
        for example in &EXAMPLES {
            let document = Document::new();
            document.load(example);
            let job = document.job();
            assert_eq!(job.steps.len(), document.graph.get().nodes().len());
            assert!(document.shown.get().is_some());
            for setting in example.values {
                let settings = document.settings(setting.0 as u64).unwrap();
                assert!(settings.items.iter().any(|i| i.1.starts_with(setting.1)));
            }
        }
    }

    #[test]
    fn edits_undo_and_loops_are_refused() {
        let document = Document::new();
        document.load(&EROSION);
        let before = contents(document);
        document.apply(Edit::Duplicate(Selection::from([1])));
        assert_eq!(document.graph.get().nodes().len(), 5);
        document.apply(Edit::Connect(Link {
            from: Socket { node: 1, port: 0 },
            to: Socket { node: 0, port: 0 },
        }));
        assert_eq!(document.graph.get().links().len(), 3, "a loop");
        document.apply(Edit::Undo);
        assert_eq!(contents(document), before);
        document.apply(Edit::Redo);
        assert_eq!(document.graph.get().nodes().len(), 5);
    }

    /// Saved links name ports by their place, so new ports go to the end.
    #[test]
    fn ports_of_saved_projects_stay_in_place() {
        for (name, inputs, outputs) in [
            (
                "RiverNetwork",
                &["elevation", "water_depth", "moisture"][..],
                &["elevation", "water_depth", "river_mask", "path"][..],
            ),
            (
                "RoadNetwork",
                &["elevation", "sites", "water_depth", "mask nogo"],
                &["elevation", "road_mask", "bridge_mask", "texture", "path"],
            ),
            (
                "Preview",
                &[
                    "elevation",
                    "water_depth",
                    "scalar",
                    "texture",
                    "normal map",
                    "cloud",
                    "path",
                ],
                &[],
            ),
            (
                "ExportWorld",
                &[
                    "elevation",
                    "splatmap",
                    "texture",
                    "detail mask",
                    "objects",
                    "bridges",
                    "houses",
                ],
                &[],
            ),
        ] {
            let spec = &specs()[library::find(name).unwrap()];
            assert!(
                spec.inputs
                    .iter()
                    .map(|p| p.1)
                    .take(inputs.len())
                    .eq(inputs.iter().copied())
            );
            assert!(
                spec.outputs
                    .iter()
                    .map(|p| p.1)
                    .take(outputs.len())
                    .eq(outputs.iter().copied())
            );
        }
    }

    /// A drag is one step, another setting is the next, and steps of the graph fit between.
    #[test]
    fn settings_undo() {
        let document = Document::new();
        document.load(&WORLD);
        let start = Instant::now();
        let at = |ms: u64| document.note_settings(start + Duration::from_millis(ms));
        at(0);
        assert!(!document.can_undo(), "nothing happened yet");
        let before = document.to_text();
        let sketch = document.settings(0).unwrap();
        let Some(Control::Canvas(canvas)) = sketch
            .items
            .iter()
            .map(|i| i.2)
            .find(|c| matches!(c, Control::Canvas(_)))
        else {
            panic!("no canvas");
        };
        for i in 0..5 {
            canvas.update(|rows| rows[3][i] = 0.6);
            at(100 + 50 * i as u64);
        }
        let painted = document.to_text();
        let Some(Control::Number(level)) = sketch.get("Sea Level") else {
            panic!("no level");
        };
        level.set(0.3);
        at(400);
        let lower = document.to_text();
        document.apply(Edit::Duplicate(Selection::from([1])));
        document.apply(Edit::Undo);
        assert_eq!(document.to_text(), lower);
        document.apply(Edit::Undo);
        assert_eq!(document.to_text(), painted);
        document.apply(Edit::Undo);
        assert_eq!(document.to_text(), before);
        assert!(!document.can_undo());
        document.apply(Edit::Redo);
        assert_eq!(document.to_text(), painted);
        at(5000);
        assert!(document.can_redo(), "undo is no change of its own");
        // Another project starts without a history.
        document.load(&EROSION);
        at(5100);
        assert!(!document.can_undo());
    }

    #[test]
    fn revert_swaps_with_the_backup() {
        let document = Document::new();
        document.load(&EROSION);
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
