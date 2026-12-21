//! The graph: its documents, its tools and the canvas.
use super::browser::picker;
use super::design::{At, DOCK, Face, ROOMY, category, pin};
use super::document::Document;
use super::library;
use super::parts::{Look, Paint, Pins, Press, button};
use super::{Panels, add_node_at, close_button, icons, node_look, strip_button};
use astra::canvas::Camera;
use astra::nodegraph::{Edit, GraphEditor, Status};
use astra::reactive::{Signal, memo, signal};
use astra::style::EditorTones;
use astra::ui::{Element, EventCx};
use astra::widgets::{Dropdown, Dynamic, Icon, MenuEntry};
use astra::{Rect, Size};

const TOOLS: f32 = 36.;
/// Width of the zoom field.
const ZOOM: f32 = 86.;

/// Where things in the row of tools are, from its left edge.
#[derive(Clone, Copy)]
struct Spots {
    tab: f32,
    tabs: usize,
    small: bool,
}
impl Spots {
    fn new(width: f32, tabs: usize) -> Self {
        let small = width < ROOMY - WIDE_SIDES;
        let most = if small { 116. } else { 138. };
        // What the tools after the tabs and the zoom field take.
        let rest = if small { 330. } else { 520. };
        let tab = ((width - rest) / tabs.max(1) as f32 - 2.).clamp(40., most);
        Self { tab, tabs, small }
    }
    fn tab(self, i: usize) -> f32 {
        8. + i as f32 * (self.tab + 2.)
    }
    fn plus(self) -> f32 {
        self.tab(self.tabs)
    }
    fn line(self) -> f32 {
        self.plus() + 40.
    }
    fn add(self) -> (f32, f32) {
        (self.line() + 12., if self.small { 36. } else { 116. })
    }
    /// The five tools, and the separators before the second and the fourth.
    fn tool(self, i: usize) -> f32 {
        let (x, w) = self.add();
        x + w + 8. + i as f32 * 30. + if i > 0 { 8. } else { 0. } + if i > 2 { 8. } else { 0. }
    }
}
/// The panels beside the graph in a wide window.
const WIDE_SIDES: f32 = 608.;

pub fn panel(document: Document, panels: Panels) -> Element {
    let tools = Dynamic::new(
        move || (document.sheet_names(), document.sheet.get()),
        move |(names, open)| toolbar(document, panels, names, *open),
    );
    Pins::layout()
        .at(
            |r| Rect::from_xywh(r.x(), r.y(), r.width(), DOCK),
            Paint::with(move |pen| {
                let r = pen.rect();
                pen.dock(r, "Graph", icons::GRAPH, 106.);
                let count = document.graph.get().nodes().len();
                let dim = pen.dim();
                let text = format!("{count} nodes");
                pen.text_at(
                    At::End,
                    r.max.x - 40.,
                    r.center().y,
                    &text,
                    Face::Small,
                    dim,
                );
            }),
        )
        .at(
            |r| Rect::from_xywh(r.x() + 82., r.y() + 4., 20., 20.),
            close_button("Close the graph", panels.graph_open),
        )
        .at(
            |r| Rect::from_xywh(r.max.x - 27., r.y() + 3., 22., 22.),
            strip_button("Only the graph", icons::FIT, move |_| {
                panels.viewport_open.update(|v| *v = !*v);
            }),
        )
        .at(
            |r| Rect::from_xywh(r.x(), r.y() + DOCK, r.width(), TOOLS),
            tools,
        )
        .at(
            |r| Rect::new(r.x(), r.y() + DOCK + TOOLS, r.max.x, r.max.y),
            canvas(document, panels.hand),
        )
        .build()
}

