//! A working replica of Hesiod's main window, built from Astra's public API in its
//! reference look and laid out from measurements of a public screenshot (see
//! `docs/hesiod-gui-reference.md`). The interface is the point: the terrain nodes compute
//! with Astra's own simple algorithms, not with Hesiod's.
mod document;
mod eval;
mod field;
mod library;
mod overlay;
mod parts;
mod properties;
mod viewer;

use astra::canvas::Camera;
use astra::layout::{Axis, SizeHint};
use astra::nodegraph::{Edit, GraphEditor};
use astra::reactive::{Signal, memo, signal};
use astra::render::{Border, DisplayList};
use astra::ui::{ArrangeCx, Element, Event, EventCx, PaintCx, Propagation, Role, Widget};
use astra::widgets::{
    Button, Dialog, Dropdown, Icon, Label, Menu, MenuEntry, Painter, SearchPalette, TextCache,
    TextField, TreeView,
};
use astra::{Color, CornerRadii, FileDialogMode, FileDialogRequest, FontWeight, Point, Rect, Size};
use document::{DUNES, Document, EROSION, RESOLUTIONS, TEXTURED};
use eval::{Job, Worker};
use parts::{Grip, Pins, Press, centred, colour};
use std::collections::BTreeSet;
use viewer::Options;

/// Panels, as the user sized and hid them.
#[derive(Clone, Copy)]
struct Panels {
    /// Width of the node library and of the settings, and the viewer's height.
    library: Signal<f32>,
    settings: Signal<f32>,
    viewer: Signal<f32>,
    library_open: Signal<bool>,
    settings_open: Signal<bool>,
    viewer_open: Signal<bool>,
    render: Signal<bool>,
}
const TOP: f32 = 30.;
const TAB: f32 = 26.;
/// From the bottom of the window to the line above the status bar.
const FOOT: f32 = 25.;

/// The areas of the window.
struct Areas {
    library: Rect,
    viewer: Rect,
    graph: Rect,
    settings: Rect,
}
impl Areas {
    fn new(window: Rect, p: Panels) -> Self {
        let bottom = window.max.y - FOOT;
        let library = if p.library_open.get() {
            p.library.get()
        } else {
            0.
        };
        let settings = if p.settings_open.get() {
            p.settings.get()
        } else {
            0.
        };
        let left = window.x() + TAB + library + 2.;
        let right = (window.max.x - settings).max(left + 120.);
        let split = if p.viewer_open.get() {
            (TOP + p.viewer.get()).clamp(TOP + 60., (bottom - 80.).max(TOP + 60.))
        } else {
            TOP
        };
        Self {
            library: Rect::new(window.x() + TAB, TOP, left - 1., bottom),
            viewer: Rect::new(left, TOP, right - 1., split),
            graph: Rect::new(left, split + 1., right - 1., bottom),
            settings: Rect::new(right, TOP, window.max.x - 3., bottom),
        }
    }
}

