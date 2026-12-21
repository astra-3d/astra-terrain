//! The parts of the Astra Terrain design that belong to this application and not to the
//! editor look: colours of node categories and data types, sizes of the window's areas, and
//! the text styles between the theme's four. The specification is `docs/astra-terrain/`.
use super::icons;
use astra::render::Border;
use astra::style::{EditorTones, Styles};
use astra::ui::PaintCx;
use astra::widgets::{Icon, TextCache};
use astra::{Color, FontWeight, Point, Rect, TextStyle};
use std::rc::Rc;

pub struct Category {
    pub name: &'static str,
    pub icon: Icon,
    /// Its name and its nodes in the library, and its cards' title bars.
    pub accent: Color,
    pub title: Color,
}
macro_rules! categories { ($($name:literal $icon:ident $accent:literal $title:literal;)*) => {
    pub const CATEGORIES: [Category; 15] = [$(Category {
        name: $name,
        icon: icons::$icon,
        accent: Color::from_hex($accent),
        title: Color::from_hex($title),
    }),*];
} }
categories! {
    "Boundaries" BOUNDS 0xE2B071 0x934E23;
    "Converter" SWITCH 0x63C4C9 0x297674;
    "Debug" BUG 0x8BCE94 0x3B744B;
    "Erosion" EROSION 0x64B3FF 0x235990;
    "Export" EXPORT 0xD3A979 0x995723;
    "Filter" FILTER 0xB19DEF 0x5E4194;
    "Geometry" CUBE 0x86CACE 0x306B72;
    "Hydrology" WAVES 0x56C8E7 0x176A81;
    "Math" MATH 0xA6BBEC 0x465587;
    "Operator" BLEND 0xB8A0F2 0x634A90;
    "Primitive" PEAK 0x67D1B3 0x206759;
    "Routing" ROUTE 0x89ABD0 0x39587A;
    "Terrain Features" HILLS 0xBACE80 0x57653B;
    "Texture" PALETTE 0xEF93BB 0x8A3D61;
    "World" GLOBE 0xF2A08E 0x8F4434;
}
/// The category a path such as `Erosion/Hydraulic` is in.
pub fn category(path: &str) -> &'static Category {
    let group = path.split('/').next().unwrap_or(path);
    let found = CATEGORIES.iter().find(|c| c.name == group);
    found.unwrap_or(&CATEGORIES[2])
}

/// Data types and their colours, as the legend in the status bar shows them.
pub const PINS: [(&str, Color); 6] = [
    ("heightmap", Color::from_hex(0x69DEC3)),
    ("texture", Color::from_hex(0xD497FF)),
    ("path", Color::from_hex(0xFFC35D)),
    ("cloud", Color::from_hex(0x75BBFF)),
    ("vector", Color::from_hex(0xF0839C)),
    ("kernel", Color::from_hex(0xA6DC69)),
];
pub fn pin(kind: &str) -> Color {
    PINS.iter()
        .find(|(name, _)| *name == kind)
        .map_or(Color::WHITE, |p| p.1)
}

/// Sizes that differ between a wide window and a small one.
#[derive(Clone, Copy, PartialEq)]
pub struct Sizes {
    pub compact: bool,
    pub toolbar: f32,
    pub library: f32,
    pub details: f32,
    pub tree_row: f32,
    pub row: f32,
    pub section: f32,
    pub label: f32,
}
pub const WIDE: Sizes = Sizes {
    compact: false,
    toolbar: 46.,
    library: 248.,
    details: 352.,
    tree_row: 26.,
    row: 30.,
    section: 28.,
    label: 180.,
};
pub const COMPACT: Sizes = Sizes {
    compact: true,
    toolbar: 38.,
    library: 200.,
    details: 304.,
    tree_row: 24.,
    row: 26.,
    section: 26.,
    label: 158.,
};
/// Below this width the small sizes apply.
pub const ROOMY: f32 = 1500.;
pub const DOCK: f32 = 28.;
pub const STATUS: f32 = 24.;
pub const GAP: f32 = 4.;

/// Text styles: size, weight and line height.
#[derive(Clone, Copy, PartialEq)]
pub enum Face {
    Small,
    Caption,
    Ui,
    Button,
    Strong,
    Number,
    Menu,
    Brand,
    Subhead,
    Heading,
}
impl Face {
    pub fn style(self, styles: &Styles) -> TextStyle {
        let (size, weight) = match self {
            Face::Small => (11., 450.),
            Face::Caption => (11., 550.),
            Face::Ui => (12., 450.),
            Face::Button => (12., 520.),
            Face::Strong => (12., 600.),
            Face::Number => (12., 500.),
            Face::Menu => (13., 480.),
            Face::Brand => (13., 660.),
            Face::Subhead => (14., 600.),
            Face::Heading => (16., 600.),
        };
        let body = styles.theme.typography.body.clone();
        body.with_size(size).with_weight(FontWeight::new(weight))
    }
}

