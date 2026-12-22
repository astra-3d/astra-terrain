//! Astra Terrain: a node editor for landscapes in Astra's editor look, built from its public
//! API. The design is specified in `docs/astra-terrain/`, and what the nodes are called and
//! how they are set is modelled on Hesiod (see `docs/hesiod-gui-reference.md` in the Astra
//! repository). What they compute is Astra Terrain's own.
mod bars;
mod browser;
mod defaults;
mod design;
mod document;
mod eval;
mod field;
mod icons;
mod library;
mod network;
mod nodes;
mod noise;
mod overlay;
mod parts;
mod properties;
mod swatch;
mod thumb;
mod units;
mod viewer;
mod welcome;

use astra::layout::Axis;
use astra::reactive::{Signal, memo, signal};
use astra::style::EditorTones;
use astra::ui::{ArrangeCx, Element, Event, EventCx, KeyEvent, PaintCx, Propagation, Widget};
use astra::widgets::{Dialog, Dynamic, Icon};
use astra::{Color, FileDialogMode, FileDialogRequest, Key, Rect, Size};
use design::{COMPACT, GAP, ROOMY, STATUS, WIDE};
use document::Document;
use eval::{Job, Worker};
use parts::{Grip, Press};
use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::sync::atomic::Ordering::Relaxed;
use viewer::Options;

/// Panels, as the user sized and hid them.
#[derive(Clone, Copy)]
struct Panels {
    /// Widths of the node library and of the details, and the viewport's height, once
    /// someone moved a handle. Until then they follow the window.
    library: Signal<f32>,
    details: Signal<f32>,
    viewport: Signal<f32>,
    library_open: Signal<bool>,
    details_open: Signal<bool>,
    viewport_open: Signal<bool>,
    graph_open: Signal<bool>,
    preview_open: Signal<bool>,
    layers_open: Signal<bool>,
    lighting_open: Signal<bool>,
    /// What the node library is searched for.
    query: Signal<String>,
    /// Dragging in the graph moves the view.
    hand: Signal<bool>,
    /// The window is too small for the wide sizes.
    compact: Signal<bool>,
}

impl Panels {
    /// All open, with the sizes of the design until the window says otherwise.
    fn new() -> Self {
        Self {
            library: signal(WIDE.library),
            details: signal(WIDE.details),
            viewport: signal(492.),
            library_open: signal(true),
            details_open: signal(true),
            viewport_open: signal(true),
            graph_open: signal(true),
            preview_open: signal(false),
            layers_open: signal(true),
            lighting_open: signal(false),
            query: signal(String::new()),
            hand: signal(false),
            compact: signal(false),
        }
    }
}

/// The areas of the window.
struct Areas {
    title: Rect,
    toolbar: Rect,
    library: Rect,
    viewport: Rect,
    graph: Rect,
    details: Rect,
    status: Rect,
}
impl Areas {
    fn new(r: Rect, title: f32, p: Panels) -> Self {
        let sizes = sizes(r.size());
        let across = |y: f32, height: f32| Rect::from_xywh(r.x(), y, r.width(), height);
        let toolbar = across(r.y() + title, sizes.toolbar);
        let status = across(r.max.y - STATUS, STATUS);
        let (top, bottom) = (toolbar.max.y + GAP, status.y() - GAP);
        let side = |open: Signal<bool>, width: f32| if open.get() { width + GAP } else { 0. };
        let left = r.x() + side(p.library_open, p.library.get());
        let right = (r.max.x - side(p.details_open, p.details.get())).max(left + 160.);
        let split = match (p.viewport_open.get(), p.graph_open.get()) {
            (true, true) => {
                let room = (bottom - 120.).max(top + 60.);
                (top + p.viewport.get()).clamp(top + 60., room)
            }
            (true, false) => bottom,
            (false, _) => top - GAP,
        };
        Self {
            title: across(r.y(), title),
            toolbar,
            library: Rect::new(r.x(), top, left - GAP, bottom),
            viewport: Rect::new(left, top, right, split),
            graph: Rect::new(left, split + GAP, right, bottom.max(split + GAP)),
            details: Rect::new(right + GAP, top, r.max.x, bottom),
            status,
        }
    }
}

/// The sizes for a window of this size.
fn sizes(window: Size) -> design::Sizes {
    if window.width < ROOMY { COMPACT } else { WIDE }
}

