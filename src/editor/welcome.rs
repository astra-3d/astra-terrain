//! The welcome window: start a project, open one, or look at an example. Also keeps the
//! list of recent projects, in a small text file.
use super::design::{At, Face, Pen, Texts};
use super::document::{Document, EXAMPLES};
use super::parts::{Look, Paint, Pins, Press, button};
use super::thumb::{self, Gallery, Pictures};
use super::{icons, node_look, open_path, open_project, strip_button};
use astra::layout::Align;
use astra::reactive::{Scope, Signal, memo, signal, untrack};
use astra::ui::{ArrangeCx, Element, Event, EventCx, PaintCx, Propagation, Role, Widget, WidgetId};
use astra::widgets::{CheckBox, Dynamic, Flex, ScrollArea, TextField};
use astra::{Color, NamedKey, Rect, Size};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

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

const SIZE: Size = Size::new(1184., 736.);
/// Width of the side with the recent projects, up to the examples.
const SIDE: f32 = 364.;
/// Heights of the title, and of the title with the buttons below it.
const TITLE: f32 = 30.;
const HEAD: f32 = 98.;
const FOOT: f32 = 48.;
/// Four cards in a row.
const CARD: Size = Size::new(183., 132.);
const PICTURE: f32 = 91.;

/// What the button at the bottom opens.
#[derive(Clone, Copy, PartialEq)]
enum Choice {
    Example(usize),
    Recent(usize),
}

