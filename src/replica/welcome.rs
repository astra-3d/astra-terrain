//! The welcome window: start a project, open one, or look at an example. Also keeps the
//! list of recent projects, in a small text file.
use super::document::{Document, EXAMPLES};
use super::parts::{Pins, Press, colour};
use super::{logo, open_path, open_project};
use astra::layout::{Align, SizeHint};
use astra::reactive::{Scope, Signal, signal, untrack};
use astra::render::Border;
use astra::style::TextRole;
use astra::ui::{ArrangeCx, Element, Event, EventCx, PaintCx, Propagation, Role, Widget, WidgetId};
use astra::widgets::{
    Button, CheckBox, Dropdown, Dynamic, Flex, Icon, Label, MenuEntry, Painter, ScrollArea,
    TextCache, TextField,
};
use astra::{Color, FontWeight, Insets, NamedKey, Point, Rect, Size};
use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// What is remembered between runs.
#[derive(Clone, Debug, PartialEq)]
pub struct Memory {
    /// Whether the welcome window opens on start.
    pub greet: bool,
    /// Projects, the latest first.
    pub recent: Vec<PathBuf>,
}
impl Default for Memory {
    fn default() -> Self {
        Self {
            greet: true,
            recent: Vec::new(),
        }
    }
}
impl Memory {
    /// Where the platform keeps such files.
    fn file() -> Option<PathBuf> {
        let var = |name| std::env::var_os(name).map(PathBuf::from);
        let folder = if cfg!(windows) {
            var("APPDATA")?
        } else if cfg!(target_os = "macos") {
            var("HOME")?.join("Library/Application Support")
        } else {
            var("XDG_CONFIG_HOME").or_else(|| Some(var("HOME")?.join(".config")))?
        };
        Some(folder.join("astra-showcase").join("replica.txt"))
    }
    /// Whatever cannot be read is as if it was never written.
    pub fn load() -> Self {
        let text = Self::file().and_then(|f| std::fs::read_to_string(f).ok());
        text.map(|t| Self::parse(&t)).unwrap_or_default()
    }
    /// Remembering is a convenience, so a full disk is no reason to bother anyone.
    fn save(&self) {
        if let Some(file) = Self::file()
            && let Some(folder) = file.parent()
            && std::fs::create_dir_all(folder).is_ok()
        {
            let _ = std::fs::write(file, self.to_text());
        }
    }
    fn parse(text: &str) -> Self {
        let mut memory = Self::default();
        for (key, value) in text.lines().filter_map(|l| l.split_once(" = ")) {
            match key {
                "greet" => memory.greet = value != "false",
                "recent" => memory.recent.push(value.into()),
                _ => {}
            }
        }
        memory
    }
    fn to_text(&self) -> String {
        let mut out = format!("greet = {}\n", self.greet);
        for path in &self.recent {
            out += &format!("recent = {}\n", path.display());
        }
        out
    }
    fn put_first(&mut self, path: &Path) {
        self.recent.retain(|p| p != path);
        self.recent.insert(0, path.to_owned());
        self.recent.truncate(12);
    }
    /// Remembers a project that was opened or saved.
    pub fn add(path: &Path) {
        let mut memory = Self::load();
        memory.put_first(path);
        memory.save();
    }
}

const SIZE: Size = Size::new(900., 740.);

