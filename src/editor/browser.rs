//! The node library: every node by category, with search. A double click or Enter adds a
//! node to the graph, and dragging one there puts it in place.
use super::design::{At, DOCK, Face, Pen, Sizes, Texts, category};
use super::document::Document;
use super::library::{about, specs};
use super::parts::{Look, Paint, Pins, button};
use super::{Panels, close_button, icons};
use astra::reactive::{Signal, signal};

use astra::ui::{
    AccessItem, AccessState, Element, Event, EventCx, PaintCx, Propagation, Role, Widget,
};
use astra::widgets::TextField;
use astra::{CursorIcon, NamedKey, Point, PointerButton, Rect, ScrollDelta, Size, Vec2};
use std::collections::BTreeSet;
use std::rc::Rc;

/// The node being dragged to the graph and where the pointer is.
pub type Carried = Signal<Option<(usize, Point)>>;

#[derive(Clone, Debug, PartialEq)]
enum Item {
    /// A category such as `Erosion`, or a part of one such as `Erosion/Water`, and how many
    /// nodes are in it.
    Head(&'static str, usize),
    /// A node, by its place in the list of all.
    Node(usize),
}
/// Items and where they are, from the top left of the list.
type Rows = Vec<(Item, Rect)>;

const CELL: f32 = 24.;
/// Names up to this length share a row with another.
const SHORT: usize = 12;

fn is_part(head: &str) -> bool {
    head.contains('/')
}
fn matches(spec: usize, query: &str) -> bool {
    query.is_empty() || specs()[spec].name.to_lowercase().contains(query)
}

/// Lays the list out for a panel of this width.
fn rows(open: &BTreeSet<&'static str>, query: &str, width: f32, sizes: Sizes) -> Rows {
    let mut out = Rows::new();
    let mut y = 0.;
    let mut i = 0;
    let all = specs();
    while i < all.len() {
        let group = all[i].group();
        let end = i + all[i..].iter().take_while(|s| s.group() == group).count();
        let found: Vec<usize> = (i..end).filter(|&n| matches(n, query)).collect();
        i = end;
        if found.is_empty() {
            continue;
        }
        let head = |name: &'static str, count, y: &mut f32, out: &mut Rows| {
            let x = if is_part(name) { 18. } else { 4. };
            let row = Rect::from_xywh(x, *y, width - x - 5., sizes.tree_row - 1.);
            out.push((Item::Head(name, count), row));
            *y += sizes.tree_row;
            !query.is_empty() || open.contains(name)
        };
        let cells = |nodes: &[usize], indent: f32, y: &mut f32, out: &mut Rows| {
            let room = width - indent - 12.;
            let half = ((room - 2.) / 2.).floor();
            let mut second = false;
            for &n in nodes {
                let wide = sizes.compact || all[n].name.len() > SHORT;
                if wide && second {
                    second = false;
                    *y += CELL;
                }
                let x = if second { indent + half + 2. } else { indent };
                let w = if wide { room } else { half };
                out.push((Item::Node(n), Rect::from_xywh(x, *y, w, CELL - 2.)));
                second = !wide && !second;
                if !second {
                    *y += CELL;
                }
            }
            if second {
                *y += CELL;
            }
            *y += 4.;
        };
        if !head(group, found.len(), &mut y, &mut out) {
            continue;
        }
        let (direct, nested): (Vec<_>, Vec<_>) =
            found.into_iter().partition(|&n| all[n].category == group);
        if !direct.is_empty() {
            y += 4.;
            cells(&direct, 12., &mut y, &mut out);
        }
        for part in nested.chunk_by(|&a, &b| all[a].category == all[b].category) {
            if head(all[part[0]].category, part.len(), &mut y, &mut out) {
                cells(part, 30., &mut y, &mut out);
            }
        }
    }
    out
}

