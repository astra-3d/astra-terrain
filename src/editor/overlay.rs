//! The viewport and what lies on top of it: what is shown and how, the layers, the light
//! and the directions of the axes.
use super::design::{At, DOCK, Face, Pen, pin};
use super::document::{Document, LAYERS};
use super::parts::{Paint, Pins, Press, State};
use super::viewer::{self, Eye, Map, Options, PALETTES};
use super::{Panels, close_button, icons, strip_button};
use astra::reactive::{Signal, memo};
use astra::ui::Element;
use astra::widgets::{CheckBox, ComboBox, Dropdown, Icon, MenuEntry, NumberField, Slider};
use astra::{Color, Point, Rect, Size};

const HEIGHT: f32 = 28.;
const INSET: f32 = 12.;
const WIDTHS: [f32; 6] = [126., 184., 150., 164., 242., 124.];
const NARROW: [f32; 6] = [116., 62., 80., 62., 174., 32.];

/// Whether there is no room for the full texts.
fn narrow(r: Rect) -> bool {
    let full: f32 = WIDTHS.iter().sum();
    r.width() < full + 5. * 8. + 2. * INSET
}
/// The place of a block over the viewport `r`.
fn block(r: Rect, i: usize) -> Rect {
    let widths = if narrow(r) { NARROW } else { WIDTHS };
    let x: f32 = widths[..i].iter().map(|w| w + 8.).sum();
    Rect::from_xywh(r.x() + INSET + x, r.y() + DOCK + INSET, widths[i], HEIGHT)
}

fn frame(pen: &mut Pen<'_, '_>, r: Rect) {
    let t = pen.tones;
    pen.frame(r, 4., t.overlay, t.edge);
}

/// A part of a block that turns something on and off.
fn switch(name: &'static str, icon: Icon, on: Signal<bool>, first: bool, boxed: bool) -> Press {
    Press::new(
        name,
        Size::new(24., 22.),
        move |pen, state| {
            let r = pen.rect();
            let y = r.center().y;
            let t = pen.tones;
            if state.on {
                pen.fill(r, 2., t.toggled);
            } else if state.hovered {
                pen.fill(r, 2., t.hover);
            }
            let ink = match (state.on, boxed) {
                (true, _) => t.accent_text,
                _ => pen.ink(),
            };
            let x = if boxed {
                14.
            } else if first {
                12.
            } else {
                13.
            };
            pen.icon(icon, r.x() + x, y, 16., ink);
            if r.width() > 40. {
                let (face, color) = if state.on {
                    (Face::Caption, pen.bright())
                } else {
                    (Face::Small, pen.ink())
                };
                let x = if boxed {
                    27.
                } else if first {
                    26.
                } else {
                    27.
                };
                pen.text(r.x() + x, y, name, face, color);
            }
        },
        move |_| on.update(|v| *v = !*v),
    )
    .on(on)
}

fn whole(draw: impl Fn(&mut Pen<'_, '_>, State) + 'static) -> impl FnMut(&mut Pen<'_, '_>, State) {
    move |pen, state| {
        let r = pen.rect();
        frame(pen, r);
        if state.hovered {
            let hover = pen.tones.hover;
            pen.fill(r.inflate(-1., -1.), 3., hover);
        }
        draw(pen, state);
    }
}

fn views(options: Options) -> Dropdown {
    let flat = options.flat.get_untracked();
    let normals = options.normals.get_untracked();
    let view = |name: &str, icon: Icon, on: Signal<bool>, value: bool| {
        MenuEntry::item(name, icon, move |_| on.set_if_changed(value))
            .selected(on.get_untracked() == value)
    };
    let mut entries = vec![
        view("3D Terrain", icons::CUBE, options.flat, false),
        view("2D Map", icons::SQUARE, options.flat, true),
    ];
    if flat && !normals {
        entries.push(MenuEntry::separator());
        let chosen = options.palette;
        entries.extend(PALETTES.iter().enumerate().map(|(i, name)| {
            MenuEntry::item(*name, icons::PALETTE, move |_| chosen.set_if_changed(i))
                .selected(chosen.get_untracked() == i)
        }));
        let relief = options.relief;
        entries.push(MenuEntry::separator());
        entries.push(
            MenuEntry::item("Hill shading", icons::SUN, move |_| {
                relief.update(|v| *v = !*v);
            })
            .selected(relief.get_untracked()),
        );
    }
    Dropdown::new(entries).width(180.)
}

