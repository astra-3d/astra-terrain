//! The panel on the right: the settings of the selected node, and what it made.
use super::defaults;
use super::design::{At, DOCK, Face, Sizes, Texts, category};
use super::document::{Control, Document, Settings};
use super::field::Value;
use super::library::{Kind, specs};
use super::nodes;
use super::parts::{Look, Paint, Pinned, Pins, Press, button};
use super::{Panels, close_button, eval, hold_button, icons, node_look};
use astra::layout::{Align, SizeHint};
use astra::reactive::{Memo, Signal, memo, signal, untrack};
use astra::render::{Border, GpuLayer};
use astra::ui::{Element, EventCx, MeasureCx, PaintCx, Role, Widget};
use astra::widgets::{
    ArrayEditor, Button, CheckBox, ColorPicker, ComboBox, CurveEditor, Dialog, Dynamic,
    FilePathField, Flex, GradientEditor, Icon, NumberField, PointEditor, RangeBar, ScrollArea,
    Slider, TextField, XYPad,
};
use astra::{Color, FileDialogMode, FileDialogRequest, Insets, Rect, Size};
use std::collections::BTreeSet;
use std::rc::Rc;

/// Height of the head with the node's name, of the row of actions and of the search field.
fn head(sizes: Sizes) -> f32 {
    if sizes.compact { 40. } else { 52. }
}
const PREVIEW: f32 = 188.;

/// Sections that are folded until someone opens them. They are about rare needs.
const FOLDED: [&str; 5] = [
    "Deposition Mode",
    "Directional Control",
    "Mask Definition",
    "Mixing",
    "Post-Processing",
];

pub fn panel(document: Document, panels: Panels, sizes: Sizes) -> Element {
    let folded = signal(BTreeSet::from(FOLDED));
    let query = signal(String::new());
    let changed = signal(false);
    let preview = panels.preview_open;
    let port = signal(0);
    let top = DOCK + head(sizes) + 32. + 8. + 26. + 8.;
    let foot = move || if preview.get() { PREVIEW } else { DOCK };
    let content = Dynamic::new(
        move || {
            let id = document.edited.get();
            let query = query.get().trim().to_lowercase();
            (id, folded.get(), query, changed.get())
        },
        move |(id, folds, query, changed)| {
            let settings = id.and_then(|id| document.settings(id));
            settings.map_or_else(
                || Flex::column().with([]),
                |settings| {
                    let filter = Filter {
                        query,
                        changed: *changed,
                        folds,
                    };
                    sheet(document, &settings, folded, &filter, sizes)
                },
            )
        },
    );
    let above = Dynamic::new(
        move || document.edited.get(),
        move |&id| {
            id.and_then(|id| Some((id, document.settings(id)?)))
                .map_or_else(nothing, |(_, settings)| about(document, &settings, sizes))
        },
    );
    Pins::layout()
        .at(
            |r| r,
            Paint::with(|pen| {
                let r = pen.rect();
                let panel = pen.styles.palette.anchors.surface;
                pen.fill(r, 0., panel);
                let strip = Rect::from_xywh(r.x(), r.y(), r.width(), DOCK);
                pen.dock(strip, "Details", icons::DETAILS, 118.);
            }),
        )
        .at(
            |r| Rect::from_xywh(r.x() + 94., r.y() + 4., 20., 20.),
            close_button("Close the details", panels.details_open),
        )
        .at(
            |r| Rect::from_xywh(r.max.x - 27., r.y() + 3., 22., 22.),
            hold_button(
                "Keep showing this node",
                icons::LOCK,
                document.held,
                move || document.edited.get_untracked(),
            ),
        )
        .at(
            move |r| Rect::from_xywh(r.x(), r.y() + DOCK, r.width(), head(sizes) + 32.),
            above,
        )
        .at(
            move |r| {
                let y = r.y() + DOCK + head(sizes) + 40.;
                Rect::from_xywh(r.x() + 8., y, r.width() - 16., 26.)
            },
            TextField::new(query)
                .placeholder("Search properties")
                .leading_icon(icons::SEARCH)
                .named("Search properties"),
        )
        .at(
            move |r| {
                let y = r.y() + DOCK + head(sizes) + 42.;
                Rect::from_xywh(r.max.x - 35., y, 22., 22.)
            },
            Press::new(
                "Only changed settings",
                Size::new(22., 22.),
                |pen, state| {
                    let r = pen.rect();
                    let ink = match (state.on, state.hovered) {
                        (true, _) => pen.tones.accent_text,
                        (_, true) => pen.bright(),
                        _ => pen.dim(),
                    };
                    pen.icon(icons::FILTER, r.center().x, r.center().y, 16., ink);
                },
                move |_| changed.update(|c| *c = !*c),
            )
            .on(changed)
            .tip(),
        )
        .at(
            move |r| {
                let bottom = r.max.y - foot() - 4.;
                Rect::new(r.x(), r.y() + top, r.max.x, bottom.max(r.y() + top))
            },
            ScrollArea::new().auto_hide().with(content),
        )
        .at(
            move |r| Rect::from_xywh(r.x(), r.max.y - foot() - 4., r.width(), 4.),
            Paint::with(|pen| {
                let r = pen.rect();
                let split = pen.tones.split;
                pen.fill(r, 0., split);
            }),
        )
        .at(
            move |r| Rect::from_xywh(r.x(), r.max.y - foot(), r.width(), foot()),
            preview_dock(document, preview, port),
        )
        .build()
}