struct Welcome {
    owner: WidgetId,
    scope: Scope,
    greet: Signal<bool>,
    area: Rect,
    pictures: Pictures,
    gallery: Signal<Gallery>,
    texts: Texts,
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
        cx.start_timer(LOOK);
    }
    fn arrange(&mut self, cx: &mut ArrangeCx<'_>) {
        let r = cx.rect();
        let width = SIZE.width.min(r.width() - 24.);
        let height = SIZE.height.min(r.height() - 24.);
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
        let a = self.area;
        let mut pen = Pen::new(cx, &mut self.texts);
        let t = pen.tones;
        let (panel, line) = (
            pen.styles.palette.anchors.surface,
            pen.styles.palette.anchors.border,
        );
        let across = |y: f32, height: f32| Rect::from_xywh(a.x(), a.y() + y, a.width(), height);
        pen.shadow(a);
        pen.frame(a.inflate(1., 1.), 4., t.split, t.edge);
        pen.fill(across(0., TITLE), 3., t.recess);
        pen.fill(across(TITLE, HEAD - TITLE), 0., t.toolbar);
        let body = Rect::new(a.x(), a.y() + HEAD + 4., a.max.x, a.max.y - FOOT);
        pen.fill(
            Rect {
                max: astra::Point::new(a.x() + SIDE - 4., body.max.y),
                ..body
            },
            0.,
            panel,
        );
        pen.fill(
            Rect {
                min: astra::Point::new(a.x() + SIDE, body.y()),
                ..body
            },
            0.,
            panel,
        );
        pen.fill(across(a.height() - FOOT, FOOT), 0., t.toolbar);
        pen.fill(across(a.height() - FOOT, 1.), 0., t.edge);

        let at = |x: f32| a.x() + x;
        let (bright, ink, dim) = (pen.bright(), pen.ink(), pen.dim());
        let y = a.y() + TITLE / 2.;
        pen.logo(at(10.), y - 10.);
        pen.text(at(44.), y, "Astra Terrain", Face::Brand, bright);
        let middle = a.center().x;
        pen.icon(icons::FOLDER, middle - 32., y, 16., dim);
        pen.text(middle - 16., y, "Welcome", Face::Button, ink);
        let y = a.y() + 64.;
        pen.separator(at(SIDE), y, 32.);
        pen.icon(icons::GRAPH, at(394.), y, 24., t.accent_text);
        pen.text(at(416.), y, "Example projects", Face::Heading, bright);
        let count = format!("{} examples", EXAMPLES.len());
        pen.text_at(At::End, a.max.x - 20., y, &count, Face::Ui, dim);
        if a.height() > 560. {
            let y = a.y() + 506.;
            let rule = Rect::new(at(SIDE + 20.), y, a.max.x - 20., y + 1.);
            pen.fill(rule, 0., line);
        }
    }
    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Propagation {
        match event {
            Event::Timer(_) => {
                loop {
                    match self.pictures.try_recv() {
                        Ok((place, picture)) => self.gallery.update(|g| {
                            g.insert(place, picture);
                        }),
                        Err(std::sync::mpsc::TryRecvError::Empty) => {
                            cx.start_timer(LOOK);
                            break;
                        }
                        // All of them are here.
                        Err(_) => break,
                    }
                }
            }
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
/// How often to look for pictures that are ready.
const LOOK: Duration = Duration::from_millis(60);

/// A project of the list, as it is shown.
#[derive(Clone)]
struct Recent {
    path: PathBuf,
    name: String,
    folder: String,
    date: String,
}
impl Recent {
    fn new(path: PathBuf) -> Self {
        let name = path.file_stem().map(|s| s.to_string_lossy().into_owned());
        let changed = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
        Self {
            name: name.unwrap_or_default(),
            folder: path
                .parent()
                .map_or(String::new(), |p| p.display().to_string()),
            date: changed.map_or("Missing".into(), |t| date(t, SystemTime::now())),
            path,
        }
    }
}

/// `Today`, `Yesterday`, or a day such as `Dec 18`.
fn date(time: SystemTime, now: SystemTime) -> String {
    let days = |t: SystemTime| {
        t.duration_since(UNIX_EPOCH)
            .map_or(0, |d| (d.as_secs() / 86_400) as i64)
    };
    let day = days(time);
    match days(now) - day {
        ..=0 => return "Today".into(),
        1 => return "Yesterday".into(),
        _ => {}
    }
    // Years that start in March have their leap day at the end.
    const MONTHS: [&str; 12] = [
        "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec", "Jan", "Feb",
    ];
    let day = day + 719_468;
    let of_era = day.rem_euclid(146_097);
    let year = (of_era - of_era / 1_460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year + year / 4 - year / 100);
    let month = (5 * of_year + 2) / 153;
    let of_month = of_year - (153 * month + 2) / 5 + 1;
    format!("{} {of_month}", MONTHS[month as usize])
}

pub fn open(cx: &mut EventCx<'_>, document: Document) {
    let memory = Memory::load();
    let recent: Vec<Recent> = memory.recent.into_iter().map(Recent::new).collect();
    let files: Vec<PathBuf> = recent.iter().map(|r| r.path.clone()).collect();
    let scope = Scope::new();
    let (greet, query, choice, gallery) = scope.run(|| {
        (
            signal(memory.greet),
            signal(String::new()),
            signal(Choice::Example(1)),
            signal(Gallery::new()),
        )
    });
    let welcome = Welcome {
        owner: cx.id(),
        scope,
        greet,
        area: Rect::ZERO,
        pictures: thumb::draw(thumb::subjects(&files)),
        gallery,
        texts: Texts::default(),
    };
    // Opens what is chosen. Whether that worked.
    let start = {
        let recent = files;
        move |cx: &mut EventCx<'_>| {
            let done = match choice.get_untracked() {
                Choice::Example(i) => {
                    document.load(&EXAMPLES[i]);
                    true
                }
                Choice::Recent(i) => open_path(cx, document, &recent[i]),
            };
            if done {
                cx.close_own_layer();
            }
        }
    };
    let content = scope.run(|| content(document, &recent, greet, query, choice, gallery, &start));
    cx.open_layer(Element::new(welcome).child(content));
}

/// Everything in the window that can be used.
fn content(
    document: Document,
    recent: &[Recent],
    greet: Signal<bool>,
    query: Signal<String>,
    choice: Signal<Choice>,
    gallery: Signal<Gallery>,
    start: &(impl Fn(&mut EventCx<'_>) + Clone + 'static),
) -> Element {
    let size = Size::new(152., 32.);
    let list = {
        let (recent, start) = (recent.to_vec(), start.clone());
        Dynamic::new(
            move || query.get().trim().to_lowercase(),
            move |query| {
                let found = recent.iter().enumerate();
                let found = found.filter(|(_, r)| r.name.to_lowercase().contains(query));
                let rows: Vec<Element> = found
                    .map(|(i, r)| row(i, r, choice, gallery, start.clone()))
                    .collect();
                if rows.is_empty() {
                    return empty(recent.is_empty());
                }
                Flex::column().cross_align(Align::Fill).with(rows)
            },
        )
    };
    let count = recent.len();
    let mut content = Pins::layout()
        .at(
            |r| Rect::from_xywh(r.max.x - 30., r.y() + 4., 22., 22.),
            strip_button("Close", icons::CLOSE, |cx| cx.close_own_layer()),
        )
        .at(
            |r| Rect::from_xywh(r.x() + 20., r.y() + 48., 152., 32.),
            button(
                "New project",
                icons::NEW,
                "New Project",
                false,
                Look::Main,
                size,
                move |cx| {
                    document.clear();
                    cx.close_own_layer();
                },
            ),
        )
        .at(
            |r| Rect::from_xywh(r.x() + 188., r.y() + 48., 152., 32.),
            button(
                "Open a project",
                icons::OPEN,
                "Open",
                false,
                Look::Plain,
                size,
                move |cx| {
                    if open_project(cx, document) {
                        cx.close_own_layer();
                    }
                },
            ),
        )
        .at(
            |r| Rect::from_xywh(r.x(), r.y() + 102., SIDE - 4., 50.),
            Paint::with(move |pen| {
                let r = pen.rect();
                let (bright, dim) = (pen.bright(), pen.dim());
                let y = r.center().y;
                pen.text(r.x() + 20., y, "Recent projects", Face::Subhead, bright);
                pen.text_at(At::End, r.max.x - 20., y, &count.to_string(), Face::Ui, dim);
            }),
        )
        .at(
            |r| Rect::from_xywh(r.x() + 20., r.y() + 150., SIDE - 44., 28.),
            TextField::new(query)
                .placeholder("Search recent projects")
                .leading_icon(icons::SEARCH)
                .named("Search recent projects"),
        )
        .at(
            |r| Rect::new(r.x(), r.y() + 194., r.x() + SIDE - 4., r.max.y - FOOT),
            ScrollArea::new().auto_hide().with(list),
        )
        .at(
            |r| Rect::from_xywh(r.x() + 20., r.max.y - 36., 152., 24.),
            CheckBox::new("Show at startup", greet),
        );
    for i in 0..EXAMPLES.len() {
        content = content.at(
            move |r| {
                let x = r.x() + SIDE + 20. + (i % 4) as f32 * (CARD.width + 16.);
                let y = r.y() + 122. + (i / 4) as f32 * (CARD.height + 20.);
                Rect::from_xywh(x, y, CARD.width, CARD.height)
            },
            card(i, choice, gallery, start.clone()),
        );
    }
    let recent = recent.to_vec();
    let action = start.clone();
    content
        .at(
            |r| {
                Rect::new(
                    r.x() + SIDE + 20.,
                    r.y() + 506.,
                    r.max.x - 20.,
                    r.max.y - FOOT,
                )
            },
            Paint::with(move |pen| about(pen, choice.get(), &recent)),
        )
        .at(
            |r| Rect::from_xywh(r.max.x - 196., r.max.y - 40., 176., 32.),
            Press::new(
                "Open what is selected",
                Size::new(176., 32.),
                move |pen, state| {
                    let ink = super::parts::backdrop(pen, state, Look::Main);
                    let r = pen.rect();
                    let (icon, text) = match choice.get() {
                        Choice::Example(_) => (icons::NEW, "Create from example"),
                        Choice::Recent(_) => (icons::OPEN, "Open project"),
                    };
                    pen.icon(icon, r.x() + 16., r.center().y, 16., ink);
                    pen.text(r.x() + 30., r.center().y, text, Face::Button, ink);
                },
                move |cx| action(cx),
            ),
        )
        .build()
}

fn empty(never: bool) -> Element {
    let text = if never {
        "Projects you open or save appear here."
    } else {
        "No matching recent projects"
    };
    Pins::layout()
        .height(60.)
        .at(
            |r| r,
            Paint::with(move |pen| {
                let r = pen.rect();
                let dim = pen.dim();
                pen.text(r.x() + 20., r.y() + 22., text, Face::Ui, dim);
            }),
        )
        .build()
}

/// The picture with this number, or an empty place for it.
fn picture(pen: &mut Pen<'_, '_>, r: Rect, place: usize, gallery: Signal<Gallery>) {
    let picture = gallery.with(|g| g.get(&place).cloned());
    match picture {
        Some(picture) => pen.cx.list().layer(r, picture),
        None => {
            let (fill, ink) = (pen.styles.palette.field, pen.styles.palette.text_disabled);
            pen.fill(r, 0., fill);
            pen.icon(icons::HILLS, r.center().x, r.center().y, 24., ink);
        }
    }
}

fn card(
    i: usize,
    choice: Signal<Choice>,
    gallery: Signal<Gallery>,
    start: impl Fn(&mut EventCx<'_>) + 'static,
) -> Element {
    let example = &EXAMPLES[i];
    Press::new(
        example.name,
        CARD,
        move |pen, state| {
            let r = pen.rect();
            let t = pen.tones;
            let line = pen.styles.palette.field_border;
            let edge = if state.hovered { t.hover_border } else { line };
            pen.frame(r, 3., t.recess, edge);
            let top = Rect::from_xywh(r.x() + 1., r.y() + 1., r.width() - 2., PICTURE);
            picture(pen, top, i, gallery);
            if state.on {
                let border = astra::render::Border::new(2., t.focus);
                pen.cx.list().stroke_rounded_rect(r, 3., border);
            }
            let y = r.y() + PICTURE + (r.height() - PICTURE) / 2.;
            let (icon, accent) = node_look(example.keys[0]);
            let ink = if state.on { pen.bright() } else { pen.ink() };
            pen.icon(icon, r.x() + 16., y, 16., accent);
            pen.fit(
                r.x() + 32.,
                y,
                r.width() - if state.on { 60. } else { 38. },
                example.name,
                Face::Button,
                ink,
            );
            if state.on {
                pen.icon(icons::CHECK, r.max.x - 15., y, 16., t.accent_text);
            }
        },
        // The first click chooses, the second one opens.
        move |cx| {
            if choice.get_untracked() == Choice::Example(i) {
                start(cx);
            } else {
                choice.set(Choice::Example(i));
            }
        },
    )
    .on(memo(move || choice.get() == Choice::Example(i)))
    .into()
}

fn row(
    i: usize,
    recent: &Recent,
    choice: Signal<Choice>,
    gallery: Signal<Gallery>,
    start: impl Fn(&mut EventCx<'_>) + 'static,
) -> Element {
    let recent = recent.clone();
    Press::new(
        format!("Open {}", recent.name),
        Size::new(SIDE - 4., 68.),
        move |pen, state| {
            let r = pen.rect();
            let y = r.center().y;
            let t = pen.tones;
            let back = Rect::from_xywh(r.x() + 8., r.y(), r.width() - 16., r.height() - 1.);
            if state.on {
                pen.fill(back, 3., t.select);
            } else if state.hovered {
                pen.fill(back, 3., t.header);
            }
            let place = Rect::from_xywh(r.x() + 20., y - 20., 56., 40.);
            // The pictures are wider than this place.
            pen.cx.list().push_clip(place);
            let wide = Rect::from_xywh(place.center().x - 40., place.y(), 80., 40.);
            picture(pen, wide, EXAMPLES.len() + i, gallery);
            pen.cx.list().pop_clip();
            let (bright, dim) = (
                pen.bright(),
                if state.on { pen.bright() } else { pen.dim() },
            );
            let end = r.max.x - 20.;
            pen.fit(
                r.x() + 88.,
                y - 9.,
                end - r.x() - 158.,
                &recent.name,
                Face::Strong,
                bright,
            );
            pen.fit(
                r.x() + 88.,
                y + 11.,
                end - r.x() - 88.,
                &recent.folder,
                Face::Small,
                dim,
            );
            pen.text_at(At::End, end, y - 9., &recent.date, Face::Small, dim);
            pen.fill(
                Rect::new(r.x() + 20., r.max.y - 1., end, r.max.y),
                0.,
                t.rule,
            );
        },
        move |cx| {
            if choice.get_untracked() == Choice::Recent(i) {
                start(cx);
            } else {
                choice.set(Choice::Recent(i));
            }
        },
    )
    .on(memo(move || choice.get() == Choice::Recent(i)))
    .into()
}

/// Tells about what is chosen.
fn about(pen: &mut Pen<'_, '_>, choice: Choice, recent: &[Recent]) {
    let r = pen.rect();
    let (x, y) = (r.x(), r.y());
    if r.height() < 100. {
        return;
    }
    let (bright, ink, dim) = (pen.bright(), pen.ink(), pen.dim());
    match choice {
        Choice::Example(i) => {
            let example = &EXAMPLES[i];
            pen.text(x, y + 36., example.name, Face::Heading, bright);
            pen.text(x, y + 66., example.about, Face::Menu, ink);
            pen.text(x, y + 106., "Key nodes", Face::Button, dim);
            for (i, name) in example.keys.into_iter().enumerate() {
                let x = x + 96. + 224. * i as f32;
                let (icon, accent) = node_look(name);
                pen.icon(icon, x, y + 106., 16., accent);
                pen.text(x + 16., y + 106., name, Face::Button, accent);
            }
            let note = "Creating a project from this example keeps the original unchanged.";
            pen.text(x, y + 148., note, Face::Small, dim);
        }
        Choice::Recent(i) => {
            let recent = &recent[i];
            pen.text(x, y + 36., &recent.name, Face::Heading, bright);
            let path = recent.path.display().to_string();
            pen.fit(x, y + 66., r.width(), &path, Face::Menu, ink);
            let date = format!("Changed   {}", recent.date);
            pen.text(x, y + 106., &date, Face::Ui, dim);
        }
    }
}

/// Whether to greet on start.
pub fn wanted() -> bool {
    untrack(|| Memory::load().greet)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_read_like_a_calendar() {
        let at = |days: u64| UNIX_EPOCH + Duration::from_secs(days * 86_400 + 500);
        let now = at(20_443); // 2025-12-21
        assert_eq!(date(at(20_443), now), "Today");
        assert_eq!(date(at(20_442), now), "Yesterday");
        assert_eq!(date(at(20_440), now), "Dec 18");
        assert_eq!(date(at(19_782), now), "Feb 29");
    }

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