pub fn viewport(document: Document, options: Options, panels: Panels) -> Element {
    let kind = Press::new(
        "What the viewport shows",
        Size::new(126., HEIGHT),
        whole(move |pen, _| {
            let r = pen.rect();
            let y = r.center().y;
            let (icon, text) = if options.flat.get() {
                (icons::SQUARE, "2D Map")
            } else {
                (icons::CUBE, "3D Terrain")
            };
            let (ink, bright) = (pen.ink(), pen.bright());
            pen.icon(icon, r.x() + 15., y, 16., ink);
            pen.text(r.x() + 30., y, text, Face::Button, bright);
            pen.icon(icons::DOWN, r.max.x - 14., y, 12., ink);
        }),
        move |cx| {
            let r = cx.rect();
            views(options).open_at(cx, r);
        },
    );
    let open = panels.lighting_open;
    let light = Press::new(
        "Lighting and view",
        Size::new(242., HEIGHT),
        whole(move |pen, _| {
            let r = pen.rect();
            let y = r.center().y;
            let at = |x: f32| r.x() + x;
            let small = r.width() < 200.;
            let (ink, bright, sun) = (pen.ink(), pen.bright(), pen.tones.warning);
            let degrees = |v: Signal<f64>| format!("{:.0}°", v.get());
            pen.icon(icons::SUN, at(15.), y, 16., sun);
            let [a, b, line, c, d, e] = if small {
                [30., 51., 86., 95., 115., 159.]
            } else {
                [30., 88., 124., 136., 186., 227.]
            };
            pen.text(
                at(a),
                y,
                if small { "Az" } else { "Azimuth" },
                Face::Small,
                ink,
            );
            pen.text(at(b), y, &degrees(options.azimuth), Face::Number, bright);
            pen.separator(at(line), y, 14.);
            pen.text(
                at(c),
                y,
                if small { "Ze" } else { "Zenith" },
                Face::Small,
                ink,
            );
            pen.text(at(d), y, &degrees(options.zenith), Face::Number, bright);
            let arrow = if open.get() { icons::UP } else { icons::DOWN };
            pen.icon(arrow, at(e), y, 12., ink);
        }),
        move |_| open.update(|v| *v = !*v),
    );
    let camera = Press::new(
        "Reset the camera",
        Size::new(124., HEIGHT),
        whole(|pen, _| {
            let r = pen.rect();
            let y = r.center().y;
            let ink = pen.ink();
            pen.icon(icons::HOME, r.x() + 16., y, 16., ink);
            if r.width() > 40. {
                pen.text(r.x() + 30., y, "Reset camera", Face::Small, ink);
            }
        }),
        move |_| {
            options.eye.set(Eye::default());
            options.map.set(Map::default());
        },
    );
    let backs = Paint::with(|pen| {
        let r = pen.rect();
        for i in 1..4 {
            let b = block(r, i);
            frame(pen, b);
            let y = b.center().y;
            if i == 1 {
                let x = b.x() + if narrow(r) { 31. } else { 94. };
                pen.separator(x, y, 16.);
            } else if i == 2 {
                let ink = pen.ink();
                pen.icon(icons::HEIGHT, b.x() + 15., y, 16., ink);
                if !narrow(r) {
                    pen.text(b.x() + 29., y, "Height scale", Face::Small, ink);
                }
            }
        }
    });
    let half = |i: usize, second: bool| {
        move |r: Rect| {
            let b = block(r, i);
            let w = b.width();
            let (x, width): (f32, f32) = match (i, second, narrow(r)) {
                (1, false, false) => (3., 88.),
                (1, true, false) => (97., 84.),
                (1, false, true) => (3., 26.),
                (1, true, true) => (33., 26.),
                (_, false, false) => (3., 71.),
                (_, true, false) => (77., 84.),
                (_, false, true) => (3., 27.),
                _ => (32., 27.),
            };
            Rect::from_xywh(b.x() + x, b.y() + 3., width.min(w - x - 3.), HEIGHT - 6.)
        }
    };
    let layers = panels.layers_open;
    let hidden = |r: Rect| Rect::from_xywh(r.x(), r.max.y, 0., 0.);
    Pins::layout()
        .at(
            |r| Rect::new(r.x(), r.y() + DOCK, r.max.x, r.max.y),
            viewer::viewer(document, options),
        )
        .at(
            |r| Rect::from_xywh(r.x(), r.y(), r.width(), DOCK),
            Paint::with(|pen| {
                let r = pen.rect();
                pen.dock(r, "Viewport", icons::CUBE, 134.);
            }),
        )
        .at(
            |r| Rect::from_xywh(r.x() + 110., r.y() + 4., 20., 20.),
            close_button("Close the viewport", panels.viewport_open),
        )
        .at(
            |r| Rect::from_xywh(r.max.x - 27., r.y() + 3., 22., 22.),
            strip_button("Only the viewport", icons::FIT, move |_| {
                panels.graph_open.update(|v| *v = !*v);
            }),
        )
        .at(
            |r| Rect::from_xywh(r.x(), r.max.y - 90., 100., 90.),
            axes(options),
        )
        .at(|r| r, backs)
        .at(|r| block(r, 0), kind)
        .at(
            half(1, false),
            switch("Wireframe", icons::WIRE, options.wireframe, true, false).tip(),
        )
        .at(
            half(1, true),
            switch("Normals", icons::NORMALS, options.normals, false, false).tip(),
        )
        .at(
            |r| {
                let b = block(r, 2);
                let (x, w) = if narrow(r) { (28., 48.) } else { (105., 40.) };
                Rect::from_xywh(b.x() + x, b.y() + 4., w, HEIGHT - 8.)
            },
            NumberField::new("Height scale", options.height, 0.0..=4.)
                .precision(1)
                .step(0.1)
                .unlabelled(),
        )
        .at(
            half(3, false),
            switch("Water", icons::WAVES, options.water, true, true).tip(),
        )
        .at(
            half(3, true),
            switch("Shadows", icons::SHADOW, options.shadows, false, true).tip(),
        )
        .at(|r| block(r, 4), light)
        .at(|r| block(r, 5), camera.tip())
        .at(
            move |r| {
                let width = if narrow(r) { 184. } else { 212. };
                let y = r.y() + DOCK + 2. * INSET + HEIGHT;
                if layers.get() && r.height() > 270. {
                    Rect::from_xywh(r.max.x - INSET - width, y, width, 206.)
                } else {
                    hidden(r)
                }
            },
            layer_panel(document),
        )
        .at(
            move |r| {
                let b = block(r, 4);
                let x = b.x().min(r.max.x - 376. - 8.).max(r.x() + 8.);
                if open.get() {
                    Rect::from_xywh(x, b.max.y + 4., 376., 308.)
                } else {
                    hidden(r)
                }
            },
            lighting(options),
        )
        .build()
}