fn nothing() -> Element {
    Paint::with(|pen| {
        let r = pen.rect();
        let dim = pen.dim();
        pen.text(
            r.x() + 14.,
            r.y() + 24.,
            "Select a node to see its settings.",
            Face::Ui,
            dim,
        );
    })
}

/// The node's name and place in the library, over the actions on its settings.
fn about(document: Document, settings: &Rc<Settings>, sizes: Sizes) -> Element {
    let spec = &specs()[settings.spec];
    let height = head(sizes);
    let mut top = Pins::layout().at(
        |r| r,
        Paint::with(move |pen| {
            let r = pen.rect();
            let look = category(spec.category);
            let (x, m) = (r.x(), r.y() + height / 2.);
            let (bright, dim, link) = (pen.bright(), pen.dim(), pen.tones.accent_text);
            pen.fill(Rect::from_xywh(x + 12., m - 15., 30., 30.), 4., look.title);
            pen.icon(node_look(spec.name).0, x + 27., m, 20., bright);
            pen.fit(
                x + 54.,
                m - 8.,
                r.width() - 66.,
                spec.name,
                Face::Subhead,
                bright,
            );
            let mut at = x + 54.;
            for (i, part) in spec.category.split('/').enumerate() {
                if i > 0 {
                    pen.icon(icons::RIGHT, at + 11., m + 10., 12., dim);
                    at += 22.;
                }
                let color = if i == 0 { link } else { dim };
                at += pen.text(at, m + 10., part, Face::Small, color);
            }
            let bar = Rect::from_xywh(x + 8., r.y() + height, r.width() - 16., 32.);
            let recess = pen.tones.recess;
            pen.fill(bar, 3., recess);
            for i in [2, 4, 7] {
                let (step, at) = action_spot(bar, i);
                pen.separator(at - (step + 12.) / 2., bar.center().y, 12.);
            }
        }),
    );
    for (i, tool) in tools(document, settings).into_iter().enumerate() {
        top = top.at(
            move |r| {
                let bar = Rect::from_xywh(r.x() + 8., r.y() + height, r.width() - 16., 32.);
                let x = action_spot(bar, i).1;
                Rect::from_xywh(x - 13., bar.y() + 3., 26., 26.)
            },
            tool,
        );
    }
    top.build()
}
/// The distance between actions and the middle of the one with this number.
fn action_spot(bar: Rect, i: usize) -> (f32, f32) {
    let step = (bar.width() - 34. - 3. * 12.) / 8.;
    let gaps = [2, 4, 7].iter().filter(|&&n| i >= n).count() as f32;
    let x = bar.x() + (17. + i as f32 * step + gaps * 12.).round();
    (step, x)
}

struct Filter<'a> {
    query: &'a str,
    changed: bool,
    folds: &'a BTreeSet<&'static str>,
}
impl Filter<'_> {
    fn on(&self) -> bool {
        self.changed || !self.query.is_empty()
    }
}