/// The window: paints the lines between panels, places them, and keeps the results of
/// the graph up to date.
struct Window {
    document: Document,
    panels: Panels,
    worker: Worker,
    sent: Option<Job>,
    /// The number of the last job, and when it was sent, until its results are here.
    waiting: Option<(u64, std::time::Instant)>,
    /// Wait for results instead of showing the interface without them, for screenshots.
    patient: bool,
}
impl Widget for Window {
    fn arrange(&mut self, cx: &mut ArrangeCx<'_>) {
        let window = cx.rect();
        let a = Areas::new(window, self.panels);
        let grip = |x: f32| Rect::new(x - 3., TOP, x + 3., a.graph.max.y);
        let hidden = Rect::from_xywh(window.max.x, window.max.y, 0., 0.);
        let when = |on: Signal<bool>, r| if on.get() { r } else { hidden };
        let p = self.panels;
        let spots = [
            Rect::from_xywh(window.x(), window.y(), window.width(), 26.),
            Rect::from_xywh(window.x() + 2., TOP - 1., 24., 113.),
            when(p.library_open, a.library),
            when(p.viewer_open, a.viewer),
            a.graph,
            when(p.settings_open, a.settings),
            Rect::from_xywh(window.x(), window.max.y - 22., window.width(), 21.),
            when(p.library_open, grip(a.library.max.x)),
            when(p.settings_open, grip(a.settings.x())),
            when(
                p.viewer_open,
                Rect::new(
                    a.viewer.x(),
                    a.viewer.max.y - 3.,
                    a.viewer.max.x,
                    a.viewer.max.y + 3.,
                ),
            ),
        ];
        for (i, spot) in spots.into_iter().enumerate() {
            cx.place_child(i, spot);
        }
    }
    fn paint(&mut self, cx: &mut PaintCx<'_>) {
        let job = self.document.job();
        if self.sent.as_ref() != Some(&job) {
            let serial = self.worker.send(job.clone());
            self.sent = Some(job);
            self.waiting = Some((serial, std::time::Instant::now()));
        }
        if self.waiting.is_some() {
            cx.request_animation();
        }
        let window = cx.rect();
        let a = Areas::new(window, self.panels);
        let list = cx.list();
        list.fill_rect(window, colour::SURFACE);
        let line = Border::new(1., colour::LINE);
        let across = |y: f32| Rect::from_xywh(window.x() + 3., y, window.width() - 6., 1.);
        list.stroke_rounded_rect(
            Rect::from_xywh(window.x(), window.y(), window.width(), 27.),
            3.,
            line,
        );
        list.fill_rect(across(29.), colour::LINE);
        list.fill_rect(across(window.max.y - FOOT), colour::LINE);
        list.stroke_rounded_rect(
            Rect::from_xywh(window.x(), window.max.y - 22., window.width(), 22.),
            3.,
            line,
        );
        let down = |x: f32| Rect::new(x, TOP, x + 1., a.graph.max.y);
        list.fill_rect(down(window.x() + TAB), colour::LINE);
        if self.panels.settings_open.get() {
            list.fill_rect(down(a.settings.x() - 1.), colour::LINE);
        }
        if self.panels.viewer_open.get() {
            list.fill_rect(
                Rect::new(a.viewer.x(), a.viewer.max.y, a.viewer.max.x, a.graph.y()),
                colour::LINE,
            );
        }
    }
    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Propagation {
        let Event::AnimationFrame { .. } = event else {
            return Propagation::Continue;
        };
        let Some((serial, since)) = self.waiting else {
            return Propagation::Continue;
        };
        let document = self.document;
        document.progress.set_if_changed(0.5);
        loop {
            let update = if self.patient {
                self.worker.updates.recv().ok()
            } else {
                self.worker.updates.try_recv().ok()
            };
            let Some(update) = update else { break };
            document.results.set(update.results);
            if update.done && update.serial == serial {
                self.waiting = None;
                document.progress.set(0.);
                let count = document.graph.get_untracked().nodes().len();
                document.status.set(format!(
                    "Computed {count} nodes in {:.2} s",
                    since.elapsed().as_secs_f32()
                ));
                break;
            }
        }
        if self.waiting.is_some() {
            cx.request_animation();
        }
        Propagation::Continue
    }
}

/// `patient` waits for the terrain before the second frame, for screenshots and tests.
pub fn root(patient: bool) -> Element {
    let document = Document::new();
    let options = Options::new();
    let panels = Panels {
        library: signal(257.),
        settings: signal(362.),
        viewer: signal(480.),
        library_open: signal(true),
        settings_open: signal(true),
        viewer_open: signal(true),
        render: signal(false),
    };
    let window = Window {
        document,
        panels,
        worker: Worker::start(),
        sent: None,
        waiting: None,
        patient,
    };
    Element::new(window).children([
        menu_bar(document, panels),
        Press::new("graph", Size::new(24., 113.), tab(), move |_| {
            panels.library_open.update(|v| *v = !*v)
        })
        .into(),
        library_panel(document),
        viewer_panel(document, options, panels),
        graph_panel(document, panels),
        properties::panel(document),
        status_bar(document),
        Grip::new(Axis::Horizontal, panels.library, true, (180., 480.)).into(),
        Grip::new(Axis::Horizontal, panels.settings, false, (330., 640.)).into(),
        Grip::new(Axis::Vertical, panels.viewer, true, (60., 4000.)).into(),
    ])
}

