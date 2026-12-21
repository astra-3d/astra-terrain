//! The node library: names, categories, ports and settings as Hesiod documents them.
//! These are facts about its interface; what the nodes compute here is Astra's own.
use astra::Color;
use astra::nodegraph::{NodeType, Port};
use astra::widgets::TreeItem;
use std::{rc::Rc, sync::OnceLock};

/// How a setting is edited.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Float,
    Integer,
    Seed,
    Frequency,
    Flag,
    Choice,
    Range,
    Text,
    File,
    /// A place in the unit square.
    Vector,
    Points,
    /// A painted heightmap.
    Canvas,
    Gradient,
    Color,
    Curve,
}

#[derive(Debug)]
pub struct Spec {
    pub category: &'static str,
    pub name: &'static str,
    /// Type and name of each port.
    pub inputs: Vec<(&'static str, &'static str)>,
    pub outputs: Vec<(&'static str, &'static str)>,
    pub settings: Vec<(Kind, &'static str)>,
}

impl Spec {
    /// The top-level category, which decides the colour.
    pub fn group(&self) -> &'static str {
        self.category.split('/').next().unwrap_or(self.category)
    }
}

/// Port types, by their letter in the table. Lower case, unlike categories: the graph
/// looks up the colours of both by name.
fn port_type(letter: &str) -> &'static str {
    match letter {
        "t" => "texture",
        "p" => "path",
        "c" => "cloud",
        "v" => "vector",
        "k" => "kernel",
        _ => "heightmap",
    }
}

/// Every node, sorted by category.
pub fn specs() -> &'static [Spec] {
    static SPECS: OnceLock<Vec<Spec>> = OnceLock::new();
    SPECS.get_or_init(|| include_str!("library.txt").lines().map(parse).collect())
}

fn parse(line: &'static str) -> Spec {
    let mut fields = line.split('|');
    let mut next = || fields.next().unwrap_or_default();
    let (category, name) = (next(), next());
    let ports = |list: &'static str| {
        list.split(',')
            .filter_map(|p| p.split_once(':'))
            .map(|(t, name)| (port_type(t), name))
            .collect()
    };
    let (inputs, outputs) = (ports(next()), ports(next()));
    let settings = next()
        .split(',')
        .filter_map(|p| p.split_once(':'))
        .filter_map(|(kind, name)| {
            let kind = match kind {
                "f" => Kind::Float,
                "i" => Kind::Integer,
                "s" => Kind::Seed,
                "w" => Kind::Frequency,
                "b" => Kind::Flag,
                "e" => Kind::Choice,
                "r" => Kind::Range,
                "t" => Kind::Text,
                "p" => Kind::File,
                "v" => Kind::Vector,
                "q" => Kind::Points,
                "a" => Kind::Canvas,
                "g" => Kind::Gradient,
                "l" => Kind::Color,
                "u" => Kind::Curve,
                _ => return None,
            };
            Some((kind, name))
        })
        .collect();
    Spec {
        category,
        name,
        inputs,
        outputs,
        settings,
    }
}

/// What a kind does, in a sentence or two.
pub fn about(name: &str) -> &'static str {
    let mut lines = include_str!("about.txt").lines();
    lines
        .find_map(|l| l.split_once('|').filter(|(n, _)| *n == name))
        .map_or("", |(_, text)| text)
}

pub fn find(name: &str) -> Option<usize> {
    specs().iter().position(|s| s.name == name)
}

/// For the picker that opens on the canvas.
pub fn node_types() -> Vec<NodeType> {
    let ports = |list: &[(&str, &str)]| list.iter().map(|&(t, n)| Port::named(t, n)).collect();
    specs()
        .iter()
        .map(|s| NodeType {
            category: s.category.into(),
            title: s.name.into(),
            inputs: ports(&s.inputs),
            outputs: ports(&s.outputs),
        })
        .collect()
}

/// The palette's tree. An item with the name of a node is that node.
pub fn tree() -> Rc<Vec<TreeItem>> {
    let mut groups: Vec<(&str, Vec<&Spec>)> = Vec::new();
    for spec in specs() {
        match groups.last_mut() {
            Some((name, specs)) if *name == spec.group() => specs.push(spec),
            _ => groups.push((spec.group(), vec![spec])),
        }
    }
    let leaves = |specs: &[&Spec]| -> Vec<TreeItem> {
        specs.iter().map(|s| TreeItem::leaf(s.name)).collect()
    };
    Rc::new(
        groups
            .into_iter()
            .map(|(group, specs)| {
                let (direct, nested): (Vec<_>, Vec<_>) =
                    specs.into_iter().partition(|s| s.category == group);
                let mut children = leaves(&direct);
                for part in nested.chunk_by(|a, b| a.category == b.category) {
                    let name = &part[0].category[group.len() + 1..];
                    children.push(TreeItem::branch(name, leaves(part)));
                }
                TreeItem::branch(group, children).tint(tint(group))
            })
            .collect(),
    )
}

/// Colours of categories and port types, measured from the reference captures where they
/// show one.
pub fn color(name: &str) -> Option<Color> {
    let group = name.split('/').next().unwrap_or(name);
    Some(Color::from_hex(match group {
        "Primitive" => 0x2AA198,
        "Erosion" => 0xCB4B16,
        "Filter" | "Operator" => 0x6C71C4,
        "Debug" => 0xC80000,
        "Hydrology" => 0x268BD2,
        "Converter" => 0xBBB5A3,
        "Math" | "Terrain Features" => 0x859900,
        "Geometry" => 0xB58900,
        "Routing" => 0xD33682,
        "Texture" => 0x000000,
        "Boundaries" | "Export" => 0x6C6C6C,
        "heightmap" => 0xF8F8F2,
        "texture" => 0xBD93F9,
        "cloud" => 0x8BE9FD,
        "path" => 0xFFB86C,
        "vector" => 0x50FA7B,
        "kernel" => 0xF1FA8C,
        _ => return None,
    }))
}

/// The palette shows neutral groups in white.
fn tint(group: &str) -> Color {
    match group {
        "Boundaries" | "Export" => Color::WHITE,
        other => color(other).unwrap_or(Color::WHITE),
    }
}
