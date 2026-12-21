//! The node library: every node by category, as tiles with a picture of what it does, and
//! with search. A double click or Enter adds a node to the graph, and dragging one there puts
//! it in place. Resting on a tile explains the node on a card beside the library.
use super::design::{At, DOCK, Face, Pen, Sizes, Texts, category, pin};
use super::document::Document;
use super::library::{Spec, about, specs};
use super::parts::{Look, Paint, Pins, button};
use super::swatch::{ASPECT, Swatches, sign};
use super::{Panels, close_button, icons};
use astra::reactive::{Signal, signal};

use astra::render::{Border, GpuLayer};
use astra::ui::TimerId;
use astra::ui::{
    AccessItem, AccessState, Element, Event, EventCx, PaintCx, Propagation, Role, Widget,
};
use astra::widgets::TextField;
use astra::{CursorIcon, NamedKey, Point, PointerButton, Rect, ScrollDelta, Size, Vec2};
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;
use std::time::Duration;

/// The node being dragged to the graph and where the pointer is.
pub type Carried = Signal<Option<(usize, Point)>>;

/// The node explained on the card beside the library.
#[derive(Clone)]
pub struct Peek {
    spec: usize,
    /// Its tile, in the window.
    tile: Rect,
    /// Right edge of the library.
    edge: f32,
    picture: Option<GpuLayer>,
}
/// What the library shares with the rest of the window.
#[derive(Clone)]
pub struct Shared {
    pub carried: Carried,
    pub peek: Signal<Option<Peek>>,
    pub swatches: Rc<RefCell<Swatches>>,
}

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

/// Space around the tiles and between them.
const SIDE: f32 = 8.;
const BETWEEN: f32 = 6.;
/// From the left edge to the first tile, and from the last one to the right edge, where the
/// scroll bar is.
const MARGINS: (f32, f32) = (SIDE, 12.);
/// With more room than this for each tile there is another column.
const WIDEST: f32 = 148.;
/// A line of a tile's name, and the space above and below the name.
const LINE: f32 = 13.;
const PAD: f32 = 5.;
/// Mean width of a letter of a name.
const LETTER: f32 = 6.1;
/// How often the library looks for pictures that are ready.
const LOOK: Duration = Duration::from_millis(40);

/// A name in one line or two, cut between its words.
fn lines(name: &str, width: f32) -> (&str, Option<&str>) {
    let room = ((width - 2. * PAD) / LETTER) as usize;
    if name.len() <= room {
        return (name, None);
    }
    let bytes = name.as_bytes();
    let word = |i: usize| {
        bytes[i].is_ascii_uppercase()
            && (!bytes[i - 1].is_ascii_uppercase()
                || bytes.get(i + 1).is_some_and(u8::is_ascii_lowercase))
    };
    // Halves of about the same length read best.
    let cuts = (1..name.len()).filter(|&i| i <= room && word(i));
    match cuts.min_by_key(|&i| i.max(name.len() - i)) {
        Some(i) => (&name[..i], Some(&name[i..])),
        None => (name, None),
    }
}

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
            let row = Rect::from_xywh(4., *y, width - 9., sizes.tree_row - 1.);
            out.push((Item::Head(name, count), row));
            *y += sizes.tree_row;
            !query.is_empty() || open.contains(name)
        };
        let tiles = |nodes: &[usize], y: &mut f32, out: &mut Rows| {
            let room = width - MARGINS.0 - MARGINS.1;
            let columns = ((room / WIDEST).floor() as usize).clamp(2, 4);
            let wide = (room - BETWEEN * (columns - 1) as f32) / columns as f32;
            let picture = (wide * ASPECT).round();
            for row in nodes.chunks(columns) {
                // All tiles of a row are as high as the longest name needs.
                let two = row.iter().any(|&n| lines(all[n].name, wide).1.is_some());
                let height = picture + 2. * PAD + if two { 2. * LINE } else { LINE };
                for (i, &n) in row.iter().enumerate() {
                    let x = (MARGINS.0 + i as f32 * (wide + BETWEEN)).round();
                    let end = (MARGINS.0 + i as f32 * (wide + BETWEEN) + wide).round();
                    out.push((Item::Node(n), Rect::new(x, *y, end, *y + height)));
                }
                *y += height + BETWEEN;
            }
            *y += 2.;
        };
        if !head(group, found.len(), &mut y, &mut out) {
            continue;
        }
        let (direct, nested): (Vec<_>, Vec<_>) =
            found.into_iter().partition(|&n| all[n].category == group);
        if !direct.is_empty() {
            y += 4.;
            tiles(&direct, &mut y, &mut out);
        }
        for part in nested.chunk_by(|&a, &b| all[a].category == all[b].category) {
            if head(all[part[0]].category, part.len(), &mut y, &mut out) {
                tiles(part, &mut y, &mut out);
            }
        }
    }
    out
}