/// The window: places the panels and keeps the results of the graph up to date.
struct Window {
    document: Document,
    panels: Panels,
    worker: Worker,
    sent: Option<Job>,
    /// The settings may have changed since the history looked.
    changed: bool,
    /// The number of the last job, and when it was sent, until its results are here.
    waiting: Option<(u64, std::time::Instant)>,
    /// Wait for results instead of showing the interface without them, for screenshots.
    patient: bool,
    /// Open the welcome window at the next chance.
    greet: bool,
    /// The size the panels were last fitted to.
    fitted: Size,
    /// Height of the title bar, which the system decides on some platforms.
    height: f32,
}
impl Window {
    /// Sizes for a window of this size, unless someone chose their own.
    fn fit(&mut self, size: Size) {
        if self.fitted == size {
            return;
        }
        let before = std::mem::replace(&mut self.fitted, size);
        // The design gives the viewport 492 of the 972 pixels below the toolbar.
        let share = |s: Size| {
            let bars = 30. + sizes(s).toolbar + STATUS + 2. * GAP;
            ((s.height - bars) * 0.5062).round()
        };
        let p = self.panels;
        let first = before == Size::ZERO;
        for (signal, now, then) in [
            (p.library, sizes(size).library, sizes(before).library),
            (p.details, sizes(size).details, sizes(before).details),
        ] {
            if first || signal.get_untracked() == then {
                signal.set_if_changed(now);
            }
        }
        if first || p.viewport.get_untracked() == share(before) {
            p.viewport.set_if_changed(share(size));
        }
        p.compact.set_if_changed(sizes(size).compact);
    }
}
impl Widget for Window {
    fn arrange(&mut self, cx: &mut ArrangeCx<'_>) {
        let r = cx.rect();
        self.fit(r.size());
        let p = self.panels;
        self.height = cx.child_hints()[0].height.preferred;
        let a = Areas::new(r, self.height, p);
        let hidden = Rect::from_xywh(r.max.x, r.max.y, 0., 0.);
        let when = |on: bool, r| if on { r } else { hidden };
        let both = p.viewport_open.get() && p.graph_open.get();
        let upright = |x: f32| Rect::new(x - 3., a.library.y(), x + 3., a.library.max.y);
        let spots = [
            a.title,
            a.title,
            a.toolbar,
            when(p.library_open.get(), a.library),
            when(p.viewport_open.get(), a.viewport),
            when(p.graph_open.get(), a.graph),
            when(p.details_open.get(), a.details),
            a.status,
            when(p.library_open.get(), upright(a.library.max.x + GAP / 2.)),
            when(p.details_open.get(), upright(a.details.x() - GAP / 2.)),
            when(
                both,
                Rect::new(
                    a.graph.x(),
                    a.graph.y() - GAP / 2. - 3.,
                    a.graph.max.x,
                    a.graph.y() - GAP / 2. + 3.,
                ),
            ),
            r,
            r,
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
            self.changed = true;
            self.waiting = Some((serial, std::time::Instant::now()));
        }
        if self.waiting.is_some() {
            cx.request_animation();
        }
        let window = cx.rect();
        let tones = EditorTones::resolve(&cx.styles());
        let list = cx.list();
        list.fill_rect(window, tones.split);
        // The bars, with the darker one behind the title. They end where the panels start.
        let a = Areas::new(window, self.height, self.panels);
        list.fill_rect(a.title, tones.recess);
        list.fill_rect(a.toolbar, tones.toolbar);
        let line = Rect::from_xywh(window.x(), a.toolbar.y(), window.width(), 1.);
        list.fill_rect(line, tones.split);
    }
    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Propagation {
        if let Event::Key(k) = event {
            return self.shortcut(cx, k);
        }
        let Event::AnimationFrame { .. } = event else {
            return Propagation::Continue;
        };
        if std::mem::take(&mut self.changed) {
            self.document.note_settings(std::time::Instant::now());
        }
        if std::mem::take(&mut self.greet) {
            welcome::open(cx, self.document);
        }
        let Some((serial, since)) = self.waiting else {
            return Propagation::Continue;
        };
        let document = self.document;
        loop {
            let update = if self.patient {
                self.worker.updates.recv().ok()
            } else {
                self.worker.updates.try_recv().ok()
            };
            let Some(update) = update else { break };
            document.results.set(update.results);
            let notes: Vec<_> = (update.notes.iter())
                .map(|n| n.as_ref().unwrap_or_else(|e| e).as_str())
                .collect();
            if update.done && update.serial == serial {
                self.waiting = None;
                document.progress.set(1.);
                document.busy.set_if_changed(None);
                let count = document.graph.get_untracked().nodes().len();
                if notes.is_empty() {
                    let took = since.elapsed().as_secs_f32();
                    let text = format!("Computed {count} nodes in {took:.2} s");
                    document.status.set(text);
                } else if update.notes.iter().any(Result::is_err) {
                    document.fail(notes.join("   "));
                } else {
                    document.status.set(notes.join("   "));
                }
                break;
            }
        }
        if self.waiting.is_some() {
            // A graph that is ready at once should not flicker.
            if since.elapsed().as_millis() > 150 {
                let p = &self.worker.progress;
                let (done, all) = (p.done.load(Relaxed), p.all.load(Relaxed));
                document
                    .progress
                    .set_if_changed(done as f32 / all.max(1) as f32);
                document.busy.set_if_changed(Some(p.node.load(Relaxed)));
                document.status.set_if_changed("Computing…".into());
            }
            cx.request_animation();
        }
        Propagation::Continue
    }
}