fn tab() -> impl FnMut(&mut PaintCx<'_>, parts::State) {
    let mut text = TextCache::default();
    move |cx, _| {
        let r = cx.rect();
        let radii = CornerRadii {
            top_left: 4.,
            bottom_left: 4.,
            ..CornerRadii::ZERO
        };
        cx.list().fill_rounded_rect(r, radii, colour::LINE);
        let style = cx.styles().theme.typography.body.clone();
        let layout = text.get(cx.fonts(), "graph", &style);
        let size = layout.size();
        let at = Point::new(
            (r.center().x - size.height / 2.).round() - 1.,
            (r.center().y + size.width / 2.).round(),
        );
        cx.list().text_upward(at, &layout, colour::TEXT);
    }
}

fn file(mode: FileDialogMode, title: &str, kind: &str, extension: &str) -> FileDialogRequest {
    FileDialogRequest {
        title: title.into(),
        mode,
        filters: vec![(kind.into(), vec![extension.into()])],
        ..Default::default()
    }
}

fn menu_bar(document: Document, panels: Panels) -> Element {
    let item = |title: &str, f: Box<dyn Fn(&mut EventCx<'_>)>| {
        MenuEntry::item(title, None::<Icon>, move |cx| f(cx))
    };
    let project = move || {
        Dropdown::new(vec![
            item("New", Box::new(move |_| document.clear())),
            item(
                "Open…",
                Box::new(move |cx| {
                    let request = file(FileDialogMode::Open, "Open project", "Project", "astra");
                    let Some(path) = cx.pick_path(&request) else {
                        return;
                    };
                    let read = std::fs::read_to_string(path).map_err(|e| e.to_string());
                    if let Err(e) =
                        read.and_then(|text| document.read_text(&text).map_err(String::from))
                    {
                        Dialog::error(cx, &e);
                    }
                }),
            ),
            item(
                "Save as…",
                Box::new(move |cx| {
                    let request = file(FileDialogMode::Save, "Save project", "Project", "astra");
                    let Some(text) = document.to_text() else {
                        return Dialog::message(cx, "Save project", "The graph is empty.");
                    };
                    if let Some(path) = cx.pick_path(&request)
                        && let Err(e) = std::fs::write(path, text)
                    {
                        Dialog::error(cx, &e.to_string());
                    }
                }),
            ),
            MenuEntry::separator(),
            item(
                "Export heightmap…",
                Box::new(move |cx| {
                    let request = file(FileDialogMode::Save, "Export heightmap", "PNG", "png");
                    let height = astra::reactive::untrack(|| document.layer(1));
                    let Some(field) = height.as_ref().and_then(field::Value::height) else {
                        let text = "The viewer shows no heightmap to export.";
                        return Dialog::message(cx, "Export heightmap", text);
                    };
                    if let Some(path) = cx.pick_path(&request)
                        && let Err(e) = field.write_png(&path)
                    {
                        Dialog::error(cx, &e);
                    }
                }),
            ),
        ])
    };
    let examples = move || {
        let example = |name: &str, example: &'static document::Example| {
            item(name, Box::new(move |_| document.load(example)))
        };
        Dropdown::new(vec![
            MenuEntry::heading("Examples"),
            example("Hydraulic erosion", &EROSION),
            example("Textured mountain with a lake", &TEXTURED),
            example("Dunes", &DUNES),
        ])
    };
    let graph = move || {
        let can = |on: bool, entry: MenuEntry| entry.disabled(!on);
        let (undo, redo) = astra::reactive::untrack(|| (document.can_undo(), document.can_redo()));
        Dropdown::new(vec![
            can(
                undo,
                item("Undo", Box::new(move |_| document.apply(Edit::Undo))),
            ),
            can(
                redo,
                item("Redo", Box::new(move |_| document.apply(Edit::Redo))),
            ),
            MenuEntry::separator(),
            item("Add node…", Box::new(move |cx| add_node(cx, document))),
            item("Select all", Box::new(move |_| document.select_all())),
            item(
                "Fit to content",
                Box::new(move |_| document.camera.set(None)),
            ),
            item(
                "Compute again",
                Box::new(move |_| document.round.update(|r| *r += 1)),
            ),
        ])
    };
    let view = move || {
        let toggle = |name: &str, on: Signal<bool>| {
            item(name, Box::new(move |_| on.update(|v| *v = !*v))).selected(on.get_untracked())
        };
        Dropdown::new(vec![
            toggle("Node library", panels.library_open),
            toggle("3D viewer", panels.viewer_open),
            toggle("Node settings", panels.settings_open),
            toggle("Render settings", panels.render),
            MenuEntry::separator(),
            toggle("Straight links", document.straight),
        ])
    };
    // Where each title starts in the reference, and how wide its area is.
    let menus: [(&str, f32, f32, Menu); 4] = [
        ("File", 43., 21., Menu::dropdown("File", project)),
        ("Project", 78., 41., Menu::dropdown("Project", examples)),
        ("Graph", 134., 37., Menu::dropdown("Graph", graph)),
        ("View", 185., 29., Menu::dropdown("View", view)),
    ];
    let mut bar = Pins::layout().at(
        |r| Rect::from_xywh(r.x() + 13., r.y() + 4., 16., 16.),
        Painter::new(SizeHint::default(), logo),
    );
    for (name, x, width, menu) in menus {
        let mut texts = [TextCache::default(), TextCache::default()];
        let press = Press::new(
            name,
            Size::new(width, 22.),
            move |cx, state| {
                let r = cx.rect();
                if state.hovered || state.pressed {
                    let fill = cx.styles().palette.raised_hover;
                    cx.list().fill_rounded_rect(r.inflate(4., -1.), 3., fill);
                }
                let style = cx.styles().theme.typography.body.clone();
                let first = texts[1].get(cx.fonts(), &name[..1], &style).size().width;
                let layout = texts[0].get(cx.fonts(), name, &style);
                let top = r.y() + 16. - layout.first_baseline() - 0.5;
                cx.list()
                    .text(Point::new(r.x(), top.round()), &layout, colour::TEXT);
                cx.list().fill_rect(
                    Rect::from_xywh(r.x(), r.y() + 17., first.round(), 1.),
                    colour::TEXT,
                );
            },
            move |cx| {
                let r = cx.rect();
                menu.open(cx, r);
            },
        );
        bar = bar.at(
            move |r| Rect::from_xywh(r.x() + x, r.y() + 1., width, 22.),
            press,
        );
    }
    bar.build()
}

