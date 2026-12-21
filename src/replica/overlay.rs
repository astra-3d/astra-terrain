//! What lies on top of the viewer: the "Render settings" panel, drawn like the
//! immediate-mode toolkit the reference uses there, and the layers of the view.
use super::document::{Document, LAYERS};
use super::parts::{self, Pins, Press, centred, colour};
use super::viewer::{Eye, Options};
use astra::layout::{Extent, SizeHint};
use astra::reactive::{Signal, memo, signal};
use astra::ui::{
    AccessItem, Element, Event, EventCx, MeasureCx, PaintCx, Propagation, Role, Widget,
};
use astra::widgets::{ComboBox, Icon, Painter, TextCache};
use astra::{Color, Point, PointerButton, Rect, ScrollDelta, Size};

const FILL: Color = Color::from_hex(0x2E2E2E);
const TEXT: Color = Color::from_hex(0xE6E6E6);
const RULE: Color = Color::from_hex(0x333333);
const GUTTER: Color = Color::from_hex(0x0E0E0E);
const THUMB: Color = Color::from_hex(0x4F4F4F);
/// Height of the panel's title.
const TITLE: f32 = 19.;
const ROW: f32 = 25.;
const BOX: f32 = 21.;

#[derive(Clone, Copy)]
enum Row {
    Title(&'static str),
    Text(&'static str),
    /// One or two check boxes and where the second starts.
    Checks(
        (&'static str, Signal<bool>),
        Option<(f32, &'static str, Signal<bool>)>,
    ),
    /// Label, value, range, decimals and unit.
    Number(&'static str, Signal<f64>, (f64, f64), usize, &'static str),
    Reset(Signal<Eye>),
    /// A heading that folds the rows after it, up to the next one.
    Fold(&'static str, Signal<bool>),
}
impl Row {
    fn height(self) -> f32 {
        match self {
            Row::Text(_) => 17.,
            Row::Fold(..) => 27.,
            _ => ROW,
        }
    }
}
#[derive(Clone, Copy, PartialEq)]
struct Hit {
    row: usize,
    second: bool,
}

struct RenderPanel {
    rows: Vec<Row>,
    open: Signal<bool>,
    scroll: f32,
    texts: Vec<[TextCache; 2]>,
    title: TextCache,
    held: Option<(Hit, Rect)>,
}
impl RenderPanel {
    /// Visible rows with their top edge in the window.
    fn shown(&self, rect: Rect) -> Vec<(usize, Row, f32)> {
        let mut y = rect.y() + TITLE + 7. - self.scroll;
        let mut folded = false;
        let mut out = Vec::new();
        for (i, &row) in self.rows.iter().enumerate() {
            if let Row::Fold(_, open) = row {
                folded = !open.get();
            } else if folded {
                continue;
            }
            out.push((i, row, y));
            y += row.height();
        }
        out
    }
    fn overflow(&self, rect: Rect) -> f32 {
        let end = self
            .shown(rect)
            .last()
            .map_or(0., |(_, row, y)| y + row.height() + self.scroll);
        (end - rect.max.y + 4.).max(0.)
    }
    /// Where the parts of a row that respond are.
    fn parts(&self, rect: Rect, row: Row, y: f32) -> Vec<(bool, Rect, String)> {
        let x = rect.x() + 7.;
        let check = |x, name: &str, second| {
            let width = BOX + 8. + name.len() as f32 * 6.4;
            (second, Rect::from_xywh(x, y, width, BOX), name.to_owned())
        };
        match row {
            Row::Checks(a, b) => {
                let mut parts = vec![check(x, a.0, false)];
                parts.extend(b.map(|b| check(rect.x() + b.0, b.1, true)));
                parts
            }
            Row::Number(name, ..) => {
                vec![(false, Rect::from_xywh(x, y, 186., BOX), name.to_owned())]
            }
            Row::Reset(_) => vec![(
                false,
                Rect::from_xywh(x, y, 96., BOX),
                "Reset Camera".into(),
            )],
            Row::Fold(name, _) => vec![(
                false,
                Rect::from_xywh(rect.x() + 3., y + 1., 267., BOX),
                name.to_owned(),
            )],
            _ => vec![],
        }
    }
    fn hit(&self, rect: Rect, at: Point) -> Option<(Hit, Rect)> {
        self.shown(rect).into_iter().find_map(|(i, row, y)| {
            self.parts(rect, row, y)
                .into_iter()
                .find(|(_, area, _)| area.contains(at))
                .map(|(second, area, _)| (Hit { row: i, second }, area))
        })
    }
    fn slide(&self, hit: Hit, area: Rect, x: f32) {
        if let Row::Number(_, value, (lo, hi), decimals, _) = self.rows[hit.row] {
            let t = f64::from(((x - area.x() - 5.) / (area.width() - 10.)).clamp(0., 1.));
            let step = 10f64.powi(decimals as i32);
            value.set_if_changed(((lo + (hi - lo) * t) * step).round() / step);
        }
    }
    fn activate(&self, hit: Hit) {
        match self.rows[hit.row] {
            Row::Checks(a, b) => {
                let on = b.filter(|_| hit.second).map_or(a.1, |b| b.2);
                on.update(|v| *v = !*v);
            }
            Row::Reset(eye) => eye.set(Eye::default()),
            Row::Fold(_, open) => open.update(|v| *v = !*v),
            _ => {}
        }
    }
}
fn triangle(cx: &mut PaintCx<'_>, at: Point, down: bool) {
    // Thin lines side by side make a filled triangle.
    for i in 0..7 {
        let t = i as f32;
        let r = if down {
            Rect::from_xywh(
                at.x - 5. + t * 0.71,
                at.y - 4. + t * 1.15,
                10. - t * 1.43,
                1.3,
            )
        } else {
            Rect::from_xywh(
                at.x - 4. + t * 1.15,
                at.y - 5. + t * 0.71,
                1.3,
                10. - t * 1.43,
            )
        };
        cx.list().fill_rect(r, TEXT);
    }
}
impl Widget for RenderPanel {
    fn measure(&mut self, _: &mut MeasureCx<'_>) -> SizeHint {
        SizeHint::new(Extent::fixed(285.), Extent::expanding(0., 0.))
    }
    fn paint(&mut self, cx: &mut PaintCx<'_>) {
        let rect = cx.rect();
        let open = self.open.get();
        let mut style = cx.styles().theme.typography.body.clone();
        style.size = 11.5;
        cx.list()
            .fill_rounded_rect(rect, 3., Color::from_hex(0x171717));
        let text = |cx: &mut PaintCx<'_>, cache: &mut TextCache, s: &str, x: f32, y: f32| {
            let layout = cache.get(cx.fonts(), s, &style);
            let size = layout.size();
            // Negative: centred there instead.
            let x = if x < 0. { -x - size.width / 2. } else { x };
            let at = Point::new(x.round(), (y - size.height / 2.).round());
            cx.list().text(at, &layout, TEXT);
            size.width
        };
        let middle = rect.y() + TITLE / 2.;
        triangle(cx, Point::new(rect.x() + 12., middle), open);
        text(
            cx,
            &mut self.title,
            "Render settings",
            rect.x() + 27.,
            middle,
        );
        if !open {
            return;
        }
        let inside = Rect::new(rect.x(), rect.y() + TITLE, rect.max.x, rect.max.y);
        cx.list().fill_rect(inside, colour::DARK);
        cx.list().push_clip(inside);
        self.scroll = self.scroll.min(self.overflow(rect));
        self.texts.resize_with(self.rows.len(), Default::default);
        let mut texts = std::mem::take(&mut self.texts);
        let x = rect.x() + 7.;
        let right = rect.x() + 266.;
        for (i, row, y) in self.shown(rect) {
            let [first, second] = &mut texts[i];
            let middle = y + BOX / 2.;
            match row {
                Row::Title(name) => {
                    let width = text(cx, first, name, x + 20., middle);
                    let line = |a, b| Rect::new(a, middle - 1., b, middle + 1.);
                    cx.list().fill_rect(line(x, x + 14.), RULE);
                    cx.list().fill_rect(line(x + 26. + width, right), RULE);
                }
                Row::Text(name) => {
                    text(cx, first, name, x, y + 7.);
                }
                Row::Checks(a, b) => {
                    let check = |cx: &mut PaintCx<'_>, cache, x, name, on: Signal<bool>| {
                        let area = Rect::from_xywh(x, y, BOX, BOX);
                        cx.list().fill_rounded_rect(area, 3., FILL);
                        if on.get() {
                            let points = [(4., 11.), (8.5, 15.5), (17.5, 5.5)]
                                .map(|(a, b)| Point::new(x + a, y + b));
                            cx.list().polyline(&points, 2.6, colour::ACCENT);
                        }
                        text(cx, cache, name, x + 25., middle);
                    };
                    check(cx, first, x, a.0, a.1);
                    if let Some(b) = b {
                        check(cx, second, rect.x() + b.0, b.1, b.2);
                    }
                }
                Row::Number(name, value, (lo, hi), decimals, unit) => {
                    let value = value.get();
                    let area = Rect::from_xywh(x, y, 186., BOX);
                    cx.list().fill_rounded_rect(area, 3., FILL);
                    let t = ((value - lo) / (hi - lo)) as f32;
                    let grab = area.x() + 2. + t.clamp(0., 1.) * (area.width() - 12.);
                    cx.list().fill_rounded_rect(
                        Rect::from_xywh(grab, y + 2., 8., BOX - 4.),
                        3.,
                        colour::ACCENT,
                    );
                    let shown = format!("{value:.decimals$}{unit}");
                    text(cx, first, &shown, -area.center().x, middle);
                    text(cx, second, name, area.max.x + 4., middle);
                }
                Row::Reset(_) => {
                    let area = Rect::from_xywh(x, y, 96., BOX);
                    cx.list().fill_rounded_rect(area, 3., colour::ACCENT);
                    text(cx, first, "Reset Camera", -area.center().x, middle);
                }
                Row::Fold(name, open) => {
                    let area = Rect::from_xywh(rect.x() + 3., y + 1., 267., BOX);
                    cx.list().fill_rounded_rect(area, 3., colour::ACCENT);
                    triangle(cx, Point::new(rect.x() + 19., middle + 1.), open.get());
                    text(cx, first, name, rect.x() + 37., middle + 1.);
                }
            }
        }
        self.texts = texts;
        let overflow = self.overflow(rect);
        if overflow > 0. {
            let gutter = Rect::new(rect.max.x - 12., inside.y(), rect.max.x, inside.max.y);
            cx.list().fill_rect(gutter, GUTTER);
            let room = inside.height() - 4.;
            let length = (room * room / (room + overflow)).max(16.);
            let y = inside.y() + 2. + (room - length) * self.scroll / overflow;
            cx.list()
                .fill_rounded_rect(Rect::from_xywh(gutter.x() + 2., y, 8., length), 4., THUMB);
        }
        cx.list().pop_clip();
    }
    fn hit_test(&self, point: Point, rect: Rect) -> bool {
        rect.contains(point)
    }
    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Propagation {
        let rect = cx.rect();
        match event {
            Event::PointerDown {
                position,
                button: PointerButton::Primary,
                ..
            } => {
                self.held = None;
                if position.y < rect.y() + TITLE {
                    self.open.update(|v| *v = !*v);
                } else if let Some((hit, area)) = self.hit(rect, *position) {
                    self.held = Some((hit, area));
                    self.slide(hit, area, position.x);
                }
            }
            Event::PointerMove { position } => {
                if let Some((hit, area)) = self.held {
                    self.slide(hit, area, position.x);
                }
            }
            Event::PointerUp { position, .. } => {
                if let Some((hit, area)) = self.held.take()
                    && area.contains(*position)
                {
                    self.activate(hit);
                }
            }
            Event::Scroll { delta, .. } => {
                let by = match *delta {
                    ScrollDelta::Lines { y, .. } => y * ROW,
                    ScrollDelta::Pixels { y, .. } => y,
                };
                self.scroll = (self.scroll - by).clamp(0., self.overflow(rect));
                cx.request_paint();
            }
            Event::PointerDown { .. } => {}
            _ => return Propagation::Continue,
        }
        Propagation::Stop
    }
    fn role(&self) -> Role {
        Role::Group
    }
    fn label(&self) -> Option<String> {
        Some("Render settings".into())
    }
    fn access_items(&self, rect: Rect, _: &astra::style::Styles) -> Vec<AccessItem> {
        let item = |label: String, rect| AccessItem {
            role: Role::Button,
            label,
            value: None,
            state: Default::default(),
            rect,
            active: false,
        };
        let title = Rect::from_xywh(rect.x(), rect.y(), rect.width(), TITLE);
        let mut items = vec![item("Render settings".into(), title)];
        if self.open.get_untracked() {
            let rows = astra::reactive::untrack(|| self.shown(rect));
            items.extend(
                rows.into_iter()
                    .flat_map(|(_, row, y)| self.parts(rect, row, y))
                    .map(|(_, area, name)| (name, area.intersect(rect)))
                    .filter(|(_, area)| !area.is_empty())
                    .map(|(name, area)| item(name, area)),
            );
        }
        items
    }
}

pub fn render_panel(o: Options, open: Signal<bool>) -> Element {
    let rows = vec![
        Row::Title("View"),
        Row::Checks(
            ("Normal visualization", o.normals),
            Some((178., "Wireframe", o.wireframe)),
        ),
        Row::Number("Height scale", o.height, (0., 2.), 3, ""),
        Row::Number("FOV", o.fov, (10., 170.), 0, " deg"),
        Row::Checks(("Auto rotate cam.", o.rotate), None),
        Row::Reset(o.eye),
        Row::Title("Render Options"),
        Row::Checks(("Plane", o.plane), None),
        Row::Checks(("Terrain", o.terrain), Some((140., "Water", o.water))),
        Row::Fold("Materials", signal(true)),
        Row::Text("Albedo"),
        Row::Number("Gamma", o.gamma, (0.1, 4.), 3, ""),
        Row::Checks(("Bypass albedo", o.bypass), None),
        Row::Checks(("Tonemap", o.tonemap), None),
        Row::Text("Normal Map"),
        Row::Number("Scaling", o.normal_scale, (0., 2.), 3, ""),
        Row::Fold("Lighting", signal(true)),
        Row::Number("Azimuth", o.azimuth, (0., 360.), 0, " deg"),
        Row::Number("Zenith", o.zenith, (1., 90.), 0, " deg"),
        Row::Checks(("Shadows", o.shadows), None),
    ];
    Element::new(RenderPanel {
        rows,
        open,
        scroll: 0.,
        texts: Vec::new(),
        title: TextCache::default(),
        held: None,
    })
}

/// Which node the viewer shows, and which of its ports each layer shows.
pub fn layer_panel(document: Document) -> Element {
    let icons = [
        parts::PALETTE,
        parts::PEAKS,
        parts::SPHERES,
        parts::ROUTE,
        parts::POINTS,
        parts::WAVES,
    ];
    let title = memo(move || {
        let graph = document.graph.get();
        let node = document.shown.get().and_then(|id| graph.node(id).cloned());
        node.map_or(String::new(), |n| n.title)
    });
    let pin = pin_button("Pin the viewer to this node", document.pinned, move || {
        document.shown.get_untracked()
    });
    let mut panel = Pins::layout()
        .at(
            |r| r,
            Painter::new(SizeHint::default(), |list, r| {
                list.fill_rounded_rect(r, 5., Color::BLACK.with_alpha(0.14));
            }),
        )
        .at(|r| Rect::from_xywh(r.x() + 9., r.y() + 8., 22., 22.), pin)
        .at(
            |r| Rect::from_xywh(r.x() + 38., r.y() + 10., 170., 20.),
            astra::widgets::Label::new(title),
        );
    for (i, icon) in icons.into_iter().enumerate() {
        let y = 36. + i as f32 * 31.;
        let (name, _) = LAYERS[i];
        let visible = document.visible[i];
        let eye = Press::new(
            format!("Show {name}"),
            Size::new(20., 20.),
            move |cx, state| {
                let icon = if state.on { parts::EYE } else { parts::EYE_OFF };
                let r = cx.rect();
                centred(cx, icon, r, 16., colour::TEXT);
            },
            move |_| visible.update(|v| *v = !*v),
        )
        .on(visible)
        .tip();
        let options = memo(move || {
            let ports = document.ports(i).into_iter();
            ports.map(|p| p.2).collect::<Vec<_>>()
        });
        let empty = memo(move || options.with(Vec::is_empty));
        panel = panel
            .at(
                move |r| Rect::from_xywh(r.x() + 13., r.y() + y + 5., 16., 16.),
                Painter::new(SizeHint::default(), move |list, r| {
                    Icon::paint(&icon, list, r, colour::TEXT);
                }),
            )
            .at(
                move |r| Rect::from_xywh(r.x() + 37., r.y() + y + 3., 20., 20.),
                eye,
            )
            .at(
                move |r| Rect::from_xywh(r.x() + 59., r.y() + y, 150., 26.),
                ComboBox::new(options, document.layers[i])
                    .named(name)
                    .placeholder(format!("Choose {name}..."))
                    .overlay()
                    .disabled(empty),
            );
    }
    panel.build()
}

/// Keeps a panel with the node it shows, whatever is selected.
pub fn pin_button(
    name: &str,
    pinned: Signal<Option<u64>>,
    current: impl Fn() -> Option<u64> + 'static,
) -> Element {
    let on = memo(move || pinned.get().is_some());
    Press::new(
        name,
        Size::new(22., 22.),
        |cx, state| {
            let color = if state.on {
                Color::from_hex(0x8BE9FD)
            } else {
                colour::TEXT
            };
            let r = cx.rect();
            centred(cx, parts::PIN, r, 22., color);
        },
        move |_| {
            let next = pinned.get_untracked().is_none().then(&current).flatten();
            pinned.set(next);
        },
    )
    .on(on)
    .tip()
}
