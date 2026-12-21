//! The panel on the right: the settings of the selected node.
use super::defaults;
use super::document::{Control, Document, Settings};
use super::library::{Kind, specs};
use super::nodes;
use super::overlay::pin_button;
use super::parts::{self, Pins, Press, centred, colour};
use astra::layout::Align;
use astra::reactive::{Signal, memo, signal};
use astra::render::Border;
use astra::style::TextRole;
use astra::ui::{Element, EventCx};
use astra::widgets::{
    ArrayEditor, Button, ColorPicker, ComboBox, CurveEditor, Dialog, Dynamic, FilePathField, Flex,
    GradientEditor, Icon, Label, NumberField, PointEditor, RangeBar, ScrollArea, Section, Slider,
    TextField, XYPad,
};
use astra::{FileDialogMode, FileDialogRequest, Insets, Rect, Size};
use std::rc::Rc;

pub fn panel(document: Document) -> Element {
    ScrollArea::new().with(Dynamic::new(
        move || document.edited.get(),
        move |&id| {
            id.and_then(|id| Some((id, document.settings(id)?)))
                .map_or_else(nothing, |(id, settings)| node(document, id, &settings))
        },
    ))
}

fn nothing() -> Element {
    Flex::column()
        .padding(Insets::uniform(12.))
        .with([Label::new("Select a node to see its settings.")
            .role(TextRole::Muted)
            .into()])
}

fn node(document: Document, id: u64, settings: &Rc<Settings>) -> Element {
    let spec = &specs()[settings.spec];
    let pin = pin_button("Keep showing this node", document.held, move || Some(id));
    let mut header = Pins::layout()
        .height(67.)
        .at(|r| Rect::from_xywh(r.x() + 7., r.y() + 16., 22., 22.), pin)
        .at(
            |r| Rect::from_xywh(r.x() + 36., r.y() + 18., r.width() - 40., 20.),
            Label::new(spec.name),
        );
    for (i, tool) in tools(document, settings).into_iter().enumerate() {
        let x = 8. + i as f32 * 37.;
        header = header.at(
            move |r| Rect::from_xywh(r.x() + x, r.y() + 42., 29., 29.),
            tool,
        );
    }
    let mut sections: Vec<Element> = sections(settings)
        .into_iter()
        .map(|(title, items)| {
            let row = |(kind, name, c)| row(spec.name, kind, name, c);
            Section::new(title).with(items.into_iter().map(row))
        })
        .collect();
    if spec.name.starts_with("Export") {
        let export = Button::new("Export", move || document.export.update(|e| *e += 1));
        sections.push(Section::new("Write the file").with([export.primary().into()]));
    }
    if sections.is_empty() {
        let text = "This node has no settings.";
        let label = Label::new(text).role(TextRole::Muted).into();
        sections.push(
            Flex::column()
                .padding(Insets::symmetric(2., 14.))
                .with([label]),
        );
    }
    let sections = Flex::column()
        .cross_align(Align::Fill)
        .padding(Insets {
            left: 10.,
            right: 11.,
            top: 0.,
            bottom: 12.,
        })
        .with(sections);
    Flex::column()
        .cross_align(Align::Fill)
        .with([header.build(), sections])
}