/// A mark of our own: peaks in a disc.
fn logo(list: &mut DisplayList, r: Rect) {
    list.push_rounded_clip(r, r.width() / 2.);
    list.fill_rect(r, Color::from_hex(0xC9C9C9));
    let at = |x: f32, y: f32| Point::new(r.x() + x, r.y() + y);
    for (y, shade) in [(8., 0x8A8A8A), (11.5, 0x4A4A4A)] {
        let points = [
            at(-1., y + 3.),
            at(4., y - 1.5),
            at(8., y + 1.5),
            at(11., y - 0.5),
            at(17., y + 3.),
        ];
        list.polyline(&points, 4.2, Color::from_hex(shade));
    }
    list.pop_clip();
}

fn add_node(cx: &mut EventCx<'_>, document: Document) {
    let items = library::specs()
        .iter()
        .map(|s| (s.category.to_owned(), s.name.to_owned()))
        .collect();
    SearchPalette::open_tree(cx, "Add node", items, move |i| {
        if let Some((_, camera)) = document.view.get_untracked() {
            document.add(i, camera.center);
        }
    });
}

fn library_panel(document: Document) -> Element {
    let items = library::tree();
    let folded = signal(BTreeSet::new());
    let query = signal(String::new());
    let all = TreeView::branches(&items);
    let find = {
        let items = items.clone();
        move |path: &[usize]| -> Option<usize> {
            let (first, rest) = path.split_first()?;
            let item = rest
                .iter()
                .try_fold(items.get(*first)?, |item, &i| item.children().get(i))?;
            library::find(item.text())
        }
    };
    let add = find.clone();
    let tree = TreeView::new(items, folded)
        .named("Node library")
        .filter(query)
        .on_activate(move |_, path| {
            if let (Some(spec), Some((_, camera))) = (add(path), document.view.get_untracked()) {
                document.add(spec, camera.center);
            }
        })
        .on_drop(move |_, path, at| {
            if let (Some(spec), Some((rect, camera))) = (find(path), document.view.get_untracked())
                && rect.contains(at)
            {
                document.add(spec, camera.world(rect, at));
            }
        });
    let frame = Painter::new(SizeHint::default(), |list, r| {
        list.stroke_rounded_rect(r, 3., Border::new(1., colour::LINE));
    });
    Pins::layout()
        .at(
            |r| Rect::new(r.x() + 5., r.y() + 4., r.max.x - 5., r.y() + 30.),
            TextField::new(query)
                .placeholder("Search nodes...")
                .named("Search nodes"),
        )
        .at(
            |r| Rect::new(r.x() + 5., r.y() + 34., r.max.x - 5., r.max.y - 33.),
            frame,
        )
        .at(
            |r| Rect::new(r.x() + 6., r.y() + 35., r.max.x - 6., r.max.y - 34.),
            astra::widgets::ScrollArea::new().with(tree),
        )
        .at(
            |r| Rect::new(r.x() + 5., r.max.y - 28., r.center().x - 1.5, r.max.y - 3.),
            Button::new("Expand all", move || folded.set(BTreeSet::new())),
        )
        .at(
            |r| {
                Rect::new(
                    r.center().x + 2.5,
                    r.max.y - 28.,
                    r.max.x - 5.,
                    r.max.y - 3.,
                )
            },
            Button::new("Fold all", move || folded.set(all.clone())),
        )
        .build()
}