fn canvas(document: Document, hand: Signal<bool>) -> Element {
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
    .custom_picker(move |cx, offers| {
        let at = cx.pointer().filter(|p| cx.rect().contains(*p));
        let at = at.unwrap_or(cx.rect().center());
        let anchor = Rect::from_xywh(at.x, at.y, 1., 1.);
        picker(cx, anchor, offers, move |edit| document.apply(edit));
    })
    .colors(|name| {
        let port = super::design::PINS.iter().any(|p| p.0 == name);
        Some(if port {
            pin(name)
        } else {
            category(name).title
        })
    })
    .icons(|node| Some(node_look(&node.title).0))
    .status(move |node| {
        if document.busy.get() == Some(node.id) {
            return Some(Status::Computing(document.progress.get()));
        }
        let failed = document
            .results
            .with(|r| r.get(&node.id).is_some_and(|c| c.failed));
        failed.then_some(Status::Failed)
    })
    .straight_links(document.straight)
    .pinned(document.pinned)
    .view(document.view)
    .hand(hand)
    .history(
        memo(move || document.can_undo()),
        memo(move || document.can_redo()),
    );
    Element::new(editor).clip(true)
}

fn toolbar(document: Document, panels: Panels, names: &[String], open: usize) -> Element {
    let count = names.len();
    let spots = move |r: Rect| Spots::new(r.width(), count);
    let mut bar = Pins::layout().at(
        |r| r,
        Paint::with(move |pen| {
            let r = pen.rect();
            let panel = pen.styles.palette.anchors.surface;
            pen.fill(r, 0., panel);
            let s = spots(r);
            let y = r.center().y;
            for x in [s.line(), s.tool(1) - 5., s.tool(3) - 5.] {
                pen.separator(r.x() + x, y, 24.);
            }
            let dim = pen.dim();
            pen.text_at(At::End, r.max.x - ZOOM - 17., y, "Zoom", Face::Small, dim);
        }),
    );
    for (i, name) in names.iter().enumerate() {
        let title = name.clone();
        let tab = Press::new(
            name.clone(),
            Size::new(138., 24.),
            move |pen, state| {
                let r = pen.rect();
                let y = r.center().y;
                let t = pen.tones;
                let (bright, dim) = (pen.bright(), pen.dim());
                if state.on {
                    pen.fill(r, 3., t.button);
                    let line = Rect::from_xywh(r.x() + 1., r.max.y - 2., r.width() - 2., 2.);
                    pen.fill(line, 0., t.line);
                } else if state.hovered {
                    pen.fill(r, 3., t.header);
                }
                let (sign, ink) = if state.on {
                    (t.accent_text, bright)
                } else {
                    (dim, dim)
                };
                pen.icon(icons::GRAPH, r.x() + 14., y, 12., sign);
                pen.fit(r.x() + 27., y, r.width() - 50., &title, Face::Small, ink);
            },
            move |cx| {
                if document.sheet.get_untracked() == i {
                    super::bars::rename(cx, document);
                } else {
                    document.open_sheet(i);
                }
            },
        )
        .on(i == open);
        bar = bar.at(
            move |r| {
                let s = spots(r);
                Rect::from_xywh(r.x() + s.tab(i), r.center().y - 12., s.tab, 24.)
            },
            tab,
        );
        if count > 1 {
            let close = strip_button(format!("Delete {name}"), icons::CLOSE, move |_| {
                document.open_sheet(i);
                document.remove_sheet();
            });
            bar = bar.at(
                move |r| {
                    let s = spots(r);
                    let x = r.x() + s.tab(i) + s.tab - 21.;
                    Rect::from_xywh(x, r.center().y - 9., 18., 18.)
                },
                close,
            );
        }
    }
    bar = bar
        .at(
            move |r| Rect::from_xywh(r.x() + spots(r).plus(), r.center().y - 12., 24., 24.),
            strip_button("New graph", icons::PLUS, move |_| document.add_sheet()),
        )
        .at(
            move |r| {
                let (x, w) = spots(r).add();
                Rect::from_xywh(r.x() + x, r.center().y - 12., w, 24.)
            },
            button(
                "Add a node",
                icons::PLUS,
                "Add node",
                true,
                Look::Plain,
                Size::new(116., 24.),
                move |cx| {
                    let r = cx.rect();
                    add_node_at(cx, document, r);
                },
            )
            .tip(),
        );
    let straight = document.straight;
    let empty = memo(move || document.selection.with(|s| s.is_empty()));
    let hand = panels.hand;
    type Act = Box<dyn FnMut(&mut EventCx<'_>)>;
    let tools: [(&str, Icon, Option<astra::reactive::Memo<bool>>, Act); 5] = [
        (
            "Select, or drag the view",
            icons::SELECT,
            Some(memo(move || !hand.get())),
            Box::new(move |_| hand.update(|h| *h = !*h)),
        ),
        (
            "Straight links",
            icons::STRAIGHT,
            Some(memo(move || straight.get())),
            Box::new(move |_| straight.set_if_changed(true)),
        ),
        (
            "Curved links",
            icons::CURVE,
            Some(memo(move || !straight.get())),
            Box::new(move |_| straight.set_if_changed(false)),
        ),
        (
            "Fit to content",
            icons::FIT,
            None,
            Box::new(move |_| document.camera.set(None)),
        ),
        (
            "Delete the selection",
            icons::TRASH,
            None,
            Box::new(move |_| document.apply(Edit::Delete(document.selection.get_untracked()))),
        ),
    ];
    for (i, (name, icon, on, action)) in tools.into_iter().enumerate() {
        let mut tool = button(
            name,
            icon,
            "",
            false,
            Look::Bare,
            Size::new(26., 24.),
            action,
        );
        if let Some(on) = on {
            tool = tool.on(on);
        }
        if i == 4 {
            tool = tool.disabled(empty);
        }
        bar = bar.at(
            move |r| Rect::from_xywh(r.x() + spots(r).tool(i) + 1., r.center().y - 12., 26., 24.),
            tool.tip(),
        );
    }
    bar.at(
        |r| Rect::from_xywh(r.max.x - ZOOM - 8., r.center().y - 11., ZOOM, 22.),
        zoom(document),
    )
    .build()
}

/// Shows how large the graph is, and offers other sizes.
fn zoom(document: Document) -> Element {
    let open = signal(false);
    Press::new(
        "Zoom",
        Size::new(ZOOM, 22.),
        move |pen, state| {
            let r = pen.rect();
            let y = r.center().y;
            let p = pen.styles.palette;
            let edge = if state.hovered || open.get() {
                EditorTones::resolve(&pen.styles).hover_border
            } else {
                p.field_border
            };
            pen.frame(r, 3., p.field, edge);
            let zoom = document.view.get().map_or(1., |(_, camera)| camera.zoom());
            let text = format!("{:.0}%", zoom * 100.);
            let (bright, ink) = (pen.bright(), pen.ink());
            pen.text(r.x() + 10., y, &text, Face::Number, bright);
            pen.icon(icons::DOWN, r.max.x - 12., y, 12., ink);
        },
        move |cx| {
            let r = cx.rect();
            let mut entries: Vec<_> = [0.25, 0.5, 0.75, 1., 1.5, 2.]
                .into_iter()
                .map(|zoom: f32| {
                    MenuEntry::item(format!("{:.0}%", zoom * 100.), None, move |_| {
                        if let Some((_, camera)) = document.view.get_untracked() {
                            document.camera.set(Some(Camera::new(camera.center, zoom)));
                        }
                    })
                })
                .collect();
            entries.push(MenuEntry::separator());
            entries.push(
                MenuEntry::item("Fit to content", icons::FIT, move |_| {
                    document.camera.set(None)
                })
                .shortcut("F"),
            );
            Dropdown::new(entries)
                .width(160.)
                .open_signal(open)
                .open_at(cx, r);
        },
    )
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The specification gives these places for the graph of a window of 1920 pixels.
    #[test]
    fn tools_stand_where_the_design_has_them() {
        let s = Spots::new(1312., 3);
        assert_eq!(s.tab(1), 148.);
        assert_eq!(s.line(), 468.);
        assert_eq!(s.add(), (480., 116.));
        assert_eq!([0, 1, 3].map(|i| s.tool(i)), [604., 642., 710.]);
        assert!(Spots::new(800., 12).tool(4) < 1100.);
    }
}
