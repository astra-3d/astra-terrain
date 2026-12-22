//! The title bar with the menus, the toolbar and the status bar.
use super::design::{At, Face, PINS, ROOMY};
use super::document::{Document, EXAMPLES, RESOLUTIONS};
use super::field::Value;
use super::parts::{Look, Paint, Pins, Press, button};
use super::units::{HEIGHT_STEP, HEIGHTS, SIZE_STEP, SIZES, length};
use super::{Panels, add_node, file, icons, open_project, save, save_as, welcome};
use astra::nodegraph::Edit;
use astra::reactive::{Signal, memo, untrack};
use astra::ui::{Element, EventCx};
use astra::widgets::{Dialog, Dropdown, Icon, Menu, MenuEntry, NumberField, TitleBar, Tooltip};
use astra::{FileDialogMode, Rect, Size};

/// `Ctrl` or `⌘` with a key, as the platform writes it.
pub fn keys(key: &str) -> String {
    if cfg!(target_os = "macos") {
        format!("⌘{key}")
    } else {
        format!("Ctrl {key}")
    }
}

fn item(
    title: &str,
    icon: impl Into<Option<Icon>>,
    action: impl FnMut(&mut EventCx<'_>) + 'static,
) -> MenuEntry {
    MenuEntry::item(title, icon, action)
}

pub fn title_bar(document: Document, panels: Panels) -> Element {
    let menus: [(&str, f32, f32, Menu); 4] = [
        (
            "File",
            166.,
            40.,
            Menu::dropdown("File", move || file_menu(document)),
        ),
        (
            "Project",
            210.,
            60.,
            Menu::dropdown("Project", move || project_menu(document)),
        ),
        (
            "Graph",
            278.,
            54.,
            Menu::dropdown("Graph", move || graph_menu(document)),
        ),
        (
            "View",
            340.,
            44.,
            Menu::dropdown("View", move || view_menu(document, panels)),
        ),
    ];
    // The bar starts after its padding, or after the buttons of the system.
    let mut row = Pins::layout().height(28.).at(
        |r| r,
        Paint::with(|pen| {
            let r = pen.rect();
            let (x, y) = (r.x() - PADDING, r.center().y);
            pen.logo(x + 10., y - 10.);
            let bright = pen.bright();
            pen.text(x + 44., y, "Astra Terrain", Face::Brand, bright);
            pen.separator(x + 148., y, 14.);
        }),
    );
    for (name, x, width, menu) in menus {
        let press = Press::new(
            name,
            Size::new(width, 24.),
            move |pen, state| {
                let r = pen.rect();
                if state.hovered || state.pressed {
                    let hover = pen.tones.hover;
                    pen.fill(r, 3., hover);
                }
                let ink = if state.hovered {
                    pen.bright()
                } else {
                    pen.ink()
                };
                pen.text(r.x() + 8., r.center().y, name, Face::Menu, ink);
            },
            move |cx| {
                let r = cx.rect();
                menu.open(cx, r);
            },
        );
        row = row.at(
            move |r| {
                let x = r.x() - PADDING + x - 8.;
                Rect::from_xywh(x, r.center().y - 12., width, 24.)
            },
            press,
        );
    }
    TitleBar::new().with([row.build()])
}
/// What the title bar keeps free at its sides, which the design counts from the window.
const PADDING: f32 = 8.;

/// The project's name in the middle of the title bar.
pub fn project_name(document: Document) -> Element {
    Paint::with(move |pen| {
        let r = pen.rect();
        let (x, y) = (r.center().x, r.center().y);
        let (dim, ink) = (pen.dim(), pen.ink());
        let name = format!("{}.astra", document.project.get());
        let width = pen.text_at(At::Middle, x + 8., y, &name, Face::Button, ink);
        pen.icon(icons::FOLDER, x - width / 2. - 8., y, 16., dim);
    })
}

fn file_menu(document: Document) -> Dropdown {
    Dropdown::new(vec![
        item("New project", icons::NEW, move |_| document.clear()).shortcut(keys("N")),
        item("Open…", icons::OPEN, move |cx| {
            open_project(cx, document);
        })
        .shortcut(keys("O")),
        item("Save", icons::SAVE, move |cx| save(cx, document)).shortcut(keys("S")),
        item("Save as…", icons::SAVE, move |cx| save_as(cx, document)).shortcut(keys("⇧S")),
        MenuEntry::separator(),
        item("Export heightmap…", icons::EXPORT, move |cx| {
            export(cx, document)
        }),
        item("Run all export nodes", icons::EXPORT, move |_| {
            document.export.update(|e| *e += 1);
        }),
        MenuEntry::separator(),
        item("Welcome…", icons::FRAME, move |cx| {
            welcome::open(cx, document)
        }),
    ])
}
fn project_menu(document: Document) -> Dropdown {
    let mut entries = vec![MenuEntry::heading("Examples")];
    entries.extend(EXAMPLES.iter().map(|example| {
        let icon = super::node_look(example.keys[0]);
        item(example.name, icon.0, move |_| document.load(example)).tint(icon.1)
    }));
    Dropdown::new(entries)
}
fn graph_menu(document: Document) -> Dropdown {
    let (undo, redo) = untrack(|| (document.can_undo(), document.can_redo()));
    let several = untrack(|| document.sheet_names()).len() > 1;
    let nothing = document.selection.get_untracked().is_empty();
    let held = untrack(|| document.holds_slopes());
    Dropdown::new(vec![
        item("Undo", icons::UNDO, move |_| document.apply(Edit::Undo))
            .shortcut(keys("Z"))
            .disabled(!undo),
        item("Redo", icons::REDO, move |_| document.apply(Edit::Redo))
            .shortcut(keys("⇧Z"))
            .disabled(!redo),
        MenuEntry::separator(),
        item("Add node…", icons::PLUS, move |cx| add_node(cx, document)).shortcut("Ins"),
        item("Select all", icons::SELECT, move |_| document.select_all()).shortcut(keys("A")),
        item("Delete selection", icons::TRASH, move |_| {
            document.apply(Edit::Delete(document.selection.get_untracked()));
        })
        .shortcut("Del")
        .disabled(nothing),
        item("Fit to content", icons::FIT, move |_| {
            document.camera.set(None)
        })
        .shortcut("F"),
        item("Compute again", icons::COMPUTE, move |_| again(document)),
        item("Slopes keep their angle", icons::LOCK, move |_| {
            document.hold_slopes(!held);
        })
        .selected(held),
        MenuEntry::separator(),
        item("New graph", icons::GRAPH, move |_| document.add_sheet()),
        item("Rename graph…", None, move |cx| rename(cx, document)),
        item("Delete graph", None, move |_| document.remove_sheet()).disabled(!several),
    ])
}
fn view_menu(document: Document, panels: Panels) -> Dropdown {
    let toggle = |name: &str, icon: Icon, on: Signal<bool>| {
        item(name, icon, move |_| on.update(|v| *v = !*v)).selected(on.get_untracked())
    };
    Dropdown::new(vec![
        toggle("Node Library", icons::LIBRARY, panels.library_open),
        toggle("Viewport", icons::CUBE, panels.viewport_open),
        toggle("Graph", icons::GRAPH, panels.graph_open),
        toggle("Details", icons::DETAILS, panels.details_open),
        toggle("Node Preview", icons::PICTURE, panels.preview_open),
        MenuEntry::separator(),
        toggle("Layers", icons::LAYERS, panels.layers_open),
        toggle("Lighting", icons::SUN, panels.lighting_open),
        toggle("Straight links", icons::STRAIGHT, document.straight),
    ])
}

pub fn rename(cx: &mut EventCx<'_>, document: Document) {
    let open = document.sheet.get_untracked();
    let name = untrack(|| document.sheet_names()).swap_remove(open);
    Dialog::prompt(cx, "Rename graph", name, move |name| {
        document.rename_sheet(&name);
    });
}
fn again(document: Document) {
    document.round.update(|r| *r += 1);
}
fn export(cx: &mut EventCx<'_>, document: Document) {
    let request = file(FileDialogMode::Save, "Export heightmap", "PNG", "png");
    let height = untrack(|| document.layer(1));
    let Some(field) = height.as_ref().and_then(Value::height) else {
        let text = "The viewport shows no heightmap to export.";
        return Dialog::message(cx, "Export heightmap", text);
    };
    if let Some(path) = cx.pick_path(&request) {
        match field.write_png(&path) {
            Ok(()) => {
                let span = untrack(|| document.world()).span(field);
                document
                    .status
                    .set(format!("Wrote {}: {span}", path.display()));
            }
            Err(e) => Dialog::error(cx, &e),
        }
    }
}

/// Where the size of the world is in the toolbar: its left edge, and the widths of the two
/// fields. `None` where there is no room for it.
fn world_spots(r: Rect) -> Option<(f32, f32)> {
    match r.width() {
        w if w >= ROOMY => Some((r.max.x - 620., 76.)),
        w if w >= 880. => Some((r.max.x - 464., 66.)),
        _ => None,
    }
}
/// The fields for the size and the height.
fn world_field(r: Rect, second: bool) -> Rect {
    let Some((x, w)) = world_spots(r) else {
        return Rect::from_xywh(r.max.x, r.y(), 0., 0.);
    };
    let first = x + if r.width() < ROOMY { 24. } else { 66. };
    let x = if second { first + w + 32. } else { first };
    Rect::from_xywh(x, r.center().y - 12., w, 24.)
}

/// Where the tools of the toolbar are, from its left edge: five plain ones, the main one and
/// the export button, with the separators between them.
fn tool_spots(width: f32) -> ([(f32, f32); 7], [f32; 2]) {
    let small = width < ROOMY;
    let mut x = 8.;
    let mut spots = [(0., 0.); 7];
    let mut lines = [0.; 2];
    for (i, spot) in spots.iter_mut().enumerate() {
        let wide = [70., 76., 72., 72., 72., 144., 172.][i];
        if i == 3 {
            lines[0] = x;
            x += 8.;
        } else if i == 5 {
            lines[1] = x;
            x += 16.;
        }
        let w = if small && i != 5 { 36. } else { wide };
        *spot = (x, w);
        x += w + if i == 5 { 8. } else { 0. };
    }
    (spots, lines)
}

pub fn toolbar(document: Document) -> Element {
    let mut bar = Pins::layout().at(
        |r| r,
        Paint::with(|pen| {
            let r = pen.rect();
            let y = r.center().y;
            for x in tool_spots(r.width()).1 {
                pen.separator(r.x() + x, y, 24.);
            }
            let x = r.max.x - 196.;
            let (dim, ink) = (pen.dim(), pen.ink());
            if r.width() < ROOMY {
                pen.icon(icons::SQUARE, x - 22., y, 16., dim);
            } else {
                pen.icon(icons::SQUARE, x - 96., y, 16., dim);
                pen.text(x - 80., y, "Resolution", Face::Button, ink);
            }
            if let Some((x, _)) = world_spots(r) {
                pen.icon(icons::GLOBE, x + 8., y, 16., dim);
                if r.width() >= ROOMY {
                    pen.text(x + 24., y, "World", Face::Button, ink);
                }
                let tall = world_field(r, true);
                pen.icon(icons::HEIGHT, tall.x() - 14., y, 16., dim);
                pen.separator(tall.max.x + 42., y, 24.);
            }
            let (field, edge) = (pen.tones.recess, pen.styles.palette.field_border);
            pen.frame(Rect::from_xywh(x, y - 13., 180., 26.), 3., field, edge);
        }),
    );
    let size = Size::new(36., 28.);
    let tool = |name, icon, text, action: Box<dyn FnMut(&mut EventCx<'_>)>| {
        button(name, icon, text, false, Look::Bare, size, action)
    };
    let tools = [
        tool(
            "New project",
            icons::NEW,
            "New",
            Box::new(move |_| document.clear()),
        ),
        tool(
            "Open a project",
            icons::OPEN,
            "Open",
            Box::new(move |cx| {
                open_project(cx, document);
            }),
        ),
        tool(
            "Save the project",
            icons::SAVE,
            "Save",
            Box::new(move |cx| save(cx, document)),
        ),
        tool(
            "Undo",
            icons::UNDO,
            "Undo",
            Box::new(move |_| document.apply(Edit::Undo)),
        )
        .disabled(memo(move || !document.can_undo())),
        tool(
            "Redo",
            icons::REDO,
            "Redo",
            Box::new(move |_| document.apply(Edit::Redo)),
        )
        .disabled(memo(move || !document.can_redo())),
        button(
            "Compute every node again",
            icons::COMPUTE,
            "Compute again",
            false,
            Look::Main,
            size,
            move |_| again(document),
        ),
        button(
            "Export",
            icons::EXPORT,
            "Export heightmap",
            true,
            Look::Plain,
            size,
            move |cx| {
                let r = cx.rect();
                Dropdown::new(vec![
                    item("Heightmap in the viewport…", icons::PEAK, move |cx| {
                        export(cx, document);
                    }),
                    item("All export nodes", icons::EXPORT, move |_| {
                        document.export.update(|e| *e += 1);
                    }),
                ])
                .open_at(cx, r);
            },
        ),
    ];
    for (i, tool) in tools.into_iter().enumerate() {
        bar = bar.at(
            move |r| {
                let (x, w) = tool_spots(r.width()).0[i];
                Rect::from_xywh(r.x() + x, r.center().y - 14., w, 28.)
            },
            tool.tip(),
        );
    }
    let size = NumberField::new("World size", document.size, SIZES)
        .precision(1)
        .step(SIZE_STEP)
        .unit(" km")
        .unlabelled();
    let height = NumberField::new("World height", document.peak, HEIGHTS)
        .precision(0)
        .step(HEIGHT_STEP)
        .unit(" m")
        .unlabelled();
    bar = bar
        .at(
            |r| world_field(r, false),
            Tooltip::new("Length of an edge of the map").with(size),
        )
        .at(
            |r| world_field(r, true),
            Tooltip::new("Metres between the heights 0 and 1").with(height),
        );
    let hold = Press::new(
        "Slopes keep their angle when the size changes",
        Size::new(26., 24.),
        |pen, state| {
            let r = pen.rect();
            let t = pen.tones;
            let fill = match (state.on, state.hovered) {
                (true, _) => Some(t.primary),
                (_, true) => Some(t.hover),
                _ => None,
            };
            if let Some(fill) = fill {
                pen.fill(r, 3., fill);
            }
            let ink = if state.on { pen.bright() } else { pen.ink() };
            pen.icon(icons::LOCK, r.center().x, r.center().y, 16., ink);
        },
        move |_| document.hold_slopes(!untrack(|| document.holds_slopes())),
    )
    .on(memo(move || document.holds_slopes()));
    bar = bar.at(
        |r| {
            let tall = world_field(r, true);
            let room = world_spots(r).is_some();
            Rect::from_xywh(
                tall.max.x + 6.,
                tall.y(),
                if room { 26. } else { 0. },
                tall.height(),
            )
        },
        hold.tip(),
    );
    for (i, (name, _)) in RESOLUTIONS.into_iter().enumerate() {
        let press = Press::new(
            format!("Resolution {name}"),
            Size::new(44., 22.),
            move |pen, state| {
                let r = pen.rect();
                let t = pen.tones;
                let fill = match (state.on, state.hovered) {
                    (true, _) => Some(t.primary),
                    (_, true) => Some(t.hover),
                    _ => None,
                };
                if let Some(fill) = fill {
                    pen.fill(r, 3., fill);
                }
                let ink = if state.on { pen.bright() } else { pen.ink() };
                pen.text_at(
                    At::Middle,
                    r.center().x,
                    r.center().y,
                    name,
                    Face::Button,
                    ink,
                );
            },
            move |_| document.resolution.set_if_changed(i),
        )
        .on(memo(move || document.resolution.get() == i));
        bar = bar.at(
            move |r| {
                let x = r.max.x - 194. + i as f32 * 44.;
                Rect::from_xywh(x, r.center().y - 11., 44., 22.)
            },
            press,
        );
    }
    bar.build()
}

pub fn status_bar(document: Document) -> Element {
    Paint::with(move |pen| {
        let r = pen.rect();
        let y = r.center().y;
        let at = |x: f32| r.x() + x;
        let (dim, ink, t) = (pen.dim(), pen.ink(), pen.tones);
        let panel = pen.styles.palette.anchors.surface;
        pen.fill(r, 0., panel);

        let done = document.progress.get();
        let busy = done < 1.;
        let text = document.status.get();
        let failed = document.results.with(|all| all.values().any(|c| c.failed))
            || !text.is_empty() && document.trouble.with(|t| *t == text);
        let window = pen.styles.palette.anchors.background;
        if busy {
            pen.icon(icons::COMPUTE, at(16.), y, 14., t.accent_text);
        } else {
            let (color, icon) = match failed {
                true => (t.error, icons::CLOSE),
                false => (t.positive, icons::CHECK),
            };
            pen.dot(at(16.), y, 6., color);
            pen.icon(icon, at(16.), y, if failed { 9. } else { 12. }, window);
        }
        let small = r.width() < ROOMY;
        let legend = if small { 478. } else { 738. };
        // A message that is longer than its place takes that of the progress bar, unless the
        // bar has something to tell.
        let long = text.chars().count() > 30;
        let room = if long && !busy { legend - 48. } else { 172. };
        pen.fit(at(32.), y, room, &text, Face::Small, ink);
        if !long || busy {
            pen.progress(Rect::from_xywh(at(212.), y - 2., 144., 4.), done);
            let percent = format!("{:.0}%", done * 100.);
            pen.text(at(368.), y, &percent, Face::Small, dim);
        }

        let count = document.graph.get().nodes().len();
        let mut x = at(legend);
        for (i, (name, color)) in PINS.into_iter().enumerate() {
            let pitch = [96., 82., 68., 76., 76., 78.][i];
            if x + pitch > r.max.x - 260. {
                break;
            }
            pen.dot(x, y, 4., color);
            let name = format!("{}{}", name[..1].to_uppercase(), &name[1..]);
            pen.text(x + 10., y, &name, Face::Small, ink);
            x += pitch;
        }
        pen.icon(icons::GRAPH, r.max.x - 248., y, 16., dim);
        let nodes = if count == 1 { "node" } else { "nodes" };
        pen.text(
            r.max.x - 232.,
            y,
            &format!("{count} {nodes}"),
            Face::Small,
            ink,
        );
        pen.separator(r.max.x - 173., y, 12.);
        let side = RESOLUTIONS[document.resolution.get()].1;
        let apart = length(document.world().spacing(side));
        let size = format!("{side} × {side}, every {apart}");
        pen.text_at(At::End, r.max.x - 16., y, &size, Face::Small, ink);
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use astra::style::TitleBarStyle;

    /// The specification gives these places for a window of 1920 pixels.
    #[test]
    fn tools_stand_where_the_design_has_them() {
        let (spots, lines) = tool_spots(1920.);
        assert_eq!(spots[0], (8., 70.));
        assert_eq!(spots[5], (394., 144.));
        assert_eq!(spots[6], (546., 172.));
        assert_eq!(lines, [226., 378.]);
        assert!(tool_spots(1280.).0[6].0 < 400.);
    }

    #[test]
    fn the_title_bar_keeps_the_padding_the_design_has() {
        let styles = astra::style::Styles::new(astra::style::Theme::editor_dark());
        assert_eq!(TitleBarStyle::resolve(&styles).padding, PADDING);
    }
}