fn viewer_panel(document: Document, options: Options, panels: Panels) -> Element {
    let open = panels.render;
    let mut title = TextCache::default();
    let strip = Press::new(
        "Viewer Type",
        Size::new(0., 20.),
        move |cx, _| {
            let r = cx.rect();
            cx.list()
                .horizontal_gradient(r, Color::from_hex(0x3A3A3A), Color::from_hex(0x2D2D2D));
            let mut style = cx.styles().theme.typography.body.clone();
            style.size = 11.5;
            let layout = title.get(cx.fonts(), "Viewer Type", &style);
            let y = r.center().y - layout.size().height / 2.;
            cx.list()
                .text(Point::new(r.x() + 11., y.round()), &layout, colour::TEXT);
        },
        move |cx| {
            let anchor = cx.rect();
            let normals = options.normals.get_untracked();
            Dropdown::new(vec![
                MenuEntry::item("Shaded", None::<Icon>, move |_| options.normals.set(false))
                    .selected(!normals),
                MenuEntry::item("Normals", None::<Icon>, move |_| options.normals.set(true))
                    .selected(normals),
            ])
            .open_at(cx, Rect::from_xywh(anchor.x() + 8., anchor.y(), 90., 20.));
        },
    );
    Pins::layout()
        .at(|r| r, viewer::viewer(document, options))
        .at(|r| Rect::from_xywh(r.x(), r.y(), r.width(), 20.), strip)
        .at(
            |r| Rect::from_xywh(r.max.x - 228., r.max.y - 234., 218., 225.),
            overlay::layer_panel(document),
        )
        .at(
            move |r| {
                let bottom = if open.get() { r.max.y } else { r.y() + 39. };
                Rect::new(
                    r.x() + 10.,
                    r.y() + 20.,
                    r.x() + 295.,
                    bottom.max(r.y() + 39.),
                )
            },
            overlay::render_panel(options, open),
        )
        .build()
}