/// All settings in their sections.
fn sheet(
    document: Document,
    settings: &Rc<Settings>,
    folded: Signal<BTreeSet<&'static str>>,
    filter: &Filter<'_>,
    sizes: Sizes,
) -> Element {
    let spec = &specs()[settings.spec];
    let mut out: Vec<Element> = Vec::new();
    for (title, items) in sections(settings) {
        let items: Vec<Item> = items
            .into_iter()
            .filter(|(_, name, _)| {
                (filter.query.is_empty() || name.to_lowercase().contains(filter.query))
                    && (!filter.changed || untrack(|| settings.changed(name)))
            })
            .collect();
        if items.is_empty() {
            continue;
        }
        let open = filter.on() || !filter.folds.contains(title);
        out.push(section_head(title, open, folded, sizes));
        if open {
            let rows = items.into_iter().map(|(kind, name, control)| {
                let size = hint(document, spec.name, kind, name, control);
                row(spec.name, kind, name, control, settings, (sizes, size))
            });
            out.push(
                Flex::column()
                    .cross_align(Align::Fill)
                    .padding(Insets::symmetric(0., 2.))
                    .with(rows),
            );
        }
    }
    if out.is_empty() {
        let text = if filter.on() {
            "No matching settings"
        } else {
            "This node has no settings."
        };
        out.push(note(text));
    }
    if spec.name.starts_with("Export") {
        let file = settings.get("File");
        let name = spec.name;
        let export = Button::with_context("Export", move |cx| {
            // Without a file there is nothing to do but ask for one.
            if let Some(Control::File(path)) = file
                && path.get_untracked().as_os_str().is_empty()
            {
                let (kind, endings) = file_type(name);
                let request = FileDialogRequest {
                    title: "Export".into(),
                    mode: FileDialogMode::Save,
                    filters: vec![(kind.into(), endings.iter().map(|&e| e.into()).collect())],
                    ..Default::default()
                };
                match cx.pick_path(&request) {
                    Some(chosen) => path.set(chosen),
                    None => return,
                }
            }
            document.export.update(|e| *e += 1);
        });
        out.push(
            Flex::column()
                .cross_align(Align::Fill)
                .padding(Insets::uniform(10.))
                .with([export.primary().into()]),
        );
    }
    Flex::column().cross_align(Align::Fill).with(out)
}

