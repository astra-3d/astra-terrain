//! The node library: names, categories, ports and settings as Hesiod documents them.
//! These are facts about its interface; what the nodes compute here is Astra's own.
use astra::nodegraph::{NodeType, Port};
use std::sync::OnceLock;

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

/// Every node by category: what lays out a world first, then all others by name.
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