fn graph_panel(document: Document, panels: Panels) -> Element {
    let editor = GraphEditor::new(
        document.graph,
        document.camera,
        document.selection,
        move |list, node, rect| {
            let picture = document
                .results
                .with(|r| r.get(&node.id).and_then(|c| c.picture.clone()));
            if let Some(picture) = picture {
                list.layer(rect, picture);
            }
        },
        move |edit| document.apply(edit),
    )
    .node_types(library::node_types())
    .colors(library::color)
    .straight_links(document.straight)
    .pinned(document.pinned)
    .view(document.view)
    .reserve_sides(46.)
    .history(
        memo(move || document.can_undo()),
        memo(move || document.can_redo()),
    );
    let mut graph = Pins::layout().at(|r| r, editor).at(
        |r| Rect::from_xywh(r.x() + 2., r.y() + 38., 44., 400.),
        Painter::new(SizeHint::default(), |list, r| {
            list.fill_rect(r, Color::from_hex(0x141414));
        }),
    );
    for (i, tool) in tools(document, panels).into_iter().enumerate() {
        // The last one stands apart.
        let y = 44. + i as f32 * 38. + if i == 9 { 12. } else { 0. };
        graph = graph.at(
            move |r| Rect::from_xywh(r.x() + 7., r.y() + y, 33., 33.),
            tool,
        );
    }
    for (i, (name, _)) in RESOLUTIONS.into_iter().enumerate() {
        let mut text = TextCache::default();
        let current = memo(move || document.resolution.get() == i);
        let chip = Press::new(
            name,
            Size::new(30., 17.),
            move |cx, state| {
                let r = cx.rect();
                let mut style = cx.styles().theme.typography.body.clone();
                style.size = 10.;
                let (fill, ink) = match (state.on, state.hovered) {
                    (true, _) => (colour::DARK, colour::ACCENT),
                    (_, true) => (Color::from_hex(0x303030), colour::TEXT),
                    _ => (colour::DARK, colour::TEXT),
                };
                if state.on {
                    style.weight = FontWeight::BOLD;
                }
                cx.list().fill_rounded_rect(r, 3., fill);
                let layout = text.get(cx.fonts(), name, &style);
                let size = layout.size();
                let at = Point::new(
                    (r.center().x - size.width / 2.).round(),
                    (r.center().y - size.height / 2.).round(),
                );
                cx.list().text(at, &layout, ink);
            },
            move |_| document.resolution.set_if_changed(i),
        )
        .on(current);
        let from_right = 141. - i as f32 * 36.;
        graph = graph.at(
            move |r| Rect::from_xywh(r.max.x - from_right, r.max.y - 20., 30., 17.),
            chip,
        );
    }
    graph.build()
}