struct Browser {
    document: Document,
    open: Signal<BTreeSet<&'static str>>,
    query: Signal<String>,
    carried: Carried,
    sizes: Sizes,
    offset: f32,
    /// The item the keyboard is on.
    cursor: Option<Item>,
    /// The node under a held button, where it was pressed, and whether it moved.
    held: Option<(usize, Point, bool)>,
    /// Where the thumb of the scroll bar was taken, and the offset then.
    thumb: Option<(f32, f32)>,
    pointer: Option<Point>,
    texts: Texts,
}
impl Browser {
    fn rows(&self, width: f32) -> Rows {
        let query = self.query.get().trim().to_lowercase();
        self.open.with(|open| rows(open, &query, width, self.sizes))
    }
    fn height(rows: &Rows) -> f32 {
        rows.last().map_or(0., |(_, r)| r.max.y + 6.)
    }
    fn furthest(rows: &Rows, room: f32) -> f32 {
        (Self::height(rows) - room).max(0.)
    }
    fn hit(&self, area: Rect, rows: &Rows, at: Point) -> Option<Item> {
        let p = Point::new(at.x - area.x(), at.y - area.y() + self.offset);
        let found = rows.iter().find(|(_, r)| r.contains(p));
        found.filter(|_| area.contains(at)).map(|(i, _)| i.clone())
    }
    fn bar(&self, area: Rect, rows: &Rows) -> Option<Rect> {
        let furthest = Self::furthest(rows, area.height());
        (furthest > 0.).then(|| {
            let room = area.height();
            let length = (room * room / (room + furthest)).max(42.).round();
            let y = area.y() + ((room - length) * self.offset / furthest).round();
            Rect::from_xywh(area.max.x - 6., y, 4., length)
        })
    }
    fn toggle(&self, name: &'static str) {
        if self.query.get_untracked().trim().is_empty() {
            self.open.update(|open| {
                if !open.remove(name) {
                    open.insert(name);
                }
            });
        }
    }
    fn add(&self, spec: usize) {
        if let Some((_, camera)) = self.document.view.get_untracked() {
            self.document.add(spec, camera.center);
        }
    }
    fn draw(&self, pen: &mut Pen<'_, '_>, item: &Item, r: Rect, hovered: bool, chosen: bool) {
        let y = r.y() + (r.height() / 2.).round();
        let t = pen.tones;
        let panel = pen.styles.palette.anchors.surface;
        let (dim, ink, bright) = (pen.dim(), pen.ink(), pen.bright());
        match item {
            Item::Head(name, count) => {
                let part = is_part(name);
                let open = self.open.with(|o| o.contains(name))
                    || !self.query.with(|q| q.trim().is_empty());
                let fill = if hovered {
                    t.hover
                } else if open && !part {
                    t.header
                } else {
                    panel
                };
                pen.fill(r, 2., fill);
                let look = category(name);
                let arrow = if open { icons::DOWN } else { icons::RIGHT };
                pen.icon(arrow, r.x() + 11., y, 12., dim);
                let label = name.rsplit('/').next().unwrap_or(name);
                // Heads come after all nodes in the list of texts.
                let place = specs().iter().position(|s| s.category.starts_with(name));
                pen.slot(specs().len() * (1 + usize::from(part)) + place.unwrap_or(0));
                if part {
                    pen.text(r.x() + 26., y, label, Face::Button, ink);
                } else {
                    pen.icon(look.icon, r.x() + 31., y, 16., look.accent);
                    pen.text(r.x() + 48., y, label, Face::Strong, look.accent);
                }
                pen.slot(specs().len() * (3 + usize::from(part)) + place.unwrap_or(0));
                pen.text_at(
                    At::End,
                    r.max.x - 11.,
                    y,
                    &count.to_string(),
                    Face::Small,
                    dim,
                );
            }
            Item::Node(n) => {
                let spec = &specs()[*n];
                let fill = match (chosen, hovered) {
                    (true, _) => t.select,
                    (_, true) => t.hover,
                    _ => t.recess,
                };
                pen.fill(r, 2., fill);
                let (face, color) = match (chosen, hovered) {
                    (true, _) => (Face::Caption, bright),
                    (_, true) => (Face::Small, bright),
                    _ => (Face::Small, category(spec.category).accent),
                };
                pen.slot(*n);
                pen.fit(r.x() + 8., y, r.width() - 12., spec.name, face, color);
            }
        }
    }
    /// Moves the keyboard to the next item in a direction.
    fn step(&mut self, area: Rect, forward: bool) {
        let rows = self.rows(area.width());
        let now = (self.cursor.as_ref()).and_then(|c| rows.iter().position(|(i, _)| i == c));
        let next = match (now, forward) {
            (Some(i), true) => (i + 1).min(rows.len().saturating_sub(1)),
            (Some(i), false) => i.saturating_sub(1),
            (None, _) => 0,
        };
        if let Some((item, r)) = rows.get(next) {
            self.cursor = Some(item.clone());
            self.offset = (self.offset)
                .max(r.max.y + 4. - area.height())
                .min(r.y() - 4.)
                .clamp(0., Self::furthest(&rows, area.height()));
        }
    }
}
impl Widget for Browser {
    fn paint(&mut self, cx: &mut PaintCx<'_>) {
        let area = cx.rect();
        let rows = self.rows(area.width());
        self.offset = self.offset.clamp(0., Self::furthest(&rows, area.height()));
        // The kind of the node whose settings are open.
        let chosen = self
            .document
            .edited
            .get()
            .and_then(|id| self.document.settings(id));
        let chosen = chosen.map(|s| s.spec);
        let over = if cx.is_hovered() && self.held.is_none() && self.thumb.is_none() {
            self.pointer.and_then(|p| self.hit(area, &rows, p))
        } else {
            None
        };
        let focused = cx.shows_focus();
        let mut texts = std::mem::take(&mut self.texts);
        cx.list().push_clip(area);
        let mut pen = Pen::new(cx, &mut texts);
        for (item, r) in &rows {
            let r = r.translate(Vec2::new(area.x(), area.y() - self.offset.round()));
            if !r.overlaps(area) {
                continue;
            }
            let picked = matches!(item, Item::Node(n) if Some(*n) == chosen);
            self.draw(&mut pen, item, r, over.as_ref() == Some(item), picked);
            if focused && self.cursor.as_ref() == Some(item) {
                let border = astra::render::Border::new(2., pen.tones.focus);
                pen.cx.list().stroke_rounded_rect(r, 2., border);
            }
        }
        if rows.is_empty() {
            let dim = pen.dim();
            pen.slot(0);
            pen.text(
                area.x() + 18.,
                area.y() + 20.,
                "No matching nodes",
                Face::Ui,
                dim,
            );
        }
        if let Some(bar) = self.bar(area, &rows) {
            let color = pen.tones.hover_border;
            pen.fill(bar, 2., color);
        }
        cx.list().pop_clip();
        self.texts = texts;
    }
    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Propagation {
        let area = cx.rect();
        match event {
            Event::PointerMove { position } => {
                self.pointer = Some(*position);
                if let Some((from, offset)) = self.thumb {
                    let rows = astra::reactive::untrack(|| self.rows(area.width()));
                    let furthest = Self::furthest(&rows, area.height());
                    let room = area.height() - self.bar(area, &rows).map_or(0., |b| b.height());
                    let by = (position.y - from) * furthest / room.max(1.);
                    self.offset = (offset + by).clamp(0., furthest);
                } else if let Some((spec, from, moved)) = &mut self.held {
                    let away = (position.x - from.x).abs() + (position.y - from.y).abs();
                    if *moved || away > 5. {
                        *moved = true;
                        self.carried.set(Some((*spec, *position)));
                        cx.set_cursor(CursorIcon::Grab);
                    }
                } else {
                    let rows = astra::reactive::untrack(|| self.rows(area.width()));
                    let over = self.hit(area, &rows, *position);
                    cx.set_cursor(if over.is_some() {
                        CursorIcon::Pointer
                    } else {
                        CursorIcon::Default
                    });
                }
                cx.request_paint();
                return Propagation::Continue;
            }
            Event::PointerLeave => {
                self.pointer = None;
                cx.request_paint();
                return Propagation::Continue;
            }
            Event::PointerDown {
                position,
                button: PointerButton::Primary,
                clicks,
            } => {
                let rows = astra::reactive::untrack(|| self.rows(area.width()));
                let bar = self.bar(area, &rows);
                if bar.is_some_and(|b| b.inflate(4., 0.).contains(*position)) {
                    self.thumb = Some((position.y, self.offset));
                    return Propagation::Stop;
                }
                let item = self.hit(area, &rows, *position);
                match &item {
                    Some(Item::Head(name, _)) => self.toggle(name),
                    Some(Item::Node(n)) if clicks % 2 == 0 => self.add(*n),
                    Some(Item::Node(n)) => {
                        self.held = Some((*n, *position, false));
                        self.document.status.set(about(specs()[*n].name).into());
                    }
                    None => {}
                }
                self.cursor = item;
                cx.request_paint();
            }
            Event::PointerUp { position, .. } => {
                self.thumb = None;
                let held = self.held.take();
                self.carried.set(None);
                if let Some((spec, _, true)) = held
                    && let Some((rect, camera)) = self.document.view.get_untracked()
                    && rect.contains(*position)
                {
                    self.document.add(spec, camera.world(rect, *position));
                }
                cx.request_paint();
            }
            Event::WindowFocusLost => {
                (self.held, self.thumb) = (None, None);
                self.carried.set(None);
            }
            Event::Scroll { delta, .. } => {
                let by = match *delta {
                    ScrollDelta::Lines { y, .. } => y * 2. * CELL,
                    ScrollDelta::Pixels { y, .. } => y,
                };
                let rows = astra::reactive::untrack(|| self.rows(area.width()));
                self.offset = (self.offset - by).clamp(0., Self::furthest(&rows, area.height()));
                cx.request_paint();
            }
            Event::Key(k) if k.pressed => {
                if k.key.is(NamedKey::Escape) && self.held.is_some() {
                    self.held = None;
                    self.carried.set(None);
                } else if k.key.is(NamedKey::ArrowDown) || k.key.is(NamedKey::ArrowUp) {
                    let forward = k.key.is(NamedKey::ArrowDown);
                    astra::reactive::untrack(|| self.step(area, forward));
                } else if k.key.is(NamedKey::Enter) {
                    match self.cursor.clone() {
                        Some(Item::Head(name, _)) => self.toggle(name),
                        Some(Item::Node(n)) => self.add(n),
                        None => return Propagation::Continue,
                    }
                } else {
                    return Propagation::Continue;
                }
                cx.request_paint();
            }
            _ => return Propagation::Continue,
        }
        Propagation::Stop
    }
    fn accepts_focus(&self) -> bool {
        true
    }
    fn role(&self) -> Role {
        Role::List
    }
    fn label(&self) -> Option<String> {
        Some("Node library".into())
    }
    fn access_items(&self, rect: Rect, _: &astra::style::Styles) -> Vec<AccessItem> {
        let rows = astra::reactive::untrack(|| self.rows(rect.width()));
        rows.iter()
            .map(|(item, r)| {
                let r = r.translate(Vec2::new(rect.x(), rect.y() - self.offset));
                (item, r.intersect(rect))
            })
            .filter(|(_, r)| !r.is_empty())
            .map(|(item, r)| AccessItem {
                role: Role::ListItem,
                label: match item {
                    Item::Head(name, _) => name.rsplit('/').next().unwrap_or(name).to_owned(),
                    Item::Node(n) => specs()[*n].name.into(),
                },
                value: None,
                state: AccessState::default(),
                rect: r,
                active: self.cursor.as_ref() == Some(item),
            })
            .collect()
    }
}

