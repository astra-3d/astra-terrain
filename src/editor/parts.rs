//! Small pieces the window is put together from: free placement, painted parts and buttons,
//! and the handles between panels.
use super::design::{Face, Pen, Texts};
use astra::layout::{Axis, Extent, SizeHint};
use astra::reactive::Signal;
use astra::render::Border;
use astra::style::EditorTones;
use astra::ui::{
    AccessState, ArrangeCx, Element, Event, EventCx, MeasureCx, PaintCx, Propagation, Role, Widget,
};
use astra::widgets::{Icon, Prop, Tooltip};
use astra::{CursorIcon, NamedKey, Point, PointerButton, Rect, Size};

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

/// A part that only draws itself. Clicks go through to what is behind it.
pub struct Paint {
    size: SizeHint,
    texts: Texts,
    draw: Box<dyn FnMut(&mut Pen<'_, '_>)>,
}
impl Paint {
    pub fn with(draw: impl FnMut(&mut Pen<'_, '_>) + 'static) -> Element {
        Element::new(Self {
            size: SizeHint::default(),
            texts: Texts::default(),
            draw: Box::new(draw),
        })
    }
}
impl Widget for Paint {
    fn measure(&mut self, _: &mut MeasureCx<'_>) -> SizeHint {
        self.size
    }
    fn paint(&mut self, cx: &mut PaintCx<'_>) {
        (self.draw)(&mut Pen::new(cx, &mut self.texts));
    }
    fn hit_test(&self, _: Point, _: Rect) -> bool {
        false
    }
}

/// How a [`Press`] is shown.
#[derive(Clone, Copy)]
pub struct State {
    pub hovered: bool,
    pub pressed: bool,
    pub on: bool,
    pub disabled: bool,
}
type Draw = Box<dyn FnMut(&mut Pen<'_, '_>, State)>;

/// A button that draws itself with a function.
pub struct Press {
    name: String,
    on: Option<Prop<bool>>,
    disabled: Prop<bool>,
    size: Size,
    texts: Texts,
    draw: Draw,
    action: Box<dyn FnMut(&mut EventCx<'_>)>,
}
impl Press {
    pub fn new(
        name: impl Into<String>,
        size: Size,
        draw: impl FnMut(&mut Pen<'_, '_>, State) + 'static,
        action: impl FnMut(&mut EventCx<'_>) + 'static,
    ) -> Self {
        Self {
            name: name.into(),
            on: None,
            disabled: false.into(),
            size,
            texts: Texts::default(),
            draw: Box::new(draw),
            action: Box::new(action),
        }
    }
    pub fn on(mut self, on: impl Into<Prop<bool>>) -> Self {
        self.on = Some(on.into());
        self
    }
    pub fn disabled(mut self, disabled: impl Into<Prop<bool>>) -> Self {
        self.disabled = disabled.into();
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
        let disabled = self.disabled.get();
        let state = State {
            hovered: !disabled && cx.is_hovered(),
            pressed: !disabled && cx.is_pressed(),
            on: self.on.as_ref().is_some_and(Prop::get),
            disabled,
        };
        (self.draw)(&mut Pen::new(cx, &mut self.texts), state);
        if cx.shows_focus() {
            let focus = EditorTones::resolve(&cx.styles()).focus;
            let r = cx.rect();
            cx.list().stroke_rounded_rect(r, 3., Border::new(2., focus));
        }
    }
    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Propagation {
        if self.disabled.get_untracked() {
            return Propagation::Continue;
        }
        match event {
            Event::PointerDown {
                button: PointerButton::Primary,
                ..
            } => {}
            Event::PointerUp {
                button: PointerButton::Primary,
                position,
            } => {
                // The press that closes a menu is not one of this button, so its release
                // does not open the menu again.
                if cx.is_pressed() && cx.rect().contains(*position) {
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
        !self.disabled.get_untracked()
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
            disabled: self.disabled.get_untracked(),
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

/// What fills a button behind its icon and text.
#[derive(Clone, Copy, PartialEq)]
pub enum Look {
    /// Nothing until the pointer is over it.
    Bare,
    Plain,
    Main,
}
/// Fills the button being drawn and returns the colour for what is on it.
pub fn backdrop(pen: &mut Pen<'_, '_>, state: State, look: Look) -> astra::Color {
    let t = pen.tones;
    let lit = look == Look::Main || state.on;
    let fill = match (state.disabled, state.pressed, state.hovered) {
        (true, ..) => None,
        (_, true, _) => Some(t.pressed),
        (_, _, true) if lit => Some(t.primary.mix(t.line, 0.5)),
        (_, _, true) => Some(t.hover),
        _ if lit => Some(t.primary),
        _ if look == Look::Plain => Some(t.button),
        _ => None,
    };
    if let Some(fill) = fill {
        let r = pen.rect();
        pen.fill(r, 3., fill);
    }
    if state.disabled {
        pen.styles.palette.text_disabled
    } else if lit || state.pressed {
        pen.bright()
    } else {
        pen.ink()
    }
}

/// A button with an icon, and with a text unless that is empty. `drop` for one that opens a
/// menu.
pub fn button(
    name: impl Into<String>,
    icon: Icon,
    text: &'static str,
    drop: bool,
    look: Look,
    size: Size,
    action: impl FnMut(&mut EventCx<'_>) + 'static,
) -> Press {
    Press::new(
        name,
        size,
        move |pen, state| {
            let ink = backdrop(pen, state, look);
            let r = pen.rect();
            let y = r.center().y;
            // Only the icon where there is no room for more.
            if text.is_empty() || r.width() < 48. {
                pen.icon(icon, r.center().x, y, 16., ink);
            } else {
                pen.icon(icon, r.x() + 16., y, 16., ink);
                pen.text(r.x() + 30., y, text, Face::Button, ink);
                if drop {
                    pen.icon(super::icons::DOWN, r.max.x - 13., y, 12., ink);
                }
            }
        },
        action,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use astra::ui::{InputEvent, Ui};
    use astra::widgets::{Dropdown, MenuEntry};
    use std::time::Duration;

    #[test]
    fn a_second_click_closes_the_menu() {
        let open = astra::reactive::signal(false);
        let press = Press::new(
            "Menu",
            Size::new(80., 24.),
            |_, _| {},
            move |cx| {
                Dropdown::new(vec![MenuEntry::item("One", None, |_| {})])
                    .open_signal(open)
                    .open(cx);
            },
        );
        let mut ui = Ui::new(astra::text::FontSystem::new(), press);
        ui.set_size(Size::new(400., 300.));
        ui.frame(Duration::ZERO);
        ui.handle_input(InputEvent::PointerMove(Point::new(10., 10.)));
        for expected in [true, false, true, false] {
            for pressed in [true, false] {
                ui.handle_input(InputEvent::PointerButton {
                    button: PointerButton::Primary,
                    pressed,
                });
                ui.frame(Duration::ZERO);
            }
            assert_eq!(open.get(), expected);
        }
    }
}