/// Which way the axes point. Up is Z, as heights are.
fn axes(options: Options) -> Element {
    Paint::with(move |pen| {
        if options.flat.get() {
            return;
        }
        let r = pen.rect();
        let origin = Point::new(r.x() + 48., r.max.y - 42.);
        let [right, up, forward] = options.eye.get().axes();
        let mut ends = [
            ([1., 0., 0.], "X", 0xFFAAAA_u32),
            ([0., 0., 1.], "Y", 0xA6E7A1),
            ([0., 1., 0.], "Z", 0xA6DBFF),
        ]
        .map(|(axis, name, color): ([f32; 3], _, _)| {
            let along = |v: [f32; 3]| v[0] * axis[0] + v[1] * axis[1] + v[2] * axis[2];
            (along(forward), along(right), -along(up), name, color)
        });
        // The far ones first.
        ends.sort_by(|a, b| b.0.total_cmp(&a.0));
        for (_, x, y, name, color) in ends {
            let color = Color::from_hex(color);
            let end = |length: f32| Point::new(origin.x + x * length, origin.y + y * length);
            pen.cx.list().line(origin, end(28.), 2., color);
            let at = end(39.);
            pen.text_at(At::Middle, at.x, at.y, name, Face::Caption, color);
        }
        let (dark, white) = (pen.styles.palette.anchors.background, pen.bright());
        pen.dot(origin.x, origin.y, 5., dark);
        pen.dot(origin.x, origin.y, 3.5, white);
    })
}