impl Window {
    fn shortcut(&self, cx: &mut EventCx<'_>, k: &KeyEvent) -> Propagation {
        let held = cx.modifiers();
        let Key::Character(key) = &k.key else {
            return Propagation::Continue;
        };
        if !k.pressed || !held.command() {
            return Propagation::Continue;
        }
        let document = self.document;
        match (key.to_lowercase().as_str(), held.shift) {
            ("n", false) => document.clear(),
            ("o", false) => {
                open_project(cx, document);
            }
            ("s", false) => save(cx, document),
            ("s", true) => save_as(cx, document),
            ("z", false) => document.apply(astra::nodegraph::Edit::Undo),
            ("z", true) => document.apply(astra::nodegraph::Edit::Redo),
            _ => return Propagation::Continue,
        }
        Propagation::Stop
    }
}

/// Asks for a project and opens it. Whether there is one now.
fn open_project(cx: &mut EventCx<'_>, document: Document) -> bool {
    let request = file(FileDialogMode::Open, "Open project", "Project", "astra");
    match cx.pick_path(&request) {
        Some(path) => open_path(cx, document, &path),
        None => false,
    }
}
fn open_path(cx: &mut EventCx<'_>, document: Document, path: &Path) -> bool {
    match document.open_file(path) {
        Ok(()) => {
            welcome::Memory::add(path);
            true
        }
        Err(e) => {
            Dialog::error(cx, &format!("{}: {e}", path.display()));
            false
        }
    }
}
fn save(cx: &mut EventCx<'_>, document: Document) {
    match document.file.get_untracked() {
        Some(path) => save_to(cx, document, &path),
        None => save_as(cx, document),
    }
}
fn save_as(cx: &mut EventCx<'_>, document: Document) {
    let request = file(FileDialogMode::Save, "Save project", "Project", "astra");
    if let Some(path) = cx.pick_path(&request) {
        save_to(cx, document, &path);
    }
}
fn save_to(cx: &mut EventCx<'_>, document: Document, path: &Path) {
    match document.save(path) {
        Ok(()) => welcome::Memory::add(path),
        Err(e) => Dialog::error(cx, &format!("{}: {e}", path.display())),
    }
}

/// `patient` waits for the terrain before the second frame, for screenshots and tests.
pub fn root(patient: bool) -> Element {
    let document = Document::new();
    let options = Options::new();
    let panels = Panels::new();
    let window = Window {
        document,
        panels,
        worker: Worker::start(),
        sent: None,
        changed: false,
        waiting: None,
        patient,
        greet: !patient && welcome::wanted(),
        fitted: Size::ZERO,
        height: 0.,
    };
    let shared = browser::Shared {
        carried: signal(None),
        peek: signal(None),
        swatches: Rc::new(RefCell::new(swatch::Swatches::new(patient))),
    };
    let (carried, peek) = (shared.carried, shared.peek);
    let sized = move |build: fn(Document, Panels, &browser::Shared, design::Sizes) -> Element| {
        let shared = shared.clone();
        Dynamic::new(
            move || panels.compact.get(),
            move |&small| {
                build(
                    document,
                    panels,
                    &shared,
                    if small { COMPACT } else { WIDE },
                )
            },
        )
    };
    Element::new(window).children([
        bars::title_bar(document, panels),
        bars::project_name(document),
        bars::toolbar(document),
        sized(browser::panel).into(),
        overlay::viewport(document, options, panels).clip(true),
        network::panel(document, panels).clip(true),
        Element::from(sized(|d, p, _, s| properties::panel(d, p, s))).clip(true),
        bars::status_bar(document),
        Grip::new(Axis::Horizontal, panels.library, true, (180., 480.)).into(),
        Grip::new(Axis::Horizontal, panels.details, false, (280., 640.)).into(),
        Grip::new(Axis::Vertical, panels.viewport, true, (60., 4000.)).into(),
        browser::card(peek),
        browser::ghost(carried),
    ])
}