struct Welcome {
    owner: WidgetId,
    scope: Scope,
    greet: Signal<bool>,
    area: Rect,
}
impl Welcome {
    fn close(&self, cx: &mut EventCx<'_>) {
        cx.close_own_layer();
        cx.set_focus(Some(self.owner));
    }
}
impl Drop for Welcome {
    fn drop(&mut self) {
        let greet = self.greet.get_untracked();
        let mut memory = Memory::load();
        if memory.greet != greet {
            memory.greet = greet;
            memory.save();
        }
        self.scope.dispose();
    }
}
impl Widget for Welcome {
    fn mounted(&mut self, cx: &mut EventCx<'_>) {
        cx.request_focus();
    }
    fn arrange(&mut self, cx: &mut ArrangeCx<'_>) {
        let r = cx.rect();
        let (width, height) = (
            SIZE.width.min(r.width() - 24.),
            SIZE.height.min(r.height() - 24.),
        );
        self.area = Rect::from_xywh(
            (r.center().x - width / 2.).round(),
            (r.center().y - height / 2.).round(),
            width,
            height,
        );
        cx.place_child(0, self.area);
    }
    fn paint(&mut self, cx: &mut PaintCx<'_>) {
        let r = cx.rect();
        cx.list().fill_rect(r, Color::BLACK.with_alpha(0.55));
        cx.list().rounded_rect(
            self.area,
            6.,
            Color::from_hex(0x232323),
            Some(Border::new(1., colour::LINE)),
        );
        // The left half is a little darker.
        let half = Rect::from_xywh(
            self.area.x() + 1.,
            self.area.y() + 1.,
            self.area.width() / 2.,
            self.area.height() - 2.,
        );
        cx.list()
            .fill_rounded_rect(half, 5., Color::from_hex(0x1C1C1C));
    }
    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Propagation {
        match event {
            Event::Key(k) if k.pressed && k.key.is(NamedKey::Escape) => self.close(cx),
            Event::PointerDown { position, .. } if !self.area.contains(*position) => {
                self.close(cx);
            }
            _ => return Propagation::Continue,
        }
        Propagation::Stop
    }
    fn role(&self) -> Role {
        Role::Dialog
    }
    fn label(&self) -> Option<String> {
        Some("Welcome".into())
    }
}

/// Text in a size the theme has no role for.
fn title(text: &'static str, size: f32, bold: bool, color: Color) -> Painted {
    Painted {
        text,
        size,
        bold,
        color,
        cache: TextCache::default(),
    }
}
struct Painted {
    text: &'static str,
    size: f32,
    bold: bool,
    color: Color,
    cache: TextCache,
}
impl Widget for Painted {
    fn paint(&mut self, cx: &mut PaintCx<'_>) {
        let r = cx.rect();
        let mut style = cx.styles().theme.typography.body.clone();
        style.size = self.size;
        if self.bold {
            style.weight = FontWeight::BOLD;
        }
        let layout = self.cache.get(cx.fonts(), self.text, &style);
        cx.list().text(r.min, &layout, self.color);
    }
    fn role(&self) -> Role {
        Role::Label
    }
    fn label(&self) -> Option<String> {
        Some(self.text.into())
    }
}