type Item = (Kind, &'static str, Control);

/// Settings in the groups the reference shows for the hydraulic node, and the groups
/// its nodes share.
fn sections(settings: &Settings) -> Vec<(&'static str, Vec<Item>)> {
    const HYDRAULIC: [(&str, &[&str]); 7] = [
        ("Simulation", &["Particle Density", "Seed"]),
        (
            "Sediment Dynamics",
            &[
                "Sediment Capacity",
                "Erosion Rate",
                "Deposition Rate",
                "Particle Inertia Factor",
            ],
        ),
        (
            "Pre-Erosion Ridge Forcing",
            &[
                "Enable Ridge Forcing",
                "Ridge Spatial Frequency",
                "Ridge Height",
            ],
        ),
        (
            "Bedrock Resistance",
            &[
                "Enable Bedrock Resistance",
                "Bedrock Elevation Gap",
                "Bedrock Slope Gap",
                "Bedrock Slope Limit",
            ],
        ),
        ("Deposition Mode", &["Deposition Only Mode"]),
        (
            "Particle Behavior",
            &["Velocity Drag Rate", "Evaporation Rate"],
        ),
        (
            "Directional Control",
            &["Enable Directional Bias", "Directional Bias Angle"],
        ),
    ];
    const SHARED: [(&str, &[&str]); 3] = [
        (
            "Mask Definition",
            &[
                "mask_activate",
                "mask_type",
                "mask_radius",
                "mask_gain",
                "mask_inverse",
            ],
        ),
        ("Mixing", &["Mix Method", "Mix Factor"]),
        (
            "Post-Processing",
            &[
                "Invert Output",
                "Gain",
                "Gamma",
                "Smoothing Radius",
                "Saturation Range",
                "Remap Range",
            ],
        ),
    ];
    let mut left: Vec<Item> = settings.items.clone();
    let mut take = |names: &[&str]| -> Vec<Item> {
        names
            .iter()
            .filter_map(|name| {
                let i = left.iter().position(|item| item.1 == *name)?;
                Some(left.remove(i))
            })
            .collect()
    };
    let mut out = Vec::new();
    if specs()[settings.spec].name == "HydraulicParticle" {
        out.extend(HYDRAULIC.map(|(title, names)| (title, take(names))));
    }
    let shared = SHARED.map(|(title, names)| (title, take(names)));
    if !left.is_empty() {
        out.push(("Parameters", left));
    }
    out.extend(shared);
    out.retain(|(_, items)| !items.is_empty());
    out
}

fn toggle(name: &'static str, on: Signal<bool>) -> Element {
    Button::new(name, move || on.update(|v| *v = !*v))
        .selected(on)
        .into()
}

fn row(node: &'static str, kind: Kind, name: &'static str, control: Control) -> Element {
    match control {
        Control::Flag(on) => toggle(name, on),
        Control::File(path) => {
            // Nodes that read a file ask for one that is there.
            let mode = if node.starts_with("Export") {
                FileDialogMode::Save
            } else {
                FileDialogMode::Open
            };
            let (kind, endings): (_, &[&str]) = match node {
                "ExportAsset" => ("Mesh", &["obj", "stl", "ply"]),
                "ExportCloudToPly" | "ExportPointsToPly" => ("Points", &["ply"]),
                "ExportCloud" | "ExportPath" | "CloudFromCsv" | "PathFromCsv" => {
                    ("Table", &["csv"])
                }
                "ExportHeightmap" | "ImportHeightmap" => ("Heightmap", &["png", "raw", "r16"]),
                _ => ("Image", &["png"]),
            };
            FilePathField::new(name, path)
                .mode(mode)
                .filter(kind, endings)
                .into()
        }
        Control::Place(at) => XYPad::new(name, at).into(),
        Control::Points(points) => PointEditor::new(name, points).into(),
        Control::Curve(curve) => CurveEditor::new(name, curve).into(),
        Control::Color(color) => ColorPicker::new(name, color).into(),
        Control::Gradient(gradient) => {
            let stop = signal(0);
            Flex::column().cross_align(Align::Fill).spacing(4.).with([
                GradientEditor::new(name, gradient).selection(stop).into(),
                ColorPicker::for_stop("Color of the stop", gradient, stop).into(),
            ])
        }
        Control::Canvas(strokes) => {
            let brush = signal(0.6);
            Flex::column().cross_align(Align::Fill).spacing(4.).with([
                ArrayEditor::new(name, strokes).brush(brush).into(),
                Slider::new("Brush height", brush, 0.0..=1.)
                    .precision(2)
                    .into(),
                Button::new("Clear", move || {
                    strokes.update(|s| s.as_flattened_mut().fill(0.))
                })
                .into(),
            ])
        }
        Control::Number(value) => {
            let (_, range, decimals) = defaults::number(node, kind, name);
            match (kind, name) {
                (Kind::Seed, _) => NumberField::new(name, value, range)
                    .precision(0)
                    .step(1.)
                    .steppers()
                    .into(),
                // Shown without a bar in the reference.
                (Kind::Frequency, _) | (_, "Ridge Spatial Frequency" | "Bedrock Slope Limit") => {
                    NumberField::new(name, value, range)
                        .precision(decimals)
                        .into()
                }
                _ => {
                    let slider = Slider::new(name, value, range).precision(decimals).unit(
                        if name.to_lowercase().contains("angle") {
                            "°"
                        } else {
                            ""
                        },
                    );
                    if decimals == 0 {
                        slider.step(1.).into()
                    } else {
                        slider.into()
                    }
                }
            }
        }
        Control::Range(value) => RangeBar::new(name, value, 0.0..=1.).into(),
        Control::Text(value) => TextField::new(value).placeholder(name).named(name).into(),
        Control::Choice(value) if name == "mask_type" => {
            let options = ["Elevation", "Elevation mid-range", "Gradient norm"];
            let mut buttons = Pins::layout().height(49.);
            for (i, option) in options.into_iter().enumerate() {
                let (column, row) = ((i % 2) as f32, (i / 2) as f32);
                buttons = buttons.at(
                    move |r| {
                        let half = ((r.width() - 1.) / 2.).floor();
                        let x = r.x() + column * (half + 1.);
                        Rect::from_xywh(x, r.y() + row * 25., half, 24.)
                    },
                    Button::new(option, move || value.set_if_changed(i))
                        .selected(memo(move || value.get() == i)),
                );
            }
            Flex::column()
                .cross_align(Align::Fill)
                .with([Label::new(name).into(), buttons.build()])
        }
        Control::Choice(value) => {
            let options: Vec<String> = nodes::options(node, name)
                .iter()
                .map(|&o| o.to_owned())
                .collect();
            ComboBox::new(options, value).label(name).into()
        }
    }
}

fn tools(document: Document, settings: &Rc<Settings>) -> [Element; 9] {
    let spec = &specs()[settings.spec];
    let tool = |icon: Icon, name: &str, action: Box<dyn FnMut(&mut EventCx<'_>)>| {
        let help = icon == parts::HELP;
        Press::new(
            name,
            Size::new(29., 29.),
            move |cx, state| {
                let r = cx.rect();
                let styles = cx.styles();
                let fill = if state.pressed {
                    styles.palette.anchors.accent
                } else if state.hovered {
                    styles.palette.raised_hover
                } else {
                    colour::SURFACE
                };
                cx.list()
                    .rounded_rect(r, 3.5, fill, Some(Border::new(1., colour::LINE)));
                centred(cx, icon, r, 16., colour::TEXT);
                if help {
                    centred(cx, parts::HELP_MARK, r, 16., colour::SURFACE);
                }
            },
            action,
        )
        .tip()
    };
    let with = |f: fn(&Settings)| {
        let settings = settings.clone();
        Box::new(move |_: &mut EventCx<'_>| f(&settings))
    };
    let request = |mode, name: &str| FileDialogRequest {
        title: format!("{name} settings"),
        mode,
        filters: vec![("Settings".into(), vec!["txt".into()])],
        ..Default::default()
    };
    let (load, save) = (settings.clone(), settings.clone());
    let list = |ports: &[(&str, &str)]| {
        let names: Vec<_> = ports.iter().map(|(t, n)| format!("{n} ({t})")).collect();
        if names.is_empty() {
            "none".to_owned()
        } else {
            names.join(", ")
        }
    };
    let about = format!(
        "{}\n\nCategory: {}\n\nInputs: {}\n\nOutputs: {}",
        super::library::about(spec.name),
        spec.category,
        list(&spec.inputs),
        list(&spec.outputs)
    );
    let help = format!(
        "{}\n\nIt has {} settings. A change recomputes this node and everything after it. \
         Double-click a number to type a value.",
        super::library::about(spec.name),
        spec.settings.len()
    );
    let page = format!(
        "Hesiod describes this node at hesioddoc.readthedocs.io, under Node Reference, {}.",
        spec.name
    );
    [
        tool(
            parts::UPDATE,
            "Force update",
            Box::new(move |_| document.round.update(|r| *r += 1)),
        ),
        tool(
            parts::INFO,
            "Node information",
            Box::new(move |cx| Dialog::message(cx, spec.name, &about)),
        ),
        tool(
            parts::BOOKMARK,
            "Back up these settings",
            with(Settings::back_up),
        ),
        tool(
            parts::REVERT,
            "Swap with the backup",
            with(Settings::revert),
        ),
        tool(
            parts::LOAD,
            "Load settings",
            Box::new(move |cx| {
                if let Some(path) = cx.pick_path(&request(FileDialogMode::Open, "Load")) {
                    match std::fs::read_to_string(path) {
                        Ok(text) => load.read_text(&text),
                        Err(e) => Dialog::error(cx, &e.to_string()),
                    }
                }
            }),
        ),
        tool(
            parts::SAVE,
            "Save settings",
            Box::new(move |cx| {
                if let Some(path) = cx.pick_path(&request(FileDialogMode::Save, "Save"))
                    && let Err(e) = std::fs::write(path, save.to_text())
                {
                    Dialog::error(cx, &e.to_string());
                }
            }),
        ),
        tool(parts::RESET, "Reset to defaults", with(Settings::reset)),
        tool(
            parts::HELP,
            "Help",
            Box::new(move |cx| Dialog::message(cx, "Help", &help)),
        ),
        tool(
            parts::WEB,
            "Online documentation",
            Box::new(move |cx| Dialog::message(cx, "Online documentation", &page)),
        ),
    ]
}