struct Browser {
    document: Document,
    open: Signal<BTreeSet<&'static str>>,
    query: Signal<String>,
    shared: Shared,
    sizes: Sizes,
    offset: f32,
    /// The node under the pointer that gets the card when the timer ends.
    resting: Option<(usize, TimerId)>,
    /// Looks for pictures that are ready.
    looking: Option<TimerId>,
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
        if let Some((i, r)) = self.stuck(rows)
            && r.translate(Vec2::new(area.x(), area.y())).contains(at)
        {
            return Some(rows[i].0.clone());
        }
        let p = Point::new(at.x - area.x(), at.y - area.y() + self.offset);
        let found = rows.iter().find(|(_, r)| r.contains(p));
        found.filter(|_| area.contains(at)).map(|(i, _)| i.clone())
    }
    /// The head of the category at the top while its tiles scroll by below it, and where it
    /// is in the visible part. The next category pushes it out.
    fn stuck(&self, rows: &Rows) -> Option<(usize, Rect)> {
        let group = |(i, (item, r)): (usize, &(Item, Rect))| match item {
            Item::Head(name, _) if !is_part(name) => Some((i, *r)),
            _ => None,
        };
        let heads = || rows.iter().enumerate().filter_map(group);
        let (i, r) = heads().take_while(|(_, r)| r.y() < self.offset).last()?;
        let next = heads().find(|(k, _)| *k > i).map(|(_, r)| r.y());
        let end = next.unwrap_or_else(|| Self::height(rows));
        let y = (end - self.offset - r.height() - 1.).min(0.);
        // A closed one just scrolls away.
        let open = matches!(rows.get(i + 1), Some((item, _)) if !matches!(item, Item::Head(n, _) if !is_part(n)));
        open.then(|| (i, Rect::from_xywh(r.x(), y, r.width(), r.height())))
    }
    /// Opens the card for a node, or closes it.
    fn explain(&self, area: Rect, rows: &Rows, node: Option<usize>) {
        let found = node.and_then(|n| rows.iter().find(|(i, _)| *i == Item::Node(n)));
        let peek = node.zip(found).map(|(spec, (_, r))| Peek {
            spec,
            tile: r.translate(Vec2::new(area.x(), area.y() - self.offset)),
            edge: area.max.x,
            picture: {
                let mut swatches = self.shared.swatches.borrow_mut();
                swatches.get(spec, true).or(swatches.get(spec, false))
            },
        });
        if peek.is_some() || self.shared.peek.get_untracked().is_some() {
            self.shared.peek.set(peek);
        }
    }
    /// Closes the card and forgets about the next one.
    fn hush(&mut self, cx: &mut EventCx<'_>) {
        if let Some((_, timer)) = self.resting.take() {
            cx.cancel_timer(timer);
        }
        self.explain(Rect::ZERO, &Rows::new(), None);
    }
    /// Follows the pointer from tile to tile: the first card waits until it rests, the next
    /// ones follow at once.
    fn rest(&mut self, cx: &mut EventCx<'_>, area: Rect, rows: &Rows, over: Option<&Item>) {
        let node = match over {
            Some(Item::Node(n)) => Some(*n),
            _ => None,
        };
        let shown = self.shared.peek.get_untracked().map(|p| p.spec);
        if node == shown.or(self.resting.map(|r| r.0)) {
            return;
        }
        match node {
            Some(n) if shown.is_none() => {
                self.hush(cx);
                let delay = cx.tooltip_delay();
                self.resting = Some((n, cx.start_timer(delay)));
            }
            Some(_) => self.explain(area, rows, node),
            None => self.hush(cx),
        }
        self.look(cx);
    }
    /// Comes back for pictures as long as some are on their way.
    fn look(&mut self, cx: &mut EventCx<'_>) {
        if self.looking.is_none() && self.shared.swatches.borrow().is_waiting() {
            self.looking = Some(cx.start_timer(LOOK));
        }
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
                    let inside = |n: &&str| is_part(n) && n.split('/').next() == Some(name);
                    // A category shows its nodes at the first click, not only its parts.
                    if !is_part(name) && !open.iter().any(&inside) {
                        open.extend(specs().iter().map(|s| s.category).filter(inside));
                    }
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
                    pen.text(r.x() + 22., y, label, Face::Button, ink);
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
                let look = category(spec.category);
                let (fill, edge) = match (chosen, hovered) {
                    (true, _) => (t.select, t.focus),
                    (_, true) => (t.hover, t.hover_border),
                    _ => (t.recess, t.edge),
                };
                pen.frame(r, 3., fill, edge);
                let picture = Rect::from_xywh(
                    r.x() + 1.,
                    r.y() + 1.,
                    r.width() - 2.,
                    (r.width() * ASPECT).round() - 1.,
                );
                self.picture(pen, spec, *n, picture);
                let ink = if chosen || hovered { bright } else { ink };
                let (first, second) = lines(spec.name, r.width());
                let y = picture.max.y + PAD + LINE / 2.;
                let (x, room) = (r.x() + PAD + 1., r.width() - 2. * PAD);
                pen.slot(*n);
                pen.fit(x, y, room, first, Face::Caption, ink);
                if let Some(second) = second {
                    pen.slot(specs().len() * 5 + *n);
                    pen.fit(x, y + LINE, room, second, Face::Caption, ink);
                }
                // The colour of the category, along the picture's foot.
                let foot = Rect::from_xywh(picture.x(), picture.max.y - 1., picture.width(), 1.);
                pen.fill(foot, 0., look.accent.with_alpha(0.55));
            }
        }
    }
    /// What a node does, or its sign.
    fn picture(&self, pen: &mut Pen<'_, '_>, spec: &Spec, n: usize, r: Rect) {
        let field = pen.styles.palette.field;
        pen.fill(r, 0., field);
        let accent = category(spec.category).accent;
        if let Some((icon, word)) = sign(spec) {
            let up = if word.is_empty() { 0. } else { 8. };
            let c = r.center();
            pen.icon(icon, c.x, c.y - up, 24., accent);
            pen.slot(specs().len() * 6 + n);
            let dim = pen.dim();
            pen.text_at(At::Middle, c.x, c.y + 15., word, Face::Small, dim);
        } else if let Some(picture) = self.shared.swatches.borrow_mut().get(n, false) {
            pen.cx.list().layer(r, picture);
        } else {
            let icon = category(spec.category).icon;
            pen.icon(
                icon,
                r.center().x,
                r.center().y,
                20.,
                accent.with_alpha(0.25),
            );
        }
    }
    /// Moves the keyboard to the next item in a direction.
    fn step(&mut self, area: Rect, key: NamedKey) {
        let rows = self.rows(area.width());
        let now = (self.cursor.as_ref()).and_then(|c| rows.iter().position(|(i, _)| i == c));
        let next = now.map_or(0, |i| neighbour(&rows, i, key));
        if let Some((item, r)) = rows.get(next) {
            self.cursor = Some(item.clone());
            self.offset = (self.offset)
                .max(r.max.y + 4. - area.height())
                // Not behind the head that stays at the top.
                .min(r.y() - self.sizes.tree_row - 4.)
                .clamp(0., Self::furthest(&rows, area.height()));
            let node = match item {
                Item::Node(n) => Some(*n),
                Item::Head(..) => None,
            };
            self.explain(area, &rows, node);
        }
    }
}
/// The item an arrow key leads to: left and right in reading order, up and down in columns.
fn neighbour(rows: &Rows, from: usize, key: NamedKey) -> usize {
    let r = rows[from].1;
    let off = |i: &usize| ((rows[*i].1.x() - r.x()).abs() * 10.) as i32;
    let row = |mut ids: Box<dyn Iterator<Item = usize> + '_>| {
        let first = ids.next()?;
        let y = rows[first].1.y();
        let all = std::iter::once(first).chain(ids.take_while(|i| rows[*i].1.y() == y));
        all.min_by_key(off)
    };
    let found = match key {
        NamedKey::ArrowDown => row(Box::new(
            (from + 1..rows.len()).filter(|&i| rows[i].1.y() > r.y()),
        )),
        NamedKey::ArrowUp => row(Box::new((0..from).rev().filter(|&i| rows[i].1.y() < r.y()))),
        NamedKey::ArrowRight => Some((from + 1).min(rows.len() - 1)),
        _ => from.checked_sub(1),
    };
    found.unwrap_or(from)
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
        let stuck = self.stuck(&rows);
        for (i, (item, r)) in rows.iter().enumerate() {
            if stuck.is_some_and(|s| s.0 == i) {
                continue;
            }
            let r = r.translate(Vec2::new(area.x(), area.y() - self.offset.round()));
            if !r.overlaps(area) {
                continue;
            }
            let picked = matches!(item, Item::Node(n) if Some(*n) == chosen);
            self.draw(&mut pen, item, r, over.as_ref() == Some(item), picked);
            if focused && self.cursor.as_ref() == Some(item) {
                let border = Border::new(2., pen.tones.focus);
                pen.cx.list().stroke_rounded_rect(r, 3., border);
            }
        }
        if let Some((i, r)) = stuck {
            let r = r.translate(Vec2::new(area.x(), area.y()));
            let item = &rows[i].0;
            let panel = pen.styles.palette.anchors.surface;
            let behind = Rect::new(area.x(), r.y(), area.max.x, r.max.y + 1.);
            pen.fill(behind, 0., panel);
            self.draw(&mut pen, item, r, over.as_ref() == Some(item), false);
            let edge = pen.tones.edge;
            pen.fill(
                Rect::new(area.x(), r.max.y, area.max.x, r.max.y + 1.),
                0.,
                edge,
            );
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
        if self.looking.is_none() && self.shared.swatches.borrow().is_waiting() {
            cx.request_animation();
        }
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
                        self.shared.carried.set(Some((*spec, *position)));
                        cx.set_cursor(CursorIcon::Grab);
                    }
                } else {
                    let rows = astra::reactive::untrack(|| self.rows(area.width()));
                    let over = self.hit(area, &rows, *position);
                    self.rest(cx, area, &rows, over.as_ref());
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
                self.hush(cx);
                cx.request_paint();
                return Propagation::Continue;
            }
            Event::AnimationFrame { .. } => {
                self.look(cx);
                return Propagation::Continue;
            }
            Event::Timer(timer) => {
                if self.looking == Some(*timer) {
                    self.looking = None;
                    if self.shared.swatches.borrow_mut().collect() {
                        cx.request_paint();
                        let shown = self.shared.peek.get_untracked();
                        if let Some(mut peek) = shown {
                            let large = self.shared.swatches.borrow_mut().get(peek.spec, true);
                            peek.picture = large.or(peek.picture);
                            self.shared.peek.set(Some(peek));
                        }
                    }
                } else if let Some((node, _)) = self.resting.take_if(|r| r.1 == *timer) {
                    let rows = astra::reactive::untrack(|| self.rows(area.width()));
                    self.explain(area, &rows, Some(node));
                }
                self.look(cx);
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
                self.hush(cx);
                match &item {
                    Some(Item::Head(name, _)) => {
                        // Folding the one at the top keeps it there.
                        if let Some((i, _)) = self.stuck(&rows)
                            && rows[i].0 == *item.as_ref().expect("matched")
                        {
                            self.offset = rows[i].1.y();
                        }
                        self.toggle(name);
                    }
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
                self.shared.carried.set(None);
                if let Some((spec, _, true)) = held
                    && let Some((rect, camera)) = self.document.view.get_untracked()
                    && rect.contains(*position)
                {
                    self.document.add(spec, camera.world(rect, *position));
                }
                cx.request_paint();
            }
            Event::FocusOut => {
                self.hush(cx);
                return Propagation::Continue;
            }
            Event::WindowFocusLost => {
                (self.held, self.thumb) = (None, None);
                self.hush(cx);
                self.shared.carried.set(None);
            }
            Event::Scroll { delta, .. } => {
                self.hush(cx);
                let by = match *delta {
                    ScrollDelta::Lines { y, .. } => y * 48.,
                    ScrollDelta::Pixels { y, .. } => y,
                };
                let rows = astra::reactive::untrack(|| self.rows(area.width()));
                self.offset = (self.offset - by).clamp(0., Self::furthest(&rows, area.height()));
                cx.request_paint();
            }
            Event::Key(k) if k.pressed => {
                if k.key.is(NamedKey::Escape) && self.held.is_some() {
                    self.held = None;
                    self.shared.carried.set(None);
                } else if k.key.is(NamedKey::Escape) && self.shared.peek.get_untracked().is_some() {
                    self.hush(cx);
                } else if let Some(key) = ARROWS.into_iter().find(|&a| k.key.is(a)) {
                    astra::reactive::untrack(|| self.step(area, key));
                    self.look(cx);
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
        let stuck = self.stuck(&rows);
        rows.iter()
            .enumerate()
            .map(|(i, (item, r))| {
                let r = match stuck {
                    Some((k, at)) if k == i => at.translate(Vec2::new(rect.x(), rect.y())),
                    _ => r.translate(Vec2::new(rect.x(), rect.y() - self.offset)),
                };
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

const ARROWS: [NamedKey; 4] = [
    NamedKey::ArrowDown,
    NamedKey::ArrowUp,
    NamedKey::ArrowLeft,
    NamedKey::ArrowRight,
];
/// The categories that are open at first.
const OPEN: [&str; 7] = [
    "World",
    "Boundaries",
    "Debug",
    "Erosion",
    "Erosion/Hydraulic",
    "Erosion/Water",
    "Erosion/Stratify",
];

pub fn panel(document: Document, panels: Panels, shared: &Shared, sizes: Sizes) -> Element {
    let open = signal(BTreeSet::from(OPEN));
    let query = panels.query;
    let count = specs().len();
    let foot = 42.;
    let browser = Browser {
        document,
        open,
        query,
        shared: shared.clone(),
        sizes,
        offset: 0.,
        resting: None,
        looking: None,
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

/// The card that explains a node beside its tile.
pub fn card(peek: Signal<Option<Peek>>) -> Element {
    const WIDE: f32 = 264.;
    const INSET: f32 = 12.;
    const ROW: f32 = 18.;
    Paint::with(move |pen| {
        let Some(peek) = peek.get() else {
            return;
        };
        let window = pen.rect();
        let spec = &specs()[peek.spec];
        let look = category(spec.category);
        let t = pen.tones;
        let (dim, ink, bright) = (pen.dim(), pen.ink(), pen.bright());
        let picture = (sign(spec).is_none()).then(|| ((WIDE - 2.) * ASPECT).round());
        let room = WIDE - 2. * INSET;
        let text = pen.paragraph((0., 0.), room, about(spec.name), Face::Ui, None);
        let ports = spec.inputs.len().max(spec.outputs.len()) as f32;
        let top = picture.unwrap_or(0.) + 1.;
        let height = top + 50. + text + 14. + ports * ROW + 36.;
        let y = (peek.tile.y() - 1.)
            .min(window.max.y - height - 8.)
            .max(window.y() + 8.);
        let r = Rect::from_xywh(peek.edge + 10., y.round(), WIDE, height);
        pen.shadow(r);
        pen.frame(r, 4., t.overlay, t.hover_border);
        if let Some(tall) = picture {
            let area = Rect::from_xywh(r.x() + 1., r.y() + 1., WIDE - 2., tall);
            match &peek.picture {
                Some(picture) => pen.cx.list().layer(area, picture.clone()),
                None => pen.fill(area, 0., t.recess),
            }
        }
        let x = r.x() + INSET;
        let mut y = r.y() + top + 17.;
        pen.icon(look.icon, x + 8., y, 16., look.accent);
        pen.fit(x + 23., y, room - 23., spec.name, Face::Strong, bright);
        y += 17.;
        let path = spec.category.replace('/', "  ›  ");
        pen.fit(x + 23., y, room - 23., &path, Face::Small, look.accent);
        y += 16.;
        pen.slot(0);
        pen.paragraph((x, y), room, about(spec.name), Face::Ui, Some(ink));
        y += text + 8.;
        // Inputs on the left and outputs on the right, as on the node itself.
        pen.slot(4);
        pen.fill(Rect::from_xywh(r.x() + 1., y, WIDE - 2., 1.), 0., t.rule);
        y += 6.;
        for (i, (kind, name)) in spec.inputs.iter().enumerate() {
            let y = y + (i as f32 + 0.5) * ROW;
            pen.dot(x + 3., y, 3., pin(kind));
            pen.fit(x + 12., y, room / 2. - 14., name, Face::Small, ink);
        }
        for (i, (kind, name)) in spec.outputs.iter().enumerate() {
            let y = y + (i as f32 + 0.5) * ROW;
            pen.dot(r.max.x - INSET - 3., y, 3., pin(kind));
            pen.text_at(At::End, r.max.x - INSET - 12., y, name, Face::Small, ink);
        }
        y += ports * ROW + 6.;
        let foot = Rect::new(r.x() + 1., y, r.max.x - 1., r.max.y - 1.);
        pen.fill(foot, 3., t.recess);
        let hint = "Double-click to add, or drag to the graph";
        pen.text(x, foot.center().y, hint, Face::Small, dim);
    })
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
    use astra::text::FontSystem;
    use astra::ui::{InputEvent, Ui};

    #[test]
    fn the_list_is_laid_out_as_in_the_design() {
        let open = BTreeSet::from(OPEN);
        let rows = rows(&open, "", 248., WIDE);
        let at = |item: &Item| rows.iter().find(|(i, _)| i == item).map(|(_, r)| *r);
        // Measured from the specification, whose list starts at 150.
        let first = at(&Item::Head("World", 12)).unwrap();
        assert_eq!((first.x(), first.y(), first.width()), (4., 0., 239.));
        // Two columns of the same width, up to the scroll bar.
        let left = at(&Item::Node(find("Bulkify").unwrap())).unwrap();
        let right = at(&Item::Node(find("Falloff").unwrap())).unwrap();
        assert_eq!((left.x(), right.max.x), (8., 236.));
        assert_eq!((left.y(), left.height()), (right.y(), right.height()));
        assert_eq!((left.width(), right.x() - left.max.x), (111., 6.));
        assert_eq!(
            rows.iter()
                .filter(|(i, _)| matches!(i, Item::Head(..)))
                .count(),
            19
        );
        for pair in rows.windows(2) {
            assert!(!pair[0].1.overlaps(pair[1].1));
        }
    }

    #[test]
    fn a_wide_library_has_more_columns() {
        let open = BTreeSet::from(OPEN);
        for (width, columns) in [(180., 2), (248., 2), (480., 3)] {
            let rows = rows(&open, "", width, WIDE);
            let first = rows.iter().find(|(i, _)| matches!(i, Item::Node(_)));
            let y = first.unwrap().1.y();
            assert_eq!(rows.iter().filter(|r| r.1.y() == y).count(), columns);
            assert!(rows.iter().all(|r| r.1.max.x <= width));
        }
    }

    #[test]
    fn long_names_break_between_words() {
        assert_eq!(lines("Thermal", 111.), ("Thermal", None));
        let long = lines("HydraulicProcedural", 111.);
        assert_eq!(long, ("Hydraulic", Some("Procedural")));
        let long = lines("HydraulicStreamLog", 111.);
        assert_eq!(long, ("Hydraulic", Some("StreamLog")));
        assert_eq!(
            lines("CloudSDFOfNothing", 90.),
            ("CloudSDF", Some("OfNothing"))
        );
    }

    #[test]
    fn arrows_follow_the_columns() {
        let rows = rows(&BTreeSet::from(OPEN), "", 248., WIDE);
        let place = |name: &str| {
            let node = Item::Node(find(name).unwrap());
            rows.iter().position(|(i, _)| *i == node).unwrap()
        };
        let (from, below) = (place("Falloff"), place("ZeroedEdges"));
        assert_eq!(neighbour(&rows, from, NamedKey::ArrowDown), below);
        assert_eq!(neighbour(&rows, below, NamedKey::ArrowUp), from);
        assert_eq!(
            neighbour(&rows, from, NamedKey::ArrowLeft),
            place("Bulkify")
        );
        assert_eq!(neighbour(&rows, 0, NamedKey::ArrowUp), 0);
        let last = rows.len() - 1;
        assert_eq!(neighbour(&rows, last, NamedKey::ArrowDown), last);
    }

    /// The library alone in a window, 248 wide.
    fn alone() -> (Ui, Document, Panels, Shared) {
        let (document, panels) = (Document::new(), Panels::new());
        let shared = Shared {
            carried: signal(None),
            peek: signal(None),
            swatches: Rc::new(RefCell::new(Swatches::new(true))),
        };
        let root = panel(document, panels, &shared, WIDE);
        let theme = astra::style::Theme::editor_dark();
        let mut ui = Ui::with_theme(FontSystem::without_system_fonts(), theme, root);
        ui.set_size(Size::new(248., 900.));
        ui.frame(Duration::ZERO);
        (ui, document, panels, shared)
    }
    fn press(ui: &mut Ui, at: Point) {
        ui.handle_input(InputEvent::PointerMove(at));
        for pressed in [true, false] {
            ui.handle_input(InputEvent::PointerButton {
                button: PointerButton::Primary,
                pressed,
            });
        }
    }

    #[test]
    fn a_resting_pointer_gets_the_card() {
        let (mut ui, _, _, shared) = alone();
        let shown = || shared.peek.get_untracked().map(|p| specs()[p.spec].name);
        let wait = Duration::from_secs(1);
        // The first tile, below the head of its category.
        ui.handle_input(InputEvent::PointerMove(Point::new(50., 130.)));
        ui.frame(Duration::from_millis(10));
        assert_eq!(shown(), None);
        ui.frame(wait);
        assert_eq!(shown(), Some("WorldSketch"));
        assert!(shared.peek.get_untracked().unwrap().picture.is_some());
        // The next one follows without a wait.
        ui.handle_input(InputEvent::PointerMove(Point::new(180., 130.)));
        assert_eq!(shown(), Some("RegionMap"));
        ui.handle_input(InputEvent::PointerLeave);
        assert_eq!(shown(), None);
        // Once it is quiet, nothing asks for more frames.
        ui.frame(2 * wait);
        ui.frame(3 * wait);
        assert_eq!(ui.next_timer(), None);
    }

    #[test]
    fn the_head_at_the_top_folds_its_category() {
        let (mut ui, _, _, _) = alone();
        let heads = |ui: &Ui| {
            let tree = ui.access_tree();
            let label = |name: &str| tree.nodes.iter().any(|n| n.label.as_deref() == Some(name));
            (label("World"), label("RegionMask"))
        };
        ui.handle_input(InputEvent::PointerMove(Point::new(50., 300.)));
        let delta = ScrollDelta::Pixels { x: 0., y: -60. };
        ui.handle_input(InputEvent::Scroll(delta));
        ui.frame(Duration::from_millis(20));
        assert_eq!(heads(&ui), (true, true));
        press(&mut ui, Point::new(100., 80.));
        ui.frame(Duration::from_millis(40));
        assert_eq!(heads(&ui), (true, false));
    }

    #[test]
    fn a_search_opens_what_it_finds() {
        let rows = rows(&BTreeSet::new(), "hydraulicp", 248., WIDE);
        let names: Vec<_> = rows.iter().map(|(i, _)| i.clone()).collect();
        assert_eq!(names.len(), 4);
        assert_eq!(names[0], Item::Head("Erosion", 2));
    }
}