fn file(mode: FileDialogMode, title: &str, kind: &str, extension: &str) -> FileDialogRequest {
    FileDialogRequest {
        title: title.into(),
        mode,
        filters: vec![(kind.into(), vec![extension.into()])],
        ..Default::default()
    }
}

/// The icon and the colour of a node, by its name.
fn node_look(name: &str) -> (Icon, Color) {
    let spec = library::find(name).map(|i| &library::specs()[i]);
    let look = design::category(spec.map_or("Debug", |s| s.category));
    let icon = match name {
        "Preview" => icons::EYE,
        _ if name.starts_with("Noise") => icons::NOISE,
        _ => look.icon,
    };
    (icon, look.accent)
}

/// Offers every node, and puts the chosen one in the middle of the view.
fn add_node(cx: &mut EventCx<'_>, document: Document) {
    let window = cx.window_size();
    let at = document.view.get_untracked().map(|(rect, _)| rect.center());
    let at = at.unwrap_or(astra::Point::new(window.width / 2., window.height / 2.));
    add_node_at(
        cx,
        document,
        Rect::from_xywh(at.x - 122., at.y - 160., 1., 1.),
    );
}
fn add_node_at(cx: &mut EventCx<'_>, document: Document, anchor: Rect) {
    let offers = (0..library::specs().len()).map(|i| (i, i)).collect();
    browser::picker(cx, anchor, offers, move |spec| {
        if let Some((_, camera)) = document.view.get_untracked() {
            document.add(spec, camera.center);
        }
    });
}

/// A small icon on the strip of a dock.
fn strip_button(
    name: impl Into<String>,
    icon: Icon,
    action: impl FnMut(&mut EventCx<'_>) + 'static,
) -> Element {
    let small = icon == icons::CLOSE;
    Press::new(
        name,
        Size::new(22., 22.),
        move |pen, state| {
            let r = pen.rect();
            if state.hovered {
                let hover = pen.tones.hover;
                pen.fill(r, 3., hover);
            }
            let ink = if state.hovered {
                pen.bright()
            } else {
                pen.dim()
            };
            let size = if small { 12. } else { 16. };
            pen.icon(icon, r.center().x, r.center().y, size, ink);
        },
        action,
    )
    .tip()
}
fn close_button(name: &str, open: Signal<bool>) -> Element {
    strip_button(name, icons::CLOSE, move |_| open.set(false))
}
/// Keeps a panel with the node it shows, whatever is selected.
fn hold_button(
    name: &str,
    icon: Icon,
    held: Signal<Option<u64>>,
    current: impl Fn() -> Option<u64> + 'static,
) -> Element {
    Press::new(
        name,
        Size::new(22., 22.),
        move |pen, state| {
            let r = pen.rect();
            let ink = match (state.on, state.hovered) {
                (true, _) => pen.tones.accent_text,
                (_, true) => pen.bright(),
                _ => pen.dim(),
            };
            pen.icon(icon, r.center().x, r.center().y, 16., ink);
        },
        move |_| {
            let next = held.get_untracked().is_none().then(&current).flatten();
            held.set(next);
        },
    )
    .on(memo(move || held.get().is_some()))
    .tip()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The panels stand where the specification has them in a window of 1920 by 1080.
    #[test]
    fn panels_have_the_places_of_the_design() {
        let panels = Panels::new();
        let window = Rect::from_xywh(0., 0., 1920., 1080.);
        let a = Areas::new(window, 30., panels);
        assert_eq!(a.library, Rect::new(0., 80., 248., 1052.));
        assert_eq!(a.viewport, Rect::new(252., 80., 1564., 572.));
        assert_eq!(a.graph, Rect::new(252., 576., 1564., 1052.));
        assert_eq!(a.details, Rect::new(1568., 80., 1920., 1052.));
        panels.graph_open.set(false);
        assert_eq!(Areas::new(window, 30., panels).viewport.max.y, 1052.);
        panels.graph_open.set(true);
        panels.viewport_open.set(false);
        assert_eq!(Areas::new(window, 30., panels).graph.y(), 80.);
    }
}