/// The categories that are open at first.
const OPEN: [&str; 6] = [
    "Boundaries",
    "Debug",
    "Erosion",
    "Erosion/Hydraulic",
    "Erosion/Water",
    "Erosion/Stratify",
];

pub fn panel(document: Document, panels: Panels, carried: Carried, sizes: Sizes) -> Element {
    let open = signal(BTreeSet::from(OPEN));
    let query = panels.query;
    let count = specs().len();
    let foot = 42.;
    let browser = Browser {
        document,
        open,
        query,
        carried,
        sizes,
        offset: 0.,
        cursor: None,
        held: None,
        thumb: None,
        pointer: None,
        texts: Texts::default(),
    };
    let half = |r: Rect, second: bool| {
        let w = r.width() / 2.;
        let x = r.x() + 8. + if second { w - 2. } else { 0. };
        Rect::from_xywh(x, r.max.y - 34., w - 12., 26.)
    };
    let size = Size::new(100., 26.);
    Pins::layout()
        .at(
            |r| r,
            Paint::with(move |pen| {
                let r = pen.rect();
                let panel = pen.styles.palette.anchors.surface;
                pen.fill(r, 0., panel);
                let top = Rect::from_xywh(r.x(), r.y(), r.width(), DOCK);
                pen.dock(top, "Node Library", icons::LIBRARY, 146.);
                let dim = pen.dim();
                let y = top.center().y;
                if sizes.compact {
                    pen.text_at(
                        At::End,
                        r.max.x - 12.,
                        y,
                        &count.to_string(),
                        Face::Small,
                        dim,
                    );
                } else {
                    let text = format!("{count} nodes");
                    pen.text_at(At::End, r.max.x - 12., y, &text, Face::Small, dim);
                }
                let edge = pen.tones.edge;
                pen.fill(
                    Rect::from_xywh(r.x(), r.max.y - foot, r.width(), 1.),
                    0.,
                    edge,
                );
            }),
        )
        .at(
            |r| Rect::from_xywh(r.x() + 122., r.y() + 4., 20., 20.),
            close_button("Close the node library", panels.library_open),
        )
        .at(
            |r| Rect::from_xywh(r.x() + 8., r.y() + DOCK + 8., r.width() - 16., 26.),
            TextField::new(query)
                .placeholder("Search nodes")
                .leading_icon(icons::SEARCH)
                .named("Search nodes"),
        )
        .at(
            move |r| Rect::new(r.x(), r.y() + 70., r.max.x, r.max.y - foot),
            Element::new(browser),
        )
        .at(
            move |r| half(r, false),
            button(
                "Expand all",
                icons::EXPAND,
                if sizes.compact {
                    "Expand"
                } else {
                    "Expand all"
                },
                false,
                Look::Plain,
                size,
                move |_| {
                    open.set(
                        specs()
                            .iter()
                            .flat_map(|s| [s.group(), s.category])
                            .collect(),
                    );
                },
            ),
        )
        .at(
            move |r| half(r, true),
            button(
                "Fold all",
                icons::FOLD,
                if sizes.compact { "Fold" } else { "Fold all" },
                false,
                Look::Plain,
                size,
                move |_| {
                    open.set(BTreeSet::new());
                },
            ),
        )
        .build()
}

