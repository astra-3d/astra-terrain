//! Small pieces the window is put together from: free placement, painted buttons, the
//! handles between panels, and the icons, which are drawn here as strokes.
use astra::layout::{Axis, Extent, SizeHint};
use astra::reactive::Signal;
use astra::render::Border;
use astra::ui::{
    AccessState, ArrangeCx, Element, Event, EventCx, MeasureCx, PaintCx, Propagation, Role, Widget,
};
use astra::widgets::{Icon, Prop, Stroke, Tooltip};
use astra::{Color, CursorIcon, NamedKey, Point, PointerButton, Rect, Size};

/// Colours measured from the reference captures.
pub mod colour {
    use astra::Color;
    pub const SURFACE: Color = Color::from_hex(0x2B2B2B);
    pub const LINE: Color = Color::from_hex(0x5B5B5B);
    pub const TEXT: Color = Color::from_hex(0xF4F4F5);
    pub const ACCENT: Color = Color::from_hex(0x5E81AC);
    pub const DARK: Color = Color::from_hex(0x191919);
}

type Spot = Box<dyn Fn(Rect) -> Rect>;

/// Places each child where its function says, in order from back to front.
pub struct Pins {
    spots: Vec<Spot>,
    size: SizeHint,
}
impl Pins {
    pub fn layout() -> Pinned {
        Pinned {
            pins: Self {
                spots: Vec::new(),
                size: SizeHint::new(Extent::expanding(0., 0.), Extent::expanding(0., 0.)),
            },
            children: Vec::new(),
        }
    }
}
/// A [`Pins`] being filled.
pub struct Pinned {
    pins: Pins,
    children: Vec<Element>,
}
impl Pinned {
    pub fn at(mut self, spot: impl Fn(Rect) -> Rect + 'static, child: impl Into<Element>) -> Self {
        self.pins.spots.push(Box::new(spot));
        self.children.push(child.into());
        self
    }
    /// Asks for a height instead of taking what is there.
    pub fn height(mut self, height: f32) -> Self {
        self.pins.size.height = Extent::fixed(height);
        self
    }
    pub fn build(self) -> Element {
        Element::new(self.pins).children(self.children)
    }
}
impl Widget for Pins {
    fn measure(&mut self, _: &mut MeasureCx<'_>) -> SizeHint {
        self.size
    }
    fn arrange(&mut self, cx: &mut ArrangeCx<'_>) {
        let rect = cx.rect();
        for (i, spot) in self.spots.iter().enumerate() {
            cx.place_child(i, spot(rect));
        }
    }
}