/// What a node reads or writes, and the endings of its files.
fn file_type(node: &str) -> (&'static str, &'static [&'static str]) {
    match node {
        "ExportAsset" => ("Mesh", &["obj", "stl", "ply"]),
        "ExportCloudToPly" | "ExportPointsToPly" => ("Points", &["ply"]),
        "ExportCloud" | "ExportInstances" | "ExportPath" | "CloudFromCsv" | "PathFromCsv" => {
            ("Table", &["csv"])
        }
        "ExportWorld" => ("World", &["json"]),
        "ExportHeightmap" | "ImportHeightmap" => ("Heightmap", &["png", "raw", "r16"]),
        _ => ("Image", &["png"]),
    }
}

fn note(text: &'static str) -> Element {
    Pins::layout()
        .height(40.)
        .at(
            |r| r,
            Paint::with(move |pen| {
                let r = pen.rect();
                let dim = pen.dim();
                pen.text(r.x() + 14., r.center().y, text, Face::Ui, dim);
            }),
        )
        .build()
}

fn section_head(
    title: &'static str,
    open: bool,
    folded: Signal<BTreeSet<&'static str>>,
    sizes: Sizes,
) -> Element {
    let height = sizes.section;
    Pins::layout()
        .height(height)
        .at(
            |r| r,
            Press::new(
                title,
                Size::new(100., height),
                move |pen, state| {
                    let r = pen.rect();
                    let t = pen.tones;
                    let y = r.center().y;
                    let bar = Rect::from_xywh(r.x(), r.y(), r.width(), r.height() - 1.);
                    pen.fill(bar, 0., if state.hovered { t.hover } else { t.header });
                    let (ink, bright) = (pen.ink(), pen.bright());
                    let arrow = if open { icons::DOWN } else { icons::RIGHT };
                    pen.icon(arrow, r.x() + 15., y, 12., ink);
                    pen.text(r.x() + 30., y, title, Face::Strong, bright);
                },
                move |_| {
                    folded.update(|f| {
                        if !f.remove(title) {
                            f.insert(title);
                        }
                    });
                },
            )
            .on(open),
        )
        .build()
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

/// Where the value starts: the label takes its width, or half of a narrow panel.
fn split(r: Rect, sizes: Sizes) -> f32 {
    r.x() + sizes.label.min(r.width() * 0.52).round()
}
/// A setting with its name at the left, its editor at the right, and a button that puts the
/// default back when it was changed.
fn line(
    name: &'static str,
    editor: Element,
    trailing: f32,
    settings: &Rc<Settings>,
    (sizes, hint): (Sizes, Hint),
) -> Pinned {
    let back = settings.clone();
    let differs = {
        let settings = settings.clone();
        memo(move || settings.changed(name))
    };
    Pins::layout()
        .height(sizes.row)
        .at(
            |r| r,
            Paint::with(move |pen| {
                let r = pen.rect();
                let x = split(r, sizes);
                let (ink, rule) = (pen.ink(), pen.tones.rule);
                pen.fill(Rect::from_xywh(x, r.y(), 1., r.height()), 0., rule);
                let (inset, face) = if sizes.compact {
                    (10., Face::Small)
                } else {
                    (14., Face::Ui)
                };
                let room = x - r.x() - inset - 6.;
                let y = r.center().y;
                let name = label(name);
                let wide = pen.width(&name, face);
                pen.fit(r.x() + inset, y, room, &name, face, ink);
                // What the number means in the world, if there is room for it.
                if let Some(text) = hint.and_then(|h| h.get())
                    && wide + 8. + pen.width(&text, Face::Small) <= room
                {
                    let dim = pen.dim();
                    pen.text_at(At::End, x - 8., y, &text, Face::Small, dim);
                }
            }),
        )
        .at(
            move |r| {
                let x = split(r, sizes) + 8.;
                Rect::from_xywh(x, r.center().y - 11., r.max.x - 28. - trailing - x, 22.)
            },
            editor,
        )
        .at(
            |r| Rect::from_xywh(r.max.x - 24., r.center().y - 10., 20., 20.),
            Press::new(
                format!("Reset {name}"),
                Size::new(20., 20.),
                move |pen, state| {
                    if !state.disabled {
                        let r = pen.rect();
                        let ink = if state.hovered {
                            pen.bright()
                        } else {
                            pen.dim()
                        };
                        pen.icon(icons::RESET, r.center().x, r.center().y, 16., ink);
                    }
                },
                move |_| back.reset_one(name),
            )
            .disabled(memo(move || !differs.get())),
        )
}
/// A setting's size in the world, for numbers that have one.
type Hint = Option<Memo<Option<String>>>;
fn hint(
    document: Document,
    node: &'static str,
    kind: Kind,
    name: &'static str,
    control: Control,
) -> Hint {
    let Control::Number(value) = control else {
        return None;
    };
    untrack(|| document.world().measure(node, kind, name, value.get()))?;
    Some(memo(move || {
        document.world().measure(node, kind, name, value.get())
    }))
}
/// Names from the library read like words.
fn label(name: &str) -> String {
    let words = name.replace('_', " ");
    let mut letters = words.chars();
    let first = letters.next().map(|c| c.to_uppercase().to_string());
    first.unwrap_or_default() + letters.as_str()
}

/// An editor for places on the map, which is square, below its caption.
fn on_map(editor: impl Into<Element>, sizes: Sizes) -> Element {
    const CAPTION: f32 = 22.;
    let side = if sizes.compact { 260. } else { 304. };
    Pins::layout()
        .height(side + CAPTION)
        .at(
            |r| {
                let width = r.width().min(r.height() - CAPTION);
                Rect::from_xywh(r.center().x - width / 2., r.y(), width, width + CAPTION)
            },
            editor,
        )
        .build()
}
/// An editor that needs the whole width.
fn block(editor: impl Into<Element>) -> Element {
    Flex::column()
        .cross_align(Align::Fill)
        .padding(Insets::symmetric(12., 4.))
        .with([editor.into()])
}

fn row(
    node: &'static str,
    kind: Kind,
    name: &'static str,
    control: Control,
    settings: &Rc<Settings>,
    sizes: (Sizes, Hint),
) -> Element {
    let line = |editor: Element| line(name, editor, 0., settings, sizes).build();
    match control {
        Control::Flag(on) => {
            line(Element::from(CheckBox::new("", on)).named_by(move || name.into()))
        }
        Control::File(path) => {
            // Nodes that read a file ask for one that is there.
            let mode = if node.starts_with("Export") {
                FileDialogMode::Save
            } else {
                FileDialogMode::Open
            };
            let (kind, endings) = file_type(node);
            block(
                FilePathField::new(name, path)
                    .mode(mode)
                    .filter(kind, endings),
            )
        }
        Control::Place(at) => block(XYPad::new(name, at)),
        Control::Points(points) => block(on_map(PointEditor::new(name, points), sizes.0)),
        Control::Curve(curve) => block(CurveEditor::new(name, curve)),
        Control::Color(color) => block(ColorPicker::new(name, color)),
        Control::Gradient(gradient) => {
            let stop = signal(0);
            block(Flex::column().cross_align(Align::Fill).spacing(4.).with([
                GradientEditor::new(name, gradient).selection(stop).into(),
                ColorPicker::for_stop("Color of the stop", gradient, stop).into(),
            ]))
        }
        Control::Canvas(strokes) => {
            let (brush, size) = (signal(0.6), signal(3.));
            block(
                Flex::column().cross_align(Align::Fill).spacing(4.).with([
                    on_map(
                        ArrayEditor::new(name, strokes)
                            .brush(brush)
                            .brush_size(size)
                            .square(),
                        sizes.0,
                    ),
                    Slider::new("Brush height", brush, 0.0..=1.)
                        .precision(2)
                        .into(),
                    Slider::new("Brush size", size, 1.0..=12.)
                        .precision(0)
                        .step(1.)
                        .into(),
                    Button::new("Clear", move || {
                        strokes.update(|s| s.as_flattened_mut().fill(0.))
                    })
                    .into(),
                ]),
            )
        }
        Control::Number(value) => {
            let (_, range, decimals) = defaults::number(node, kind, name);
            if kind == Kind::Seed {
                return seed(name, value, range, settings, sizes);
            }
            let unit = if name.to_lowercase().contains("angle") {
                "°"
            } else {
                ""
            };
            let slider = Slider::new(name, value, range)
                .precision(decimals)
                .unit(unit)
                .unlabelled();
            line(if decimals == 0 {
                slider.step(1.).into()
            } else {
                slider.into()
            })
        }
        Control::Range(value) => block(RangeBar::new(name, value, 0.0..=1.)),
        Control::Text(value) => line(TextField::new(value).placeholder("None").named(name).into()),
        Control::Choice(value) => {
            let options: Vec<String> = if name == "mask_type" {
                ["Elevation", "Elevation mid-range", "Gradient norm"]
                    .map(str::to_owned)
                    .into()
            } else {
                nodes::options(node, name)
                    .iter()
                    .map(|&o| o.to_owned())
                    .collect()
            };
            line(ComboBox::new(options, value).named(name).into())
        }
    }
}

/// A seed has a button that throws another one.
fn seed(
    name: &'static str,
    value: Signal<f64>,
    range: std::ops::RangeInclusive<f64>,
    settings: &Rc<Settings>,
    sizes: (Sizes, Hint),
) -> Element {
    let field = NumberField::new(name, value, range)
        .precision(0)
        .step(1.)
        .unlabelled();
    let roll = Press::new(
        "Another seed",
        Size::new(24., 22.),
        |pen, state| {
            let r = pen.rect();
            let (t, p) = (pen.tones, pen.styles.palette);
            let (fill, edge) = if state.hovered {
                (t.hover, t.hover_border)
            } else {
                (t.button, p.field_border)
            };
            pen.frame(r, 3., fill, edge);
            let ink = pen.ink();
            pen.icon(icons::DICE, r.center().x, r.center().y, 16., ink);
        },
        move |_| value.update(|v| *v = f64::from(scatter(*v as u32) % 10_000)),
    );
    line(name, field.into(), 28., settings, sizes)
        .at(
            |r| Rect::from_xywh(r.max.x - 52., r.center().y - 11., 24., 22.),
            roll.tip(),
        )
        .build()
}
/// A number that looks unrelated to the one before.
fn scatter(v: u32) -> u32 {
    let v = (v ^ 0x9E37_79B9).wrapping_mul(0x85EB_CA6B);
    (v ^ (v >> 13)).wrapping_mul(0xC2B2_AE35) >> 8
}

/// What the node made: a picture of one of its outputs, and how its values are spread.
fn preview_dock(document: Document, open: Signal<bool>, port: Signal<usize>) -> Element {
    let ports = memo(move || {
        let graph = document.graph.get();
        let node = document.edited.get().and_then(|id| graph.node(id));
        let outputs = node.map_or(&[][..], |n| &n.outputs);
        outputs.iter().map(|p| p.label.clone()).collect::<Vec<_>>()
    });
    let value = memo(move || {
        let id = document.edited.get()?;
        let port = port.get();
        document.results.with(|all| {
            let made = all.get(&id)?;
            Some(Shown(
                made.outputs.get(port).or(made.outputs.first())?.clone()?,
            ))
        })
    });
    let hidden = |r: Rect| Rect::from_xywh(r.x(), r.max.y, 0., 0.);
    let when = move |r: Rect, spot: Rect| if open.get() { spot } else { hidden(r) };
    Pins::layout()
        .at(
            |r| r,
            Paint::with(move |pen| {
                let r = pen.rect();
                let panel = pen.styles.palette.anchors.surface;
                pen.fill(r, 0., panel);
            }),
        )
        .at(
            |r| Rect::from_xywh(r.x(), r.y(), r.width(), DOCK),
            Press::new(
                "Node Preview",
                Size::new(158., DOCK),
                move |pen, state| {
                    let r = pen.rect();
                    pen.dock(r, "Node Preview", icons::PICTURE, 158.);
                    if !state.on {
                        // Without the line that marks an open tab.
                        let panel = pen.styles.palette.anchors.surface;
                        pen.fill(Rect::from_xywh(r.x() + 2., r.y(), 154., 2.), 0., panel);
                    }
                    let ink = if state.hovered {
                        pen.bright()
                    } else {
                        pen.dim()
                    };
                    let arrow = if state.on { icons::DOWN } else { icons::UP };
                    pen.icon(arrow, r.x() + 144., r.center().y, 12., ink);
                },
                move |_| open.update(|v| *v = !*v),
            )
            .on(open),
        )
        .at(
            move |r| when(r, Rect::from_xywh(r.x() + 12., r.y() + 41., 134., 134.)),
            Element::new(Picture { value, made: None }),
        )
        .at(
            move |r| {
                let spot = Rect::from_xywh(r.x() + 158., r.y() + 42., r.width() - 172., 22.);
                when(r, spot)
            },
            ComboBox::new(ports, port).named("Output"),
        )
        .at(
            move |r| {
                when(
                    r,
                    Rect::new(r.x() + 158., r.y() + 74., r.max.x - 14., r.max.y),
                )
            },
            Element::new(Histogram {
                value,
                bins: None,
                texts: Texts::default(),
            }),
        )
        .build()
}

/// An output, equal only to itself.
#[derive(Clone)]
struct Shown(Value);
impl PartialEq for Shown {
    fn eq(&self, other: &Self) -> bool {
        self.0.same(&other.0)
    }
}
type Output = astra::reactive::Memo<Option<Shown>>;

struct Picture {
    value: Output,
    made: Option<(Shown, GpuLayer)>,
}
impl Widget for Picture {
    fn measure(&mut self, _: &mut MeasureCx<'_>) -> SizeHint {
        SizeHint::default()
    }
    fn paint(&mut self, cx: &mut PaintCx<'_>) {
        let r = cx.rect();
        if r.is_empty() {
            return;
        }
        let styles = cx.styles();
        let edge = Border::new(1., styles.palette.field_border);
        cx.list()
            .rounded_rect(r, 2., styles.palette.field, Some(edge));
        let value = self.value.get();
        if self.made.as_ref().map(|m| &m.0) != value.as_ref() {
            self.made = value.map(|v| {
                let picture = eval::picture(&v.0);
                (v, picture)
            });
        }
        if let Some((_, picture)) = &self.made {
            cx.list().layer(r.inflate(-1., -1.), picture.clone());
        }
    }
    fn role(&self) -> Role {
        Role::Image
    }
    fn label(&self) -> Option<String> {
        Some("Picture of the output".into())
    }
}

struct Histogram {
    value: Output,
    /// Shares of the most common value, as many as there is room for, and the range.
    bins: Option<(Shown, Vec<f32>, (f32, f32))>,
    texts: Texts,
}
impl Histogram {
    /// Pixels from one bar to the next, which leaves a gap of one.
    const PITCH: f32 = 3.;
    fn count(field: &super::field::Field, room: usize) -> (Vec<f32>, (f32, f32)) {
        let (low, high) = field.range();
        let span = (high - low).max(1e-9);
        let mut bins = vec![0_u32; room.max(1)];
        // Enough values for a picture of this size.
        let step = (field.data.len() / 40_000).max(1);
        for v in field.data.iter().step_by(step) {
            let i = ((v - low) / span * room as f32) as usize;
            bins[i.min(room.max(1) - 1)] += 1;
        }
        let most = bins.iter().copied().max().unwrap_or(1).max(1) as f32;
        // The square root keeps rare values visible beside a common one.
        let shares = bins.iter().map(|&b| (b as f32 / most).sqrt()).collect();
        (shares, (low, high))
    }
}
impl Widget for Histogram {
    fn paint(&mut self, cx: &mut PaintCx<'_>) {
        let r = cx.rect();
        if r.is_empty() {
            return;
        }
        let value = self.value.get();
        let room = ((r.width() - 3.) / Self::PITCH) as usize;
        if self.bins.as_ref().map(|b| (&b.0, b.1.len())) != value.as_ref().map(|v| (v, room)) {
            self.bins = value.and_then(|v| {
                let (bins, range) = Self::count(v.0.height()?, room);
                Some((v, bins, range))
            });
        }
        let mut pen = super::design::Pen::new(cx, &mut self.texts);
        let (dim, rule) = (pen.dim(), pen.tones.rule);
        let p = pen.styles.palette;
        pen.text(r.x(), r.y() + 10., "Histogram", Face::Small, dim);
        let plot = Rect::from_xywh(r.x(), r.y() + 24., r.width(), 56.);
        pen.frame(plot, 2., p.field, p.field_border);
        for i in 1..4 {
            let x = (plot.x() + i as f32 * plot.width() / 4.).round();
            pen.fill(Rect::from_xywh(x, plot.y() + 1., 1., 54.), 0., rule);
        }
        let Some((_, bins, (low, high))) = &self.bins else {
            return;
        };
        for (i, share) in bins.iter().enumerate() {
            let h = (share * 50.).round();
            let x = plot.x() + 2. + i as f32 * Self::PITCH;
            let bar = Rect::from_xywh(x, plot.max.y - 1. - h, Self::PITCH - 1., h);
            pen.fill(bar, 0., Color::from_hex(0x83B5D9));
        }
        let y = plot.max.y + 15.;
        pen.text(r.x(), y, &format!("{low:.2}"), Face::Small, dim);
        pen.text_at(At::End, r.max.x, y, &format!("{high:.2}"), Face::Small, dim);
    }
    fn role(&self) -> Role {
        Role::Image
    }
    fn label(&self) -> Option<String> {
        Some("Histogram of the output".into())
    }
}

fn tools(document: Document, settings: &Rc<Settings>) -> [Element; 9] {
    let spec = &specs()[settings.spec];
    let tool = |icon: Icon, name: &str, action: Box<dyn FnMut(&mut EventCx<'_>)>| {
        button(
            name,
            icon,
            "",
            false,
            Look::Bare,
            Size::new(26., 26.),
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
         Drag a number to change it, or click it to type a value.",
        super::library::about(spec.name),
        spec.settings.len()
    );
    let page = format!(
        "Hesiod describes this node at hesioddoc.readthedocs.io, under Node Reference, {}.",
        spec.name
    );
    [
        tool(
            icons::COMPUTE,
            "Force update",
            Box::new(move |_| document.round.update(|r| *r += 1)),
        ),
        tool(
            icons::INFO,
            "Node information",
            Box::new(move |cx| Dialog::message(cx, spec.name, &about)),
        ),
        tool(
            icons::BACKUP,
            "Back up these settings",
            with(Settings::back_up),
        ),
        tool(
            icons::SWITCH,
            "Swap with the backup",
            with(Settings::revert),
        ),
        tool(
            icons::OPEN,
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
            icons::SAVE,
            "Save settings",
            Box::new(move |cx| {
                if let Some(path) = cx.pick_path(&request(FileDialogMode::Save, "Save"))
                    && let Err(e) = std::fs::write(path, save.to_text())
                {
                    Dialog::error(cx, &e.to_string());
                }
            }),
        ),
        tool(icons::RESET, "Reset to defaults", with(Settings::reset)),
        tool(
            icons::HELP,
            "Help",
            Box::new(move |cx| Dialog::message(cx, "Help", &help)),
        ),
        tool(
            icons::BOOK,
            "Online documentation",
            Box::new(move |cx| Dialog::message(cx, "Online documentation", &page)),
        ),
    ]
}