/// The name of the carried node beside the pointer.
pub fn ghost(carried: Carried) -> Element {
    Paint::with(move |pen| {
        let Some((spec, at)) = carried.get() else {
            return;
        };
        let spec = &specs()[spec];
        let look = category(spec.category);
        let width = 44. + spec.name.len() as f32 * 7.4;
        let r = Rect::from_xywh(at.x + 12., at.y + 6., width, 26.);
        pen.shadow(r);
        let edge = pen.tones.edge;
        pen.frame(r, 4., look.title, edge);
        let bright = pen.bright();
        pen.icon(look.icon, r.x() + 16., r.center().y, 16., bright);
        pen.text(r.x() + 30., r.center().y, spec.name, Face::Strong, bright);
    })
}

/// A list of nodes to choose from beside the pointer or below `anchor`. `offers` are the
/// kinds and what choosing them does.
pub fn picker<T: Clone + 'static>(
    cx: &mut EventCx<'_>,
    anchor: Rect,
    offers: Vec<(usize, T)>,
    pick: impl Fn(T) + 'static,
) {
    let pick = Rc::new(pick);
    let entries = offers.into_iter().map(|(kind, offer)| {
        let spec = &specs()[kind];
        let (icon, color) = super::node_look(spec.name);
        let pick = pick.clone();
        astra::widgets::MenuEntry::item(spec.name, icon, move |_| pick(offer.clone())).tint(color)
    });
    astra::widgets::Dropdown::new(entries.collect())
        .width(244.)
        .searchable("Search nodes", "No matching nodes")
        .open_at(cx, anchor);
}