/// How a [`Press`] is shown.
#[derive(Clone, Copy)]
pub struct State {
    pub hovered: bool,
    pub pressed: bool,
    pub on: bool,
}
type Draw = Box<dyn FnMut(&mut PaintCx<'_>, State)>;

/// A button that draws itself with a function.
pub struct Press {
    name: String,
    on: Option<Prop<bool>>,
    size: Size,
    draw: Draw,
    action: Box<dyn FnMut(&mut EventCx<'_>)>,
}
impl Press {
    pub fn new(
        name: impl Into<String>,
        size: Size,
        draw: impl FnMut(&mut PaintCx<'_>, State) + 'static,
        action: impl FnMut(&mut EventCx<'_>) + 'static,
    ) -> Self {
        Self {
            name: name.into(),
            on: None,
            size,
            draw: Box::new(draw),
            action: Box::new(action),
        }
    }
    pub fn on(mut self, on: impl Into<Prop<bool>>) -> Self {
        self.on = Some(on.into());
        self
    }
    /// With its name in a tooltip.
    pub fn tip(self) -> Element {
        Tooltip::new(self.name.clone()).with(self)
    }
}
impl Widget for Press {
    fn measure(&mut self, _: &mut MeasureCx<'_>) -> SizeHint {
        SizeHint::new(
            Extent::fixed(self.size.width),
            Extent::fixed(self.size.height),
        )
    }
    fn paint(&mut self, cx: &mut PaintCx<'_>) {
        let state = State {
            hovered: cx.is_hovered(),
            pressed: cx.is_pressed(),
            on: self.on.as_ref().is_some_and(Prop::get),
        };
        (self.draw)(cx, state);
        if cx.shows_focus() {
            let r = cx.rect();
            cx.list()
                .stroke_rounded_rect(r, 3., Border::new(1., colour::ACCENT));
        }
    }
    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Propagation {
        match event {
            Event::PointerDown {
                button: PointerButton::Primary,
                ..
            } => {}
            Event::PointerUp {
                button: PointerButton::Primary,
                position,
            } => {
                if cx.rect().contains(*position) {
                    (self.action)(cx);
                }
            }
            Event::Key(k)
                if k.pressed
                    && !k.repeat
                    && (k.key.is(NamedKey::Enter) || k.key.is(NamedKey::Space)) =>
            {
                (self.action)(cx);
            }
            _ => return Propagation::Continue,
        }
        Propagation::Stop
    }
    fn accepts_focus(&self) -> bool {
        true
    }
    fn role(&self) -> Role {
        Role::Button
    }
    fn label(&self) -> Option<String> {
        Some(self.name.clone())
    }
    fn access_state(&self) -> AccessState {
        AccessState {
            selected: self.on.as_ref().map(Prop::get_untracked),
            ..AccessState::default()
        }
    }
}

/// An invisible handle between two panels.
pub struct Grip {
    axis: Axis,
    size: Signal<f32>,
    /// Whether the panel it sizes is before the handle.
    before: bool,
    limits: (f32, f32),
    drag: Option<(f32, f32)>,
}
impl Grip {
    pub fn new(axis: Axis, size: Signal<f32>, before: bool, limits: (f32, f32)) -> Self {
        Self {
            axis,
            size,
            before,
            limits,
            drag: None,
        }
    }
    fn along(&self, p: Point) -> f32 {
        match self.axis {
            Axis::Horizontal => p.x,
            Axis::Vertical => p.y,
        }
    }
}
impl Widget for Grip {
    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Propagation {
        cx.set_cursor(match self.axis {
            Axis::Horizontal => CursorIcon::ResizeHorizontal,
            Axis::Vertical => CursorIcon::ResizeVertical,
        });
        match event {
            Event::PointerDown {
                position,
                button: PointerButton::Primary,
                ..
            } => {
                self.drag = Some((self.along(*position), self.size.get_untracked()));
                Propagation::Stop
            }
            Event::PointerMove { position } => {
                if let Some((from, size)) = self.drag {
                    let by = self.along(*position) - from;
                    let size = size + if self.before { by } else { -by };
                    self.size
                        .set_if_changed(size.clamp(self.limits.0, self.limits.1).round());
                }
                Propagation::Continue
            }
            Event::PointerUp { .. } | Event::WindowFocusLost => {
                self.drag = None;
                Propagation::Continue
            }
            _ => Propagation::Continue,
        }
    }
}

/// `icon` centred in `r`, `size` wide.
pub fn centred(cx: &mut PaintCx<'_>, icon: Icon, r: Rect, size: f32, color: Color) {
    let c = r.center();
    let area = Rect::from_xywh(c.x - size / 2., c.y - size / 2., size, size);
    icon.paint(cx.list(), area, color);
}

use Stroke::{Circle, Curve, Dot, Lines, Rect as Frame};
macro_rules! icons { ($($name:ident = [$($stroke:expr),* $(,)?];)*) => {
    $(pub const $name: Icon = Icon::new(&[$($stroke),*]);)*
} }
icons! {
    NODES = [Frame((2., 2.), (5.5, 5.5), 0.3), Frame((8.7, 2.), (5.3, 5.5), 0.3), Frame((2., 8.7), (5.5, 5.3), 0.3)];
    LINKS = [Lines(&[(2.5, 8.), (6.5, 8.)]), Lines(&[(13.5, 3.), (10., 3.), (6.5, 8.), (10., 13.), (13.5, 13.)])];
    RELOAD = [Curve([(13.8, 6.2), (12.6, 2.6), (8.8, 0.9), (5.3, 2.2)]), Curve([(5.3, 2.2), (1.6, 3.6), (0.4, 8.6), (3.2, 11.9)]),
        Curve([(3.2, 11.9), (6.2, 15.3), (11.8, 14.4), (13.7, 10.)]), Lines(&[(14.6, 2.6), (13.9, 6.3), (10.2, 5.6)])];
    FIT = [Frame((5., 5.), (6., 6.), 0.8), Lines(&[(6.3, 2.), (8., 0.6), (9.7, 2.)]), Lines(&[(6.3, 14.), (8., 15.4), (9.7, 14.)]),
        Lines(&[(2., 6.3), (0.6, 8.), (2., 9.7)]), Lines(&[(14., 6.3), (15.4, 8.), (14., 9.7)])];
    ONE = [Circle((8., 8.), 3.8)];
    CROSS = [Lines(&[(4., 4.), (12., 12.)]), Lines(&[(12., 4.), (4., 12.)])];
    CHEVRON = [Lines(&[(4.5, 5.), (11., 8.), (4.5, 11.)])];
    MORE = [Circle((2.8, 8.), 1.5), Circle((8., 8.), 1.5), Circle((13.2, 8.), 1.5)];
    CUBE = [Lines(&[(8., 4.5), (12., 6.7), (12., 11.3), (8., 13.5), (4., 11.3), (4., 6.7), (8., 4.5)]),
        Lines(&[(4., 6.7), (8., 9.), (12., 6.7)]), Lines(&[(8., 9.), (8., 13.5)]), Lines(&[(8., 4.5), (8., 0.8)]),
        Lines(&[(12., 11.3), (15.2, 13.2)]), Lines(&[(4., 11.3), (0.8, 13.2)])];
    PIN = [Lines(&[(4.2, 1.6), (11.8, 1.6)]), Lines(&[(5.7, 1.6), (5.7, 6.4), (3.4, 9.4), (12.6, 9.4), (10.3, 6.4), (10.3, 1.6)]), Lines(&[(8., 9.4), (8., 14.6)])];
    UPDATE = [Curve([(13., 5.6), (11.4, 2.6), (7.6, 1.8), (4.9, 3.9)]), Curve([(4.9, 3.9), (2., 6.2), (2., 10., ), (4.9, 12.2)]),
        Curve([(4.9, 12.2), (7.8, 14.4), (11.8, 13.2), (13.2, 9.8)]), Lines(&[(13.4, 2.4), (13.4, 6.2), (9.6, 6.2)])];
    INFO = [Circle((8., 8.), 6.), Lines(&[(8., 7.6), (8., 11.2)]), Dot((8., 5.1), 0.95)];
    BOOKMARK = [Lines(&[(4.4, 13.4), (4.4, 2.8), (11.6, 2.8), (11.6, 13.4), (8., 11.4), (4.4, 13.4)]), Lines(&[(5.6, 3.8), (5.6, 11.6)]),
        Lines(&[(6.8, 3.8), (6.8, 11.)]), Lines(&[(8., 3.8), (8., 10.4)]), Lines(&[(9.2, 3.8), (9.2, 11.)]), Lines(&[(10.4, 3.8), (10.4, 11.6)])];
    REVERT = [Lines(&[(11.8, 13.), (11.8, 6.)]), Curve([(11.8, 6.), (11.8, 1.8), (5.6, 1.8), (5.6, 6.)]), Lines(&[(5.6, 6.), (5.6, 11.6)]), Lines(&[(2.8, 8.8), (5.6, 11.6), (8.4, 8.8)])];
    LOAD = [Lines(&[(8., 13.8), (3.6, 13.8), (3.6, 2.), (8.8, 2.), (12.4, 5.6), (12.4, 8.)]), Lines(&[(8.6, 2.2), (8.6, 5.8), (12.2, 5.8)]), Lines(&[(13.8, 13.8), (10., 10.)]), Lines(&[(10., 13.), (10., 10.), (13., 10.)])];
    SAVE = [Lines(&[(2.6, 2.6), (10.8, 2.6), (13.4, 5.2), (13.4, 13.4), (2.6, 13.4), (2.6, 2.6)]), Lines(&[(4.8, 5.4), (9.2, 5.4)]), Dot((8., 10.), 1.9)];
    RESET = [Curve([(3., 8.), (3., 1.2), (13.8, 1.2), (13.8, 8.)]), Curve([(13.8, 8.), (13.8, 13.), (8., 14.8), (4.9, 11.9)]), Lines(&[(0.9, 6.2), (3., 8.4), (5.2, 6.2)]), Dot((8.4, 7.8), 1.2)];
    HELP = [Dot((8., 8.), 6.8)];
    HELP_MARK = [Curve([(6., 6.4), (6., 3.6), (10.2, 3.6), (10., 6.4)]), Curve([(10., 6.4), (9.8, 7.8), (8., 7.8), (8., 9.6)]), Dot((8., 11.8), 0.95)];
    WEB = [Curve([(7., 11.), (0.4, 11.4), (0.4, 4.6), (7., 5.)]), Curve([(9., 5.), (15.6, 4.6), (15.6, 11.4), (9., 11.)]), Lines(&[(5.2, 8.), (10.8, 8.)])];
    EYE = [Curve([(1., 8.), (4., 1.8), (12., 1.8), (15., 8.)]), Curve([(1., 8.), (4., 14.2), (12., 14.2), (15., 8.)]), Circle((8., 8.), 2.1)];
    EYE_OFF = [Curve([(1., 7.), (4., 12.4), (12., 12.4), (15., 7.)])];
    PALETTE = [Curve([(8., 1.4), (-0.8, 1.6), (-0.8, 14.4), (8., 14.6)]), Curve([(8., 14.6), (9.6, 14.4), (8., 12.6), (8.6, 11.2)]), Curve([(8.6, 11.2), (9.6, 9.6), (14.6, 11.8), (14.6, 7.6)]), Curve([(14.6, 7.6), (14.6, 4.), (11.4, 1.4), (8., 1.4)]),
        Dot((4.4, 7.8), 1.), Dot((6.2, 4.8), 1.), Dot((9.8, 4.8), 1.)];
    PEAKS = [Lines(&[(1., 12.4), (5.2, 6.8), (7.4, 9.6)]), Lines(&[(1., 12.4), (15., 12.4), (9.8, 4.6), (4.6, 12.4)])];
    SPHERES = [Circle((3.4, 8.), 2.), Dot((11., 8.), 4.)];
    ROUTE = [Circle((3., 3.6), 1.7), Circle((13., 12.4), 1.7), Curve([(4.8, 3.6), (14.6, 3.), (13.6, 8.), (8., 8.)]), Curve([(8., 8.), (1.6, 8.), (1.8, 13.), (11.2, 12.4)])];
    POINTS = [Circle((5.6, 3.6), 2.2), Circle((4., 11.2), 2.2), Circle((12., 12.), 2.2)];
    WAVES = [Curve([(1., 3.6), (5., 0.6), (7., 6.6), (15., 2.6)]), Curve([(1., 6.8), (5., 3.8), (7., 9.8), (15., 5.8)]), Curve([(1., 10.), (5., 7.), (7., 13.), (15., 9.)]), Curve([(1., 13.2), (5., 10.2), (7., 16.2), (15., 12.2)])];
}