/// Which of its ports the shown node puts on each layer.
fn layer_panel(document: Document) -> Element {
    let looks: [(&str, Icon, Option<&str>); 6] = [
        ("color", icons::PALETTE, Some("texture")),
        ("elevation", icons::PEAK, Some("heightmap")),
        ("normal map", icons::NORMALS, None),
        ("path", icons::ROUTE, None),
        ("cloud", icons::CLOUD, None),
        ("water_depth", icons::WAVES, Some("cloud")),
    ];
    const ROW: f32 = 28.;
    let row = |r: Rect, i: usize| r.y() + 34. + i as f32 * ROW + ROW / 2.;
    let pinned = document.pinned;
    let mut panel = Pins::layout()
        .at(
            |r| r,
            Paint::with(move |pen| {
                let r = pen.rect();
                if r.is_empty() {
                    return;
                }
                pen.shadow(r);
                frame(pen, r);
                let head = Rect::from_xywh(r.x() + 1., r.y() + 1., r.width() - 2., 29.);
                let (header, ink, bright) = (pen.tones.header, pen.ink(), pen.bright());
                pen.fill(head, 3., header);
                pen.icon(icons::LAYERS, r.x() + 17., r.y() + 15., 16., ink);
                pen.text(r.x() + 33., r.y() + 15., "Layers", Face::Strong, bright);
                let graph = document.graph.get();
                let node = document.shown.get().and_then(|id| graph.node(id));
                if let Some(node) = node {
                    let dim = pen.dim();
                    let room = r.width() - 33. - 48. - 38.;
                    pen.fit(
                        r.x() + 81.,
                        r.y() + 15.,
                        room,
                        &node.title,
                        Face::Small,
                        dim,
                    );
                }
            }),
        )
        .at(
            |r| Rect::from_xywh(r.max.x - 27., r.y() + 4., 22., 22.),
            super::hold_button("Keep showing this node", icons::PIN, pinned, move || {
                document.shown.get_untracked()
            }),
        );
    for (i, (name, icon, kind)) in looks.into_iter().enumerate() {
        let visible = document.visible[i];
        let options = memo(move || {
            let ports = document.ports(i).into_iter();
            ports.map(|p| p.2).collect::<Vec<_>>()
        });
        let empty = memo(move || !document.has(i));
        // Off as well when nothing is connected that it could show.
        let shown = memo(move || document.layer(i).is_some());
        let eye = Press::new(
            format!("Show {name}"),
            Size::new(48., 24.),
            move |pen, state| {
                let r = pen.rect();
                let y = r.center().y;
                let (bright, dim) = (pen.bright(), pen.dim());
                let (sign, ink) = if state.on {
                    (icons::EYE, bright)
                } else {
                    (icons::EYE_OFF, dim)
                };
                pen.icon(sign, r.x() + 12., y, 16., ink);
                let color = if state.on {
                    kind.map_or(bright, pin)
                } else {
                    dim
                };
                pen.icon(icon, r.x() + 36., y, 16., color);
            },
            move |_| visible.update(|v| *v = !*v),
        )
        .on(shown);
        panel = panel
            .at(
                move |r| Rect::from_xywh(r.x() + 6., row(r, i) - 12., 48., 24.),
                eye.tip(),
            )
            .at(
                move |r| Rect::from_xywh(r.x() + 59., row(r, i) - 11., r.width() - 68., 22.),
                ComboBox::new(options, document.layers[i])
                    .named(LAYERS[i].0)
                    .placeholder(name)
                    .disabled(empty),
            );
    }
    panel.build()
}