#[cfg(test)]
mod tests {
    use super::super::{design::WIDE, library::find};
    use super::*;

    #[test]
    fn the_list_is_laid_out_as_in_the_design() {
        let open = BTreeSet::from(OPEN);
        let rows = rows(&open, "", 248., WIDE);
        let at = |item: &Item| rows.iter().find(|(i, _)| i == item).map(|(_, r)| *r);
        // Measured from the specification, whose list starts at 150.
        let first = at(&Item::Head("Boundaries", 4)).unwrap();
        assert_eq!((first.x(), first.y(), first.width()), (4., 0., 239.));
        let node = at(&Item::Node(find("HydraulicParticle").unwrap())).unwrap();
        assert_eq!((node.x(), node.y() + 150.), (30., 418.));
        assert_eq!(
            rows.iter()
                .filter(|(i, _)| matches!(i, Item::Head(..)))
                .count(),
            18
        );
        for pair in rows.windows(2) {
            assert!(!pair[0].1.overlaps(pair[1].1));
        }
    }

    #[test]
    fn a_search_opens_what_it_finds() {
        let rows = rows(&BTreeSet::new(), "hydraulicp", 248., WIDE);
        let names: Vec<_> = rows.iter().map(|(i, _)| i.clone()).collect();
        assert_eq!(names.len(), 4);
        assert_eq!(names[0], Item::Head("Erosion", 2));
    }
}