pub fn open(cx: &mut EventCx<'_>, document: Document) {
    let scope = Scope::new();
    let memory = Memory::load();
    let recent = memory.recent;
    let (greet, query) = scope.run(|| (signal(memory.greet), signal(String::new())));
    let welcome = Welcome {
        owner: cx.id(),
        scope,
        greet,
        area: Rect::ZERO,
    };
    let left = |r: Rect, y: f32, height: f32| {
        Rect::from_xywh(r.x() + 36., r.y() + y, r.width() / 2. - 60., height)
    };
    let right = |r: Rect, y: f32, height: f32| {
        Rect::from_xywh(r.center().x + 28., r.y() + y, r.width() / 2. - 56., height)
    };
    let layer = Rc::new(Cell::new(None));
    let list = Dynamic::new(
        move || query.get().to_lowercase(),
        move |query| {
            let found = recent
                .iter()
                .filter(|p| p.display().to_string().to_lowercase().contains(query));
            let rows: Vec<Element> = found.map(|path| row(document, path)).collect();
            if rows.is_empty() {
                let text = if recent.is_empty() {
                    "Projects you open or save appear here."
                } else {
                    "No recent project has this in its name."
                };
                return Flex::column().with([Label::new(text).role(TextRole::Muted).into()]);
            }
            Flex::column()
                .cross_align(Align::Fill)
                .spacing(2.)
                .padding(Insets::ZERO)
                .with(rows)
        },
    );
    let close = Press::new(
        "Close",
        Size::new(24., 24.),
        |cx, state| {
            let r = cx.rect();
            if state.hovered {
                let fill = cx.styles().palette.raised_hover;
                cx.list().fill_rounded_rect(r, 4., fill);
            }
            super::centred(cx, super::parts::CROSS, r, 14., colour::TEXT);
        },
        |cx| cx.close_own_layer(),
    );
    let content = Pins::layout()
        .at(
            |r| {
                let side = (r.width() / 2. - 110.).min(r.height() - 280.).max(1.);
                let x = r.x() + (r.width() / 2. - side) / 2.;
                Rect::from_xywh(
                    x,
                    r.y() + 140. + (r.height() - 230. - side) / 2.,
                    side,
                    side,
                )
            },
            Painter::new(SizeHint::default(), |list, r| {
                logo(list, r);
                // Faint, behind everything else.
                let veil = Color::from_hex(0x1C1C1C).with_alpha(0.84);
                list.fill_rounded_rect(r.inflate(1., 1.), r.width() / 2. + 1., veil);
            }),
        )
        .at(
            move |r| left(r, 44., 44.),
            Element::new(title("Astra Terrain", 32., true, colour::TEXT)),
        )
        .at(
            move |r| left(r, 92., 22.),
            Element::new(title(
                "A node graph for landscapes",
                14.,
                false,
                Color::from_hex(0xA5A5A5),
            )),
        )
        .at(
            move |r| left(r, r.height() - 70., 22.),
            Label::new(format!("Version {}", astra::VERSION)).role(TextRole::Muted),
        )
        .at(
            move |r| left(r, r.height() - 42., 24.),
            CheckBox::new("Show at startup", greet),
        )
        .at(
            move |r| right(r, 56., 38.),
            Button::with_context("New Project", move |cx| {
                document.clear();
                cx.close_own_layer();
            })
            .primary(),
        )
        .at(
            move |r| right(r, 102., 38.),
            Button::with_context("Open From File...", move |cx| {
                if open_project(cx, document) {
                    cx.close_own_layer();
                }
            }),
        )
        .at(
            move |r| right(r, 158., 26.),
            TextField::new(query)
                .placeholder("Search recent projects...")
                .named("Search recent projects"),
        )
        .at(
            move |r| right(r, 200., 18.),
            Element::new(title(
                "RECENT PROJECTS",
                10.5,
                true,
                Color::from_hex(0x8C8C8C),
            )),
        )
        .at(
            move |r| right(r, 222., r.height() - 222. - 136.),
            ScrollArea::new().with(list),
        )
        .at(
            move |r| right(r, r.height() - 120., 92.),
            examples(document, layer.clone()),
        )
        .at(
            |r| Rect::from_xywh(r.max.x - 34., r.y() + 10., 24., 24.),
            close,
        )
        .build();
    layer.set(Some(cx.open_layer(Element::new(welcome).child(content))));
}

/// A recent project: its name over its folder.
fn row(document: Document, path: &Path) -> Element {
    let name = path
        .file_stem()
        .map_or(String::new(), |s| s.to_string_lossy().into_owned());
    let folder = path
        .parent()
        .map_or(String::new(), |p| p.display().to_string());
    let (target, title) = (path.to_owned(), name.clone());
    let mut texts = [TextCache::default(), TextCache::default()];
    Press::new(
        format!("Open {name}"),
        Size::new(120., 42.),
        move |cx, state| {
            let r = cx.rect();
            if state.hovered {
                cx.list()
                    .fill_rounded_rect(r, 4., Color::from_hex(0x303030));
            }
            let mut style = cx.styles().theme.typography.body.clone();
            let layout = texts[0].get(cx.fonts(), &title, &style);
            cx.list().push_clip(r);
            cx.list()
                .text(Point::new(r.x() + 8., r.y() + 4.), &layout, colour::TEXT);
            style.size = 10.5;
            let layout = texts[1].get(cx.fonts(), &folder, &style);
            cx.list().text(
                Point::new(r.x() + 8., r.y() + 22.),
                &layout,
                Color::from_hex(0x8C8C8C),
            );
            cx.list().pop_clip();
        },
        move |cx| {
            if open_path(cx, document, &target) {
                cx.close_own_layer();
            }
        },
    )
    .into()
}