/// Light, exposure and the camera's lens.
fn lighting(o: Options) -> Element {
    #[derive(Clone, Copy)]
    enum Value {
        Number(Signal<f64>, f64, f64, usize, &'static str),
        Flag(Signal<bool>),
    }
    use Value::{Flag, Number};
    let sections: [(&str, &[(&str, Value)]); 3] = [
        (
            "Sun",
            &[
                ("Azimuth", Number(o.azimuth, 0., 360., 0, "°")),
                ("Zenith", Number(o.zenith, 1., 90., 0, "°")),
                ("Shadows", Flag(o.shadows)),
                ("Strength", Number(o.sunlight, 0., 4., 2, "")),
            ],
        ),
        (
            "Exposure and sky",
            &[
                ("Exposure", Number(o.exposure, 0., 4., 2, "")),
                ("Ambient", Number(o.ambient, 0., 8., 2, "")),
                ("Haze", Number(o.fog, 0., 1., 2, "")),
                ("Tone map", Flag(o.tonemap)),
            ],
        ),
        (
            "Surface and camera",
            &[
                ("Gamma", Number(o.gamma, 0.1, 4., 2, "")),
                ("Bumps", Number(o.normal_scale, 0., 2., 2, "")),
                ("Lens", Number(o.fov, 10., 120., 0, "°")),
                ("Turn slowly", Flag(o.rotate)),
                ("Ground plane", Flag(o.plane)),
                ("Plain colour", Flag(o.bypass)),
            ],
        ),
    ];
    let mut panel = Pins::layout().at(
        |r| r,
        Paint::with(move |pen| {
            let r = pen.rect();
            if r.is_empty() {
                return;
            }
            pen.shadow(r);
            let (panel, edge) = (
                pen.styles.palette.anchors.surface,
                pen.styles.palette.field_border,
            );
            pen.frame(r, 4., panel, edge);
        }),
    );
    let mut y = 8.;
    for (title, items) in sections {
        let top = y;
        panel = panel.at(
            move |r| Rect::from_xywh(r.x() + 8., r.y() + top, r.width() - 16., 24.),
            Paint::with(move |pen| {
                let r = pen.rect();
                let (recess, bright) = (pen.tones.recess, pen.bright());
                pen.fill(r, 2., recess);
                pen.text(r.x() + 10., r.center().y, title, Face::Strong, bright);
            }),
        );
        y += 24.;
        for (i, &(name, value)) in items.iter().enumerate() {
            let (x, top) = (8. + 180. * (i % 2) as f32, y + 28. * (i / 2) as f32);
            panel = panel.at(
                move |r| Rect::from_xywh(r.x() + x, r.y() + top, 90., 28.),
                Paint::with(move |pen| {
                    let r = pen.rect();
                    let ink = pen.ink();
                    pen.text(r.x() + 10., r.center().y, name, Face::Ui, ink);
                }),
            );
            panel = match value {
                Number(value, low, high, decimals, unit) => panel.at(
                    move |r| Rect::from_xywh(r.x() + x + 90., r.y() + top + 3., 82., 22.),
                    Slider::new(name, value, low..=high)
                        .precision(decimals)
                        .unit(unit)
                        .unlabelled(),
                ),
                Flag(on) => panel.at(
                    move |r| Rect::from_xywh(r.x() + x + 90., r.y() + top + 3., 22., 22.),
                    Element::from(CheckBox::new("", on)).named_by(move || name.into()),
                ),
            };
        }
        y += items.len().div_ceil(2) as f32 * 28. + 8.;
    }
    panel.build()
}