/// Which part of a text stands at its x.
#[derive(Clone, Copy, PartialEq)]
pub enum At {
    Start,
    Middle,
    End,
}

/// Laid-out texts of a painted part, in the order they are drawn.
#[derive(Default)]
pub struct Texts {
    caches: Vec<TextCache>,
}
impl Texts {
    fn at(&mut self, slot: usize) -> &mut TextCache {
        if self.caches.len() <= slot {
            self.caches.resize_with(slot + 1, TextCache::default);
        }
        &mut self.caches[slot]
    }
}

/// Draws with the design's text styles and icons.
pub struct Pen<'a, 'b> {
    pub cx: &'a mut PaintCx<'b>,
    pub styles: Rc<Styles>,
    pub tones: EditorTones,
    texts: &'a mut Texts,
    next: usize,
}
impl<'a, 'b> Pen<'a, 'b> {
    pub fn new(cx: &'a mut PaintCx<'b>, texts: &'a mut Texts) -> Self {
        let styles = cx.styles();
        Self {
            tones: EditorTones::resolve(&styles),
            styles,
            cx,
            texts,
            next: 0,
        }
    }
    pub fn rect(&self) -> Rect {
        self.cx.rect()
    }
    pub fn ink(&self) -> Color {
        self.styles.palette.anchors.text
    }
    pub fn bright(&self) -> Color {
        self.styles.palette.text_strong
    }
    pub fn dim(&self) -> Color {
        self.styles.palette.anchors.text_muted
    }
    pub fn fill(&mut self, r: Rect, radius: f32, color: Color) {
        self.cx.list().fill_rounded_rect(r, radius, color);
    }
    pub fn frame(&mut self, r: Rect, radius: f32, fill: Color, edge: Color) {
        let border = Some(Border::new(1., edge));
        self.cx.list().rounded_rect(r, radius, fill, border);
    }
    /// The hard shadow of something floating at `r`.
    pub fn shadow(&mut self, r: Rect) {
        let r = r.translate(astra::Vec2::new(1., 3.));
        self.fill(r, 4., self.tones.shadow);
    }
    pub fn separator(&mut self, x: f32, y: f32, height: f32) {
        let r = Rect::from_xywh(x, (y - height / 2.).round(), 1., height);
        self.cx.list().fill_rect(r, self.tones.divider);
    }
    /// The next text is kept as number `slot`. For parts that scroll: a text keeps its place
    /// whatever is drawn before it.
    pub fn slot(&mut self, slot: usize) {
        self.next = slot;
    }
    pub fn dot(&mut self, x: f32, y: f32, radius: f32, color: Color) {
        let r = Rect::from_xywh(x - radius, y - radius, 2. * radius, 2. * radius);
        self.fill(r, radius, color);
    }
    /// A thin bar that is filled up to `done`, from 0 to 1.
    pub fn progress(&mut self, r: Rect, done: f32) {
        let (field, line) = (self.styles.palette.field, self.tones.line);
        self.fill(r, 2., field);
        self.fill(
            Rect {
                max: Point::new(r.x() + r.width() * done, r.max.y),
                ..r
            },
            2.,
            line,
        );
    }
    /// The strip at the top of a dock, with its name on a tab of this width.
    pub fn dock(&mut self, r: Rect, name: &str, icon: Icon, tab: f32) {
        let tones = self.tones;
        let panel = self.styles.palette.anchors.surface;
        self.fill(r, 0., tones.recess);
        self.fill(Rect::from_xywh(r.x(), r.y(), tab, r.height()), 3., panel);
        self.fill(
            Rect::from_xywh(r.x() + 2., r.y(), tab - 4., 2.),
            0.,
            tones.line,
        );
        let y = r.y() + DOCK / 2.;
        let (ink, bright) = (self.ink(), self.bright());
        self.icon(icon, r.x() + 16., y, 16., ink);
        self.text(r.x() + 31., y, name, Face::Strong, bright);
    }
    /// `icon` centred on a point.
    pub fn icon(&mut self, icon: Icon, x: f32, y: f32, size: f32, color: Color) {
        let r = Rect::from_xywh(x - size / 2., y - size / 2., size, size);
        icon.paint(self.cx.list(), r, color);
    }
    /// Writes `text` with its middle on the line `y`. Returns its width.
    pub fn text(&mut self, x: f32, y: f32, text: &str, face: Face, color: Color) -> f32 {
        self.write((x, y), f32::INFINITY, text, face, color, At::Start)
    }
    pub fn text_at(&mut self, at: At, x: f32, y: f32, text: &str, face: Face, color: Color) -> f32 {
        self.write((x, y), f32::INFINITY, text, face, color, at)
    }
    /// Cut with an ellipsis where it does not fit in `width`.
    pub fn fit(&mut self, x: f32, y: f32, width: f32, text: &str, face: Face, color: Color) {
        self.write((x, y), width, text, face, color, At::Start);
    }
    /// Writes `text` in lines of at most `width` from `y` down, or only measures it without
    /// a colour. Returns its height.
    pub fn paragraph(
        &mut self,
        (x, y): (f32, f32),
        width: f32,
        text: &str,
        face: Face,
        color: Option<Color>,
    ) -> f32 {
        let style = face.style(&self.styles);
        let cache = self.texts.at(self.next);
        self.next += 1;
        let layout = cache.get_wrapped(self.cx.fonts(), text, &style, Some(width));
        if let Some(color) = color {
            self.cx.list().text(Point::new(x, y), &layout, color);
        }
        layout.size().height
    }
    /// How wide a text is.
    pub fn width(&mut self, text: &str, face: Face) -> f32 {
        let style = face.style(&self.styles);
        let cache = self.texts.at(self.next);
        self.next += 1;
        cache.get(self.cx.fonts(), text, &style).size().width
    }
    fn write(
        &mut self,
        (x, y): (f32, f32),
        width: f32,
        text: &str,
        face: Face,
        color: Color,
        at: At,
    ) -> f32 {
        let style = face.style(&self.styles);
        let cache = self.texts.at(self.next);
        self.next += 1;
        let layout = if width.is_finite() {
            cache.get_elided(self.cx.fonts(), text, &style, width.max(0.))
        } else {
            cache.get(self.cx.fonts(), text, &style)
        };
        let wide = layout.size().width;
        let x = match at {
            At::Start => x,
            At::Middle => x - wide / 2.,
            At::End => x - wide,
        };
        // The specification puts the baseline 0.35 of the size below the middle.
        let baseline = y.round() + (style.size * 0.35).round();
        let origin = Point::new(x, baseline - layout.first_baseline());
        self.cx.list().text(origin, &layout, color);
        wide
    }
    /// The mark of the application: two peaks, 24 by 20.
    pub fn logo(&mut self, x: f32, y: f32) {
        const NEAR: [(f32, f32); 6] = [
            (0., 18.),
            (10., 1.),
            (15., 10.),
            (12., 14.),
            (10., 9.),
            (5., 18.),
        ];
        const FAR: [(f32, f32); 6] = [
            (9., 18.),
            (17., 6.),
            (24., 18.),
            (19., 18.),
            (17., 14.),
            (14., 18.),
        ];
        for (shape, color) in [(NEAR, 0x62B6FF), (FAR, 0xE0EFFF)] {
            self.polygon(Point::new(x, y), &shape, Color::from_hex(color));
        }
    }
    /// Fills a small shape row by row.
    fn polygon(&mut self, at: Point, points: &[(f32, f32)], color: Color) {
        const STEP: f32 = 0.5;
        let mut y = 0.;
        while y < 20. {
            let middle = y + STEP / 2.;
            let mut cuts: Vec<f32> = Vec::new();
            for (i, &(ax, ay)) in points.iter().enumerate() {
                let (bx, by) = points[(i + 1) % points.len()];
                if (ay <= middle) != (by <= middle) {
                    cuts.push(ax + (middle - ay) / (by - ay) * (bx - ax));
                }
            }
            cuts.sort_by(f32::total_cmp);
            for pair in cuts.as_chunks::<2>().0 {
                let row = Rect::from_xywh(at.x + pair[0], at.y + y, pair[1] - pair[0], STEP);
                self.cx.list().fill_rect(row, color);
            }
            y += STEP;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::library::specs;

    #[test]
    fn every_node_has_a_category_and_every_port_a_colour() {
        for spec in specs() {
            assert_eq!(category(spec.category).name, spec.group());
            for (kind, _) in spec.inputs.iter().chain(&spec.outputs) {
                assert!(PINS.iter().any(|p| p.0 == *kind), "{kind}");
            }
        }
        for c in &CATEGORIES {
            assert!(Color::WHITE.contrast(c.title) >= 4.5, "{}", c.name);
            assert!(
                c.accent.contrast(Color::from_hex(0x303030)) >= 4.5,
                "{}",
                c.name
            );
        }
    }
}