fn examples(document: Document, layer: Rc<Cell<Option<WidgetId>>>) -> Element {
    let mut texts = [TextCache::default(), TextCache::default()];
    let about = format!("{} starting points to explore", EXAMPLES.len());
    Press::new(
        "Open Examples",
        Size::new(120., 92.),
        move |cx, state| {
            let r = cx.rect();
            let fill = Color::from_hex(if state.hovered { 0x303030 } else { 0x2A2A2A });
            cx.list()
                .rounded_rect(r, 5., fill, Some(Border::new(1., colour::LINE)));
            let picture = Rect::from_xywh(r.x() + 10., r.y() + 10., 100., r.height() - 20.);
            hills(cx, picture);
            let mut style = cx.styles().theme.typography.body.clone();
            style.weight = FontWeight::BOLD;
            let layout = texts[0].get(cx.fonts(), "Open Examples", &style);
            let x = picture.max.x + 16.;
            cx.list()
                .text(Point::new(x, r.y() + 26.), &layout, colour::TEXT);
            style.weight = FontWeight::NORMAL;
            style.size = 11.;
            let layout = texts[1].get(cx.fonts(), &about, &style);
            let muted = Color::from_hex(0xA5A5A5);
            cx.list().text(Point::new(x, r.y() + 48.), &layout, muted);
        },
        move |cx| {
            let anchor = cx.rect();
            let entries = EXAMPLES.iter().map(|&(name, example)| {
                let layer = layer.clone();
                MenuEntry::item(name, None::<Icon>, move |cx| {
                    document.load(example);
                    // The menu is a layer of its own, over the welcome window.
                    if let Some(layer) = layer.get() {
                        cx.close_layer(layer);
                    }
                })
            });
            let entries = entries.collect();
            Dropdown::new(entries).open_at(cx, anchor);
        },
    )
    .into()
}

/// Three rows of hills in the evening.
fn hills(cx: &mut PaintCx<'_>, r: Rect) {
    let list = cx.list();
    list.push_rounded_clip(r, 4.);
    list.fill_rect(r, Color::from_hex(0x4A5A6E));
    for (k, shade) in [0x5F6F7C_u32, 0x46545A, 0x2C3738].into_iter().enumerate() {
        let k = k as f32;
        for i in 0..r.width() as usize {
            let t = i as f32 / 100.;
            let wave = (t * (7. - k) + k * 2.1).sin() * 0.5 + (t * 17. + k * 4.).sin() * 0.16;
            let top = r.y() + r.height() * (0.38 + 0.2 * k - 0.16 * wave);
            let x = r.x() + i as f32;
            list.fill_rect(Rect::new(x, top, x + 1., r.max.y), Color::from_hex(shade));
        }
    }
    list.pop_clip();
}

/// Whether to greet on start.
pub fn wanted() -> bool {
    untrack(|| Memory::load().greet)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recent_projects_are_remembered_once() {
        let mut memory = Memory {
            greet: false,
            ..Memory::default()
        };
        for name in ["/a/one.astra", "/a/two.astra", "/a/one.astra"] {
            memory.put_first(Path::new(name));
        }
        assert_eq!(memory.recent.len(), 2);
        assert_eq!(memory.recent[0], Path::new("/a/one.astra"));
        assert_eq!(Memory::parse(&memory.to_text()), memory);
        assert_eq!(Memory::parse("nonsense"), Memory::default());
    }
}