/// The strip of tools at the left of the graph.
fn tools(document: Document, panels: Panels) -> Vec<Element> {
    #[derive(Clone, Copy, PartialEq)]
    enum Edge {
        None,
        Round,
        Square,
        Dashed,
    }
    let tool = |icon: Option<Icon>,
                edge: Edge,
                size: f32,
                name: &str,
                action: Box<dyn FnMut(&mut EventCx<'_>)>| {
        Press::new(
            name,
            Size::new(33., 33.),
            move |cx, state| {
                let r = cx.rect();
                let ink = if state.hovered {
                    colour::TEXT
                } else {
                    Color::from_hex(0x949494)
                };
                if state.pressed {
                    cx.list()
                        .fill_rounded_rect(r, 6., Color::from_hex(0x2A2A2A));
                }
                let line = Border::new(1.4, ink);
                match edge {
                    Edge::None => {}
                    Edge::Round => cx.list().stroke_rounded_rect(r, 6., line),
                    Edge::Square => cx.list().stroke_rounded_rect(r, 2., line),
                    Edge::Dashed => {
                        cx.list().stroke_rounded_rect(r, 6., line);
                        // Gaps in the outline.
                        for i in 0..4 {
                            let d = 6.5 + i as f32 * 6.;
                            for gap in [
                                Rect::from_xywh(r.x() + d, r.y(), 2.2, 2.),
                                Rect::from_xywh(r.x() + d, r.max.y - 2., 2.2, 2.),
                                Rect::from_xywh(r.x(), r.y() + d, 2., 2.2),
                                Rect::from_xywh(r.max.x - 2., r.y() + d, 2., 2.2),
                            ] {
                                cx.list().fill_rect(gap, Color::from_hex(0x141414));
                            }
                        }
                    }
                }
                if let Some(icon) = icon {
                    centred(cx, icon, r, size, ink);
                }
            },
            action,
        )
        .tip()
    };
    use Edge::{Dashed, None as Bare, Round, Square};
    let toggle = |on: Signal<bool>| Box::new(move |_: &mut EventCx<'_>| on.update(|v| *v = !*v));
    vec![
        tool(
            Some(parts::NODES),
            Round,
            28.,
            "Add node",
            Box::new(move |cx| add_node(cx, document)),
        ),
        tool(
            Some(parts::LINKS),
            Round,
            22.,
            "Straight or curved links",
            toggle(document.straight),
        ),
        tool(
            Some(parts::RELOAD),
            Bare,
            25.,
            "Compute again",
            Box::new(move |_| document.round.update(|r| *r += 1)),
        ),
        tool(
            Some(parts::FIT),
            Bare,
            32.,
            "Fit to content",
            Box::new(move |_| document.camera.set(None)),
        ),
        tool(
            Some(parts::ONE),
            Round,
            26.,
            "Centre on the selection",
            Box::new(move |_| centre(document)),
        ),
        tool(
            None,
            Dashed,
            0.,
            "Select all",
            Box::new(move |_| document.select_all()),
        ),
        tool(
            Some(parts::CROSS),
            Round,
            28.,
            "Delete the selection",
            Box::new(move |_| document.apply(Edit::Delete(document.selection.get_untracked()))),
        ),
        tool(
            Some(parts::CHEVRON),
            Square,
            26.,
            "Show or hide the node library",
            toggle(panels.library_open),
        ),
        tool(
            Some(parts::MORE),
            Square,
            26.,
            "Show or hide the node settings",
            toggle(panels.settings_open),
        ),
        tool(
            Some(parts::CUBE),
            Square,
            30.,
            "Show or hide the 3D viewer",
            toggle(panels.viewer_open),
        ),
    ]
}

fn centre(document: Document) {
    let graph = document.graph.get_untracked();
    let bounds = document
        .selection
        .get_untracked()
        .iter()
        .filter_map(|&id| graph.node(id))
        .map(|n| n.rect)
        .reduce(Rect::union);
    if let Some(bounds) = bounds {
        document
            .camera
            .set(Some(Camera::new(bounds.center(), 1.17)));
    }
}

fn status_bar(document: Document) -> Element {
    struct Meter(Signal<f32>);
    impl Widget for Meter {
        fn paint(&mut self, cx: &mut PaintCx<'_>) {
            let r = cx.rect();
            let done = self.0.get();
            cx.list().fill_rect(r, colour::DARK);
            let bar = Rect::from_xywh(r.x(), r.y(), r.width() * done, r.height());
            cx.list().fill_rect(bar, colour::ACCENT);
        }
        fn role(&self) -> Role {
            Role::ProgressBar
        }
        fn label(&self) -> Option<String> {
            Some("Computing the graph".into())
        }
    }
    Pins::layout()
        .at(
            |r| Rect::from_xywh(r.x() + 10., r.y(), r.width() - 260., r.height()),
            Label::new(document.status),
        )
        .at(
            |r| Rect::from_xywh(r.max.x - 224., r.y() + 5., 200., 13.),
            Element::new(Meter(document.progress)),
        )
        .build()
}
