//! The viewer: the terrain in perspective or as a flat map, with points and paths on it,
//! drawn on the GPU.
use super::document::{BUILT, Document};
use super::field::{Field, Line, Picture, Points, Value, parallel};
use astra::reactive::{Signal, signal};
use astra::render::{
    GpuFrame,
    wgpu::{self, util::DeviceExt},
};
use astra::ui::{Element, Event, EventCx, Propagation};
use astra::viewport::Viewport;
use astra::{CursorIcon, Key, NamedKey, Point, PointerButton, Rect, Vec2};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Eye {
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
    pub target: [f32; 3],
}
impl Default for Eye {
    /// From the front and a little to the side, with the terrain filling the view.
    fn default() -> Self {
        Self {
            yaw: 0.42,
            pitch: 0.6,
            distance: 3.,
            target: [0., 0.12, 0.],
        }
    }
}
impl Eye {
    /// Right, up and forward.
    pub fn axes(self) -> [[f32; 3]; 3] {
        let ((sy, cy), (sp, cp)) = (self.yaw.sin_cos(), self.pitch.sin_cos());
        [
            [cy, 0., sy],
            [sy * sp, cp, -cy * sp],
            [sy * cp, -sp, -cy * cp],
        ]
    }
    fn orbit(&mut self, yaw: f32, pitch: f32) {
        self.yaw = (self.yaw + yaw).rem_euclid(std::f32::consts::TAU);
        self.pitch = (self.pitch + pitch).clamp(0.02, 1.57);
    }
    /// Closer to `to` or away from the target, for positive and negative steps.
    fn zoom(&mut self, steps: f32, to: Option<[f32; 3]>) {
        let before = self.distance;
        self.distance = (before * 0.88f32.powf(steps)).clamp(0.04, 20.);
        // What is under the pointer stays there, as everything shrinks towards it.
        if let Some(to) = to.filter(|_| steps > 0.) {
            let share = self.distance / before;
            for i in 0..3 {
                self.target[i] = to[i] + (self.target[i] - to[i]) * share;
            }
        }
    }
    /// The place on the ground under a point of the viewer, if there is one.
    fn ground(
        self,
        rect: Rect,
        at: Point,
        fov: f32,
        height: f32,
        field: &Field,
    ) -> Option<[f32; 3]> {
        let [right, up, forward] = self.axes();
        let half = (fov * 0.5).tan() / (rect.height().max(1.) * 0.5);
        let off = at - rect.center();
        let ray: [f32; 3] =
            std::array::from_fn(|i| forward[i] + (right[i] * off.x - up[i] * off.y) * half);
        let from: [f32; 3] = std::array::from_fn(|i| self.target[i] - forward[i] * self.distance);
        let place = |t: f32| -> [f32; 3] { std::array::from_fn(|i| from[i] + ray[i] * t) };
        let above = |p: [f32; 3]| {
            let (x, y) = (p[0] * 0.5 + 0.5, p[2] * 0.5 + 0.5);
            let inside = (0. ..=1.).contains(&x) && (0. ..=1.).contains(&y);
            inside.then(|| p[1] - field.at(x, y) * height)
        };
        // Steps that grow with the distance, then halves of the one that went below.
        let mut t = 0.005;
        let mut last = 0.;
        while t < 30. {
            if above(place(t)).is_some_and(|v| v <= 0.) {
                let (mut a, mut b) = (last, t);
                for _ in 0..12 {
                    let middle = (a + b) / 2.;
                    if above(place(middle)).is_some_and(|v| v <= 0.) {
                        b = middle;
                    } else {
                        a = middle;
                    }
                }
                return Some(place(b));
            }
            last = t;
            t += (t * 0.01).max(0.002);
        }
        None
    }
    fn pan(&mut self, dx: f32, dy: f32) {
        let [right, up, _] = self.axes();
        for i in 0..3 {
            self.target[i] += (up[i] * dy - right[i] * dx) * self.distance;
        }
    }
}

/// What the flat map shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Map {
    pub center: Point,
    /// Its size as a share of the viewer's height.
    pub zoom: f32,
}
impl Default for Map {
    fn default() -> Self {
        Self {
            center: Point::new(0.5, 0.5),
            zoom: 0.86,
        }
    }
}
impl Map {
    /// The place in the unit square under a point of the viewer.
    fn place(self, rect: Rect, at: Point) -> Point {
        self.center + (at - rect.center()) * (rect.height().max(1.) * self.zoom).recip()
    }
    fn pan(&mut self, height: f32, by: Vec2) {
        self.center = self.center + by * -(height.max(1.) * self.zoom).recip();
        self.center = Point::new(self.center.x.clamp(0., 1.), self.center.y.clamp(0., 1.));
    }
    /// Keeps what is under the pointer where it is.
    fn zoom_at(&mut self, rect: Rect, at: Point, steps: f32) {
        let before = self.place(rect, at);
        self.zoom = (self.zoom * 1.14f32.powf(steps)).clamp(0.2, 40.);
        let after = self.place(rect, at);
        self.center = self.center + (before - after);
    }
}
/// Colours the flat map can show heights in.
pub const PALETTES: [&str; 3] = ["Grey", "Land", "Heat"];

/// Everything the controls over the viewport edit.
#[derive(Clone, Copy)]
pub struct Options {
    /// A flat map instead of the terrain in perspective.
    pub flat: Signal<bool>,
    pub map: Signal<Map>,
    /// Index into [`PALETTES`].
    pub palette: Signal<usize>,
    /// Whether the flat map shows the light on the slopes.
    pub relief: Signal<bool>,
    pub eye: Signal<Eye>,
    pub normals: Signal<bool>,
    pub wireframe: Signal<bool>,
    pub height: Signal<f64>,
    pub fov: Signal<f64>,
    pub rotate: Signal<bool>,
    pub plane: Signal<bool>,
    pub terrain: Signal<bool>,
    pub water: Signal<bool>,
    pub gamma: Signal<f64>,
    pub bypass: Signal<bool>,
    pub tonemap: Signal<bool>,
    pub normal_scale: Signal<f64>,
    pub azimuth: Signal<f64>,
    pub zenith: Signal<f64>,
    pub shadows: Signal<bool>,
    /// Brightness of the picture, of the sun and of the sky, and how much haze is in the
    /// distance.
    pub exposure: Signal<f64>,
    pub sunlight: Signal<f64>,
    pub ambient: Signal<f64>,
    pub fog: Signal<f64>,
}
impl Options {
    pub fn new() -> Self {
        Self {
            flat: signal(false),
            map: signal(Map::default()),
            palette: signal(0),
            relief: signal(false),
            eye: signal(Eye::default()),
            normals: signal(false),
            wireframe: signal(false),
            height: signal(1.),
            fov: signal(45.),
            rotate: signal(false),
            plane: signal(false),
            terrain: signal(true),
            water: signal(true),
            gamma: signal(2.),
            bypass: signal(false),
            tonemap: signal(false),
            normal_scale: signal(1.),
            azimuth: signal(315.),
            zenith: signal(45.),
            shadows: signal(true),
            exposure: signal(1.),
            sunlight: signal(1.),
            ambient: signal(1.),
            fog: signal(0.),
        }
    }
}

struct Scene {
    ground: Option<Arc<Field>>,
    water: Option<Arc<Field>>,
    color: Option<Value>,
    bumps: Option<Arc<Picture>>,
    path: Option<Arc<Line>>,
    points: Option<Arc<Points>>,
    /// Bridges and houses, three points for each: both ends, and the middle of its side.
    built: [Option<Arc<Points>>; 2],
    /// The shape of the points, if they are objects, and the height of the first kind of
    /// it as a share of the map.
    objects: Option<(usize, f32)>,
    /// The flat map, the colours of heights on it and whether it has relief.
    map: Option<(Map, usize, bool)>,
    eye: Eye,
    height: f32,
    fov: f32,
    /// Towards the sun.
    sun: [f32; 3],
    shadows: bool,
    wireframe: bool,
    normals: bool,
    tonemap: bool,
    plane: bool,
    gamma: f32,
    normal_scale: f32,
    /// Exposure, sun, sky and haze.
    light: [f32; 4],
}
fn same(a: &Option<Value>, b: &Option<Value>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => a.same(b),
        _ => false,
    }
}
fn shared<T>(a: &Option<Arc<T>>, b: &Option<Arc<T>>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
        _ => false,
    }
}
impl PartialEq for Scene {
    fn eq(&self, o: &Self) -> bool {
        let looks = |s: &Self| {
            (
                (s.eye, s.height, s.fov, s.sun, s.map, s.objects),
                (s.shadows, s.wireframe, s.normals, s.tonemap, s.plane),
                (s.gamma, s.normal_scale, s.light),
            )
        };
        looks(self) == looks(o)
            && shared(&self.ground, &o.ground)
            && shared(&self.water, &o.water)
            && (self.built.iter().zip(&o.built)).all(|(a, b)| shared(a, b))
            && same(&self.color, &o.color)
            && shared(&self.bumps, &o.bumps)
            && shared(&self.path, &o.path)
            && shared(&self.points, &o.points)
    }
}

pub fn viewer(document: Document, options: Options) -> Element {
    let mut navigation = Navigation::default();
    let mut resources = None;
    let field = move |layer| {
        document
            .layer(layer)
            .and_then(|value| value.height().cloned())
    };
    let view = Viewport::new(
        "Terrain viewer",
        move |cx| {
            let o = options;
            if o.rotate.get() {
                cx.request_animation();
            }
            let (azimuth, zenith) = (o.azimuth.get() as f32, o.zenith.get() as f32);
            let ((sa, ca), (se, ce)) = (
                azimuth.to_radians().sin_cos(),
                zenith.to_radians().sin_cos(),
            );
            Scene {
                ground: field(1).filter(|_| o.terrain.get()),
                water: field(5).filter(|_| o.water.get()),
                color: document.layer(0).filter(|_| !o.bypass.get()),
                bumps: match document.layer(2) {
                    Some(Value::Texture(t)) => Some(t),
                    _ => None,
                },
                path: match document.layer(3) {
                    Some(Value::Path(line)) => Some(line),
                    _ => None,
                },
                points: match document.layer(4) {
                    Some(Value::Cloud(points)) => Some(points),
                    _ => None,
                },
                built: BUILT.map(|name| match document.built(name) {
                    Some(Value::Cloud(points)) => Some(points),
                    _ => None,
                }),
                objects: document.objects().map(|shape| {
                    (
                        shape,
                        (OBJECT_METRES[shape.min(3)] / document.world().metres()) as f32,
                    )
                }),
                map: (o.flat.get()).then(|| (o.map.get(), o.palette.get(), o.relief.get())),
                eye: o.eye.get(),
                // The map is 2 wide here.
                height: o.height.get() as f32 * document.world().relief() * 2.,
                fov: (o.fov.get() as f32).to_radians(),
                sun: [sa * ce, se, ca * ce],
                shadows: o.shadows.get(),
                wireframe: o.wireframe.get(),
                normals: o.normals.get(),
                tonemap: o.tonemap.get(),
                plane: o.plane.get(),
                gamma: o.gamma.get() as f32,
                normal_scale: o.normal_scale.get() as f32,
                light: [o.exposure, o.sunlight, o.ambient, o.fog].map(|v| v.get() as f32),
            }
        },
        move |scene, frame| draw(&mut resources, scene, frame),
    )
    .on_event(move |cx, event| navigation.input(document, options, cx, event));
    Element::new(view)
}

#[derive(Default)]
struct Navigation {
    drag: Option<(PointerButton, Point)>,
    last: Option<std::time::Duration>,
}
impl Navigation {
    fn input(
        &mut self,
        document: Document,
        options: Options,
        cx: &mut EventCx<'_>,
        event: &Event,
    ) -> Propagation {
        if options.flat.get_untracked() && !matches!(event, Event::AnimationFrame { .. }) {
            return self.flat_input(document, options.map, cx, event);
        }
        let eye = options.eye;
        match event {
            Event::AnimationFrame { elapsed } => {
                if options.rotate.get_untracked() {
                    if let Some(last) = self.last.replace(*elapsed) {
                        let dt = elapsed.saturating_sub(last).as_secs_f32().min(0.05);
                        eye.update(|e| e.orbit(dt * 0.4, 0.));
                    }
                    cx.request_paint();
                } else {
                    self.last = None;
                }
            }
            Event::PointerDown {
                position,
                button,
                clicks,
            } => {
                if *clicks == 2 && *button == PointerButton::Primary {
                    eye.set(Eye::default());
                } else {
                    self.drag = Some((*button, *position));
                    cx.set_cursor(CursorIcon::Grabbing);
                }
            }
            Event::PointerMove { position } => {
                let Some((button, from)) = self.drag else {
                    return Propagation::Continue;
                };
                let by = *position - from;
                self.drag = Some((button, *position));
                let pan = button != PointerButton::Primary || cx.modifiers().shift;
                let height = cx.rect().height().max(1.);
                eye.update(|e| {
                    if pan {
                        e.pan(by.x / height * 0.83, by.y / height * 0.83);
                    } else {
                        e.orbit(-by.x * 0.008, by.y * 0.008);
                    }
                });
                cx.set_cursor(CursorIcon::Grabbing);
            }
            Event::PointerUp { .. } | Event::WindowFocusLost | Event::FocusOut => self.drag = None,
            Event::Scroll { delta, position } => {
                let (rect, at) = (cx.rect(), *position);
                let to = astra::reactive::untrack(|| {
                    let ground = document.layer(1)?;
                    let fov = (options.fov.get() as f32).to_radians();
                    let height = options.height.get() as f32 * document.world().relief() * 2.;
                    eye.get().ground(rect, at, fov, height, ground.height()?)
                });
                eye.update(|e| e.zoom(delta.zoom_steps(), to));
            }
            Event::Key(k) if k.pressed => {
                let (yaw, pitch) = match &k.key {
                    Key::Named(NamedKey::ArrowLeft) => (0.1, 0.),
                    Key::Named(NamedKey::ArrowRight) => (-0.1, 0.),
                    Key::Named(NamedKey::ArrowUp) => (0., 0.08),
                    Key::Named(NamedKey::ArrowDown) => (0., -0.08),
                    Key::Named(NamedKey::Home) => {
                        eye.set(Eye::default());
                        return Propagation::Stop;
                    }
                    _ => return Propagation::Continue,
                };
                eye.update(|e| e.orbit(yaw, pitch));
            }
            _ => return Propagation::Continue,
        }
        Propagation::Stop
    }

    fn flat_input(
        &mut self,
        document: Document,
        map: Signal<Map>,
        cx: &mut EventCx<'_>,
        event: &Event,
    ) -> Propagation {
        let rect = cx.rect();
        match event {
            Event::PointerDown { clicks: 2, .. } => map.set(Map::default()),
            Event::PointerDown {
                position, button, ..
            } => {
                self.drag = Some((*button, *position));
                cx.set_cursor(CursorIcon::Grabbing);
            }
            Event::PointerMove { position } => {
                if let Some((button, from)) = self.drag {
                    self.drag = Some((button, *position));
                    map.update(|m| m.pan(rect.height(), *position - from));
                    cx.set_cursor(CursorIcon::Grabbing);
                } else {
                    // What is under the pointer.
                    let p = map.get_untracked().place(rect, *position);
                    let height = astra::reactive::untrack(|| document.layer(1));
                    if let (true, Some(field)) = (
                        (0. ..=1.).contains(&p.x) && (0. ..=1.).contains(&p.y),
                        height.as_ref().and_then(Value::height),
                    ) {
                        document.status.set_if_changed(format!(
                            "x {:.3}, y {:.3}, value {:.4}",
                            p.x,
                            1. - p.y,
                            field.at(p.x, p.y)
                        ));
                    }
                }
            }
            Event::PointerUp { .. } | Event::WindowFocusLost | Event::FocusOut => self.drag = None,
            Event::Scroll {
                delta, position, ..
            } => {
                map.update(|m| m.zoom_at(rect, *position, delta.zoom_steps()));
            }
            Event::Key(k) if k.pressed => {
                let by = match &k.key {
                    Key::Named(NamedKey::ArrowLeft) => Vec2::new(24., 0.),
                    Key::Named(NamedKey::ArrowRight) => Vec2::new(-24., 0.),
                    Key::Named(NamedKey::ArrowUp) => Vec2::new(0., 24.),
                    Key::Named(NamedKey::ArrowDown) => Vec2::new(0., -24.),
                    Key::Named(NamedKey::Home) => {
                        map.set(Map::default());
                        return Propagation::Stop;
                    }
                    _ => return Propagation::Continue,
                };
                map.update(|m| m.pan(rect.height(), by));
            }
            _ => return Propagation::Continue,
        }
        Propagation::Stop
    }
}
/// The largest number of mesh vertices along a side; finer detail is in the shading.
const MESH: usize = 512;

struct Maps {
    ground: Arc<Field>,
    water: Option<Arc<Field>>,
    color: Option<Value>,
    bumps: Option<Arc<Picture>>,
    mesh: usize,
    indices: wgpu::Buffer,
    /// Of the surface, and of the surface with its walls.
    counts: [u32; 2],
    group: wgpu::BindGroup,
}
/// How high objects of size 1 are, by shape.
const OBJECT_METRES: [f64; 4] = [18., 24., 3., 5.];
/// The colour of their dots on the flat map.
const OBJECT_DOTS: [[f32; 4]; 4] = [
    [0.19, 0.42, 0.15, 1.],
    [0.10, 0.32, 0.20, 1.],
    [0.36, 0.50, 0.20, 1.],
    [0.62, 0.59, 0.55, 1.],
];
/// Corners of one object: four bands of six sides, two triangles each.
const OBJECT_CORNERS: u32 = 4 * 6 * 6;
/// Corners of one bridge: a deck, two parapets and three piers, each a box.
const BRIDGE_CORNERS: u32 = 6 * 6 * 6;
/// Those of a house: a box and a roof of two slopes and two gables.
const HOUSE_CORNERS: u32 = 36 + 18;
/// Both ends of a deck or a ridge, and the middle of its side.
type Plan = [[f32; 3]; 3];

const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth24Plus;
const SAMPLES: u32 = 4;

/// What the picture is drawn into before its edges are smoothed.
struct Attachments {
    size: (u32, u32),
    depth: wgpu::TextureView,
    color: wgpu::TextureView,
}
impl Attachments {
    fn new(device: &wgpu::Device, width: u32, height: u32) -> Self {
        let attachment = |format| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("Terrain MSAA attachment"),
                    size: wgpu::Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: SAMPLES,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                    view_formats: &[],
                    texture_binding_view_dimension: None,
                })
                .create_view(&Default::default())
        };
        Self {
            size: (width, height),
            depth: attachment(DEPTH),
            color: attachment(GpuFrame::FORMAT),
        }
    }
}

/// The points and paths as instances of a line.
struct Marks {
    path: Option<Arc<Line>>,
    points: Option<Arc<Points>>,
    /// The shape of the points as dots, or none if they are no objects or stand upright.
    dots: Option<usize>,
    upright: bool,
    built: [Option<Arc<Points>>; 2],
    /// Those of the terrain, not of the flat map, and how many there are.
    plans: [Option<(wgpu::Buffer, u32)>; 2],
    objects: Option<wgpu::Buffer>,
    buffer: Option<wgpu::Buffer>,
    count: u32,
}
/// Start and radius, end, colour.
type Instance = [[f32; 4]; 3];
fn instances(path: Option<&Line>, points: Option<&Points>, object: Option<usize>) -> Vec<Instance> {
    // Pieces short enough to follow the ground.
    const PIECE: f32 = 1. / 96.;
    const LINE: [f32; 4] = [1., 0.72, 0.42, 1.];
    const KNOT: [f32; 4] = [1., 0.86, 0.70, 1.];
    const DOT: [f32; 4] = [0.55, 0.91, 0.99, 1.];
    let mut out = Vec::new();
    for (a, b) in path.into_iter().flat_map(Line::segments) {
        let length = (a[0] - b[0]).hypot(a[1] - b[1]);
        let count = (length / PIECE).ceil().clamp(1., 400.) as usize;
        let at = |i: usize| -> [f32; 3] {
            let t = i as f32 / count as f32;
            std::array::from_fn(|k| a[k] + (b[k] - a[k]) * t)
        };
        for i in 0..count {
            let ([x, y, z], [u, v, w]) = (at(i), at(i + 1));
            out.push([[x, y, z, 1.3], [u, v, w, 0.], LINE]);
        }
    }
    let dot = |[x, y, z]: [f32; 3], radius, color| [[x, y, z, radius], [x, y, z, 0.], color];
    // Knots only where they leave room to see the line.
    if let Some(line) = path.filter(|l| l.points.len() <= 64) {
        out.extend(line.points.iter().map(|&p| dot(p, 2.8, KNOT)));
    }
    if let Some(points) = points {
        let radius = if points.len() > 2000 { 2.2 } else { 3.6 };
        out.extend(points.iter().map(|&p| match object {
            Some(shape) => dot(p, 1.2 + p[2], OBJECT_DOTS[shape.min(3)]),
            None => dot(p, radius, DOT),
        }));
    }
    out
}
struct Resources {
    device: wgpu::Device,
    attachments: Attachments,
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::RenderPipeline,
    marker: wgpu::RenderPipeline,
    object: wgpu::RenderPipeline,
    /// For bridges and for houses.
    built: [wgpu::RenderPipeline; 2],
    uniforms: wgpu::Buffer,
    maps: Option<Maps>,
    marks: Marks,
}

fn texture(
    gpu: (&wgpu::Device, &wgpu::Queue),
    n: usize,
    format: wgpu::TextureFormat,
    data: &[u8],
) -> wgpu::TextureView {
    let size = wgpu::Extent3d {
        width: n as u32,
        height: n as u32,
        depth_or_array_layers: 1,
    };
    gpu.0
        .create_texture_with_data(
            gpu.1,
            &wgpu::TextureDescriptor {
                label: Some("Terrain map"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
                texture_binding_view_dimension: None,
            },
            Default::default(),
            data,
        )
        .create_view(&Default::default())
}
/// The depth of the water, which goes on below zero under the banks: how far the ground there
/// is above the water beside it. The second number is the same, but under the banks no
/// further below zero than the water beside them is deep. The shore is where it is zero, which
/// a steep bank would pull towards the samples in the water.
fn shored(ground: &Field, water: &Field) -> Vec<[f32; 2]> {
    let n = ground.n;
    let resized;
    let water = if water.n == n {
        water
    } else {
        resized = water.resized(n);
        &resized
    };
    // The surface and the depth as sums and how many samples are in them, on ever coarser
    // grids.
    let wet = parallel(n, |x, y| {
        let k = y * n + x;
        let depth = water.data[k];
        if depth > 0. {
            [ground.data[k] + depth, depth, 1.]
        } else {
            [0.; 3]
        }
    });
    let mut grids = vec![(n, wet)];
    // Corners of the drawn mesh can be this far from the water beside them.
    let mut reach = 1;
    while reach <= 2 * n.div_ceil(MESH) {
        let (m, fine) = grids.last().expect("starts with one");
        let (m, half) = (*m, m.div_ceil(2));
        let next = parallel(half, |x, y| {
            let mut sum = [0f32; 3];
            for (i, j) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let (i, j) = (2 * x + i, 2 * y + j);
                if i < m && j < m {
                    let v = fine[j * m + i];
                    sum = std::array::from_fn(|k| sum[k] + v[k]);
                }
            }
            sum
        });
        grids.push((half, next));
        reach *= 2;
    }
    parallel(n, |x, y| {
        let k = y * n + x;
        if water.data[k] > 0. {
            return [water.data[k]; 2];
        }
        // The nearest water, from the finest grid that has some around here.
        for (level, (m, grid)) in grids.iter().enumerate() {
            let (cx, cy) = (x >> level, y >> level);
            let mut sum = [0f32; 3];
            for j in cy.saturating_sub(1)..=(cy + 1).min(m - 1) {
                for i in cx.saturating_sub(1)..=(cx + 1).min(m - 1) {
                    let v = grid[j * m + i];
                    sum = std::array::from_fn(|k| sum[k] + v[k]);
                }
            }
            if sum[2] > 0. {
                // Where the ground falls away, the water ends all the same.
                let below = (sum[0] / sum[2] - ground.data[k]).min(-1e-3);
                return [below, below.max(-(sum[1] / sum[2]).max(1e-3))];
            }
        }
        [-1.; 2]
    })
}

fn heights(gpu: (&wgpu::Device, &wgpu::Queue), field: Option<&Field>) -> wgpu::TextureView {
    let format = wgpu::TextureFormat::R32Float;
    match field {
        Some(f) => texture(gpu, f.n, format, bytemuck::cast_slice(&f.data)),
        None => texture(gpu, 1, format, &[0; 4]),
    }
}
fn colors(gpu: (&wgpu::Device, &wgpu::Queue), value: Option<&Value>) -> wgpu::TextureView {
    let byte = |v: f32| (v.clamp(0., 1.) * 255. + 0.5) as u8;
    let (n, data) = match value {
        None => (1, vec![255; 4]),
        Some(Value::Texture(t)) => (t.n, t.data.iter().flatten().copied().map(byte).collect()),
        Some(Value::Height(f) | Value::Kernel(f)) => {
            let (lo, hi) = f.range();
            let span = (hi - lo).max(1e-6);
            let grey = f.data.iter().flat_map(|v| {
                let v = byte((v - lo) / span * 0.86);
                [v, v, v, 255]
            });
            (f.n, grey.collect())
        }
        Some(_) => (1, vec![255; 4]),
    };
    texture(gpu, n, wgpu::TextureFormat::Rgba8Unorm, &data)
}

impl Resources {
    fn new(device: &wgpu::Device, width: u32, height: u32) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Heightmap viewer"),
            source: wgpu::ShaderSource::Wgsl(include_str!("viewer.wgsl").into()),
        });
        let map = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: false },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Heightmap viewer"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                map(1),
                map(2),
                map(3),
                map(4),
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Heightmap viewer"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = |vertex, fragment, buffers: &[Option<wgpu::VertexBufferLayout<'_>>]| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("Heightmap viewer"),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(vertex),
                    compilation_options: Default::default(),
                    buffers,
                },
                primitive: Default::default(),
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(wgpu::CompareFunction::LessEqual),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: wgpu::MultisampleState {
                    count: SAMPLES,
                    ..Default::default()
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(fragment),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: GpuFrame::FORMAT,
                        blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let object = wgpu::VertexBufferLayout {
            array_stride: size_of::<[f32; 3]>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &wgpu::vertex_attr_array![0 => Float32x3],
        };
        let plan = wgpu::VertexBufferLayout {
            array_stride: size_of::<Plan>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x3],
        };
        let instance = wgpu::VertexBufferLayout {
            array_stride: size_of::<Instance>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4, 2 => Float32x4],
        };
        Self {
            device: device.clone(),
            attachments: Attachments::new(device, width, height),
            layout,
            pipeline: pipeline("vertex", "fragment", &[]),
            marker: pipeline("mark", "mark_color", &[Some(instance)]),
            object: pipeline("object", "object_color", &[Some(object)]),
            built: ["bridge", "house"]
                .map(|name| pipeline(name, "object_color", &[Some(plan.clone())])),
            uniforms: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Heightmap viewer"),
                size: 12 * 16,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            maps: None,
            marks: Marks {
                path: None,
                points: None,
                dots: None,
                upright: false,
                built: [None, None],
                plans: [None, None],
                objects: None,
                buffer: None,
                count: 0,
            },
        }
    }

    fn mark(&mut self, scene: &Scene) {
        let marks = &self.marks;
        let shape = scene.objects.map(|o| o.0);
        let upright = scene.map.is_none();
        let dots = shape.filter(|_| !upright);
        let stand = upright && shape.is_some();
        if shared(&marks.path, &scene.path)
            && (marks.built.iter().zip(&scene.built)).all(|(a, b)| shared(a, b))
            && marks.objects.is_some()
                == (stand && scene.points.as_ref().is_some_and(|p| !p.is_empty()))
            && shared(&marks.points, &scene.points)
            && (marks.dots, marks.upright) == (dots, upright)
        {
            return;
        }
        let points = scene.points.as_deref().filter(|p| !p.is_empty());
        let mut list = instances(scene.path.as_deref(), points.filter(|_| !stand), dots);
        let plans = [0, 1]
            .map(|i| -> &[Plan] { scene.built[i].as_deref().map_or(&[], |p| p.as_chunks().0) });
        if !upright {
            // Over the dots of the forest. Bridges are wider than the roads.
            const LOOKS: [(f32, [f32; 4]); 2] =
                [(2.2, [0.96, 0.93, 0.86, 1.]), (1.6, [0.62, 0.27, 0.19, 1.])];
            for (plans, (wide, color)) in plans.iter().zip(LOOKS) {
                let line =
                    |[a, b, _]: &Plan| [[a[0], a[1], a[2], wide], [b[0], b[1], b[2], 0.], color];
                list.extend(plans.iter().map(line));
            }
        }
        self.marks = Marks {
            path: scene.path.clone(),
            points: scene.points.clone(),
            dots,
            upright,
            built: scene.built.clone(),
            plans: plans.map(|plans| {
                (upright && !plans.is_empty()).then(|| {
                    let contents = bytemuck::cast_slice(plans);
                    let buffer =
                        self.device
                            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                                label: Some("Bridges or houses"),
                                contents,
                                usage: wgpu::BufferUsages::VERTEX,
                            });
                    (buffer, plans.len() as u32)
                })
            }),
            objects: points.filter(|_| stand).map(|points| {
                self.device
                    .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("Objects"),
                        contents: bytemuck::cast_slice(points),
                        usage: wgpu::BufferUsages::VERTEX,
                    })
            }),
            buffer: (!list.is_empty()).then(|| {
                self.device
                    .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("Points and paths"),
                        contents: bytemuck::cast_slice(&list),
                        usage: wgpu::BufferUsages::VERTEX,
                    })
            }),
            count: list.len() as u32,
        };
    }

    fn update(&mut self, queue: &wgpu::Queue, scene: &Scene) {
        let blank = || {
            Arc::new(Field {
                n: 2,
                data: vec![0.; 4],
            })
        };
        let current = self.maps.as_ref().is_some_and(|m| {
            scene
                .ground
                .as_ref()
                .is_none_or(|g| Arc::ptr_eq(g, &m.ground))
                && shared(&m.water, &scene.water)
                && same(&m.color, &scene.color)
                && shared(&m.bumps, &scene.bumps)
        });
        if current {
            return;
        }
        let gpu = (&self.device, queue);
        let ground = scene
            .ground
            .clone()
            .or_else(|| Some(self.maps.as_ref()?.ground.clone()))
            .unwrap_or_else(blank);
        let mesh = ground.n.min(MESH);
        let kept = self.maps.take().filter(|m| m.mesh == mesh);
        let (indices, counts) = match kept {
            Some(m) => (m.indices, m.counts),
            None => indices(&self.device, mesh as u32),
        };
        let views = [
            heights(gpu, Some(&ground)),
            match &scene.water {
                Some(water) => texture(
                    gpu,
                    ground.n,
                    wgpu::TextureFormat::Rg32Float,
                    bytemuck::cast_slice(&shored(&ground, water)),
                ),
                // Dry everywhere.
                None => texture(
                    gpu,
                    1,
                    wgpu::TextureFormat::Rg32Float,
                    bytemuck::cast_slice(&[-1f32; 2]),
                ),
            },
            colors(gpu, scene.color.as_ref()),
            match &scene.bumps {
                Some(t) => colors(gpu, Some(&Value::Texture(t.clone()))),
                // Straight up.
                None => texture(
                    gpu,
                    1,
                    wgpu::TextureFormat::Rgba8Unorm,
                    &[128, 128, 255, 255],
                ),
            },
        ];
        let mut entries = vec![wgpu::BindGroupEntry {
            binding: 0,
            resource: self.uniforms.as_entire_binding(),
        }];
        entries.extend(
            views
                .iter()
                .zip(1..)
                .map(|(view, binding)| wgpu::BindGroupEntry {
                    binding,
                    resource: wgpu::BindingResource::TextureView(view),
                }),
        );
        let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Heightmap viewer"),
            layout: &self.layout,
            entries: &entries,
        });
        self.maps = Some(Maps {
            ground,
            water: scene.water.clone(),
            color: scene.color.clone(),
            bumps: scene.bumps.clone(),
            mesh,
            indices,
            counts,
            group,
        });
    }
}

fn indices(device: &wgpu::Device, n: u32) -> (wgpu::Buffer, [u32; 2]) {
    let mut list = Vec::with_capacity((6 * (n * n + 4 * n)) as usize);
    for k in (0..n - 1).flat_map(|j| (0..n - 1).map(move |i| j * n + i)) {
        list.extend([k, k + 1, k + n, k + n, k + 1, k + n + 1]);
    }
    let surface = list.len() as u32;
    for k in (0..4).flat_map(|side| (0..n - 1).map(move |t| n * n + (side * n + t) * 2)) {
        list.extend([k, k + 1, k + 2, k + 2, k + 1, k + 3]);
    }
    let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("Heightmap mesh"),
        contents: bytemuck::cast_slice(&list),
        usage: wgpu::BufferUsages::INDEX,
    });
    (buffer, [surface, list.len() as u32])
}

fn draw(resources: &mut Option<Resources>, scene: &Scene, frame: GpuFrame<'_>) {
    let device = &frame.gpu.device;
    let (width, height) = (frame.target.width, frame.target.height);
    if resources.as_ref().is_some_and(|r| r.device != *device) {
        *resources = None;
    }
    let res = resources.get_or_insert_with(|| Resources::new(device, width, height));
    if res.attachments.size != (width, height) {
        res.attachments = Attachments::new(device, width, height);
    }
    res.update(&frame.gpu.queue, scene);
    res.mark(scene);
    let maps = res.maps.as_ref().expect("just updated");

    let (map, palette, relief) = scene.map.unwrap_or_default();
    let (lo, hi) = match &scene.ground {
        Some(ground) if scene.map.is_some() => ground.range(),
        _ => (0., 1.),
    };
    let [right, up, forward] = scene.eye.axes();
    let near = (scene.eye.distance * 0.05).min(0.02);
    let zoom = 1. / (scene.fov * 0.5).tan();
    let with = |v: [f32; 3], w: f32| [v[0], v[1], v[2], w];
    let flag = |on: bool| f32::from(u8::from(on));
    let position: [f32; 3] =
        std::array::from_fn(|i| scene.eye.target[i] - forward[i] * scene.eye.distance);
    let uniforms = [
        with(position, scene.height),
        with(right, zoom * height as f32 / width as f32),
        with(up, zoom),
        with(forward, near),
        with(scene.sun, flag(scene.shadows)),
        [
            maps.ground.n as f32,
            maps.mesh as f32,
            scene.normal_scale,
            scene.gamma,
        ],
        [
            flag(scene.wireframe),
            flag(scene.normals),
            flag(scene.color.is_some()),
            flag(scene.tonemap),
        ],
        [
            map.center.x,
            map.center.y,
            map.zoom,
            width as f32 / height as f32,
        ],
        [lo, hi.max(lo + 1e-6), palette as f32, flag(relief)],
        [
            width as f32,
            height as f32,
            flag(scene.map.is_some()),
            flag(scene.ground.is_some()),
        ],
        scene.light,
        // The map is 2 wide here.
        scene.objects.map_or([0.; 4], |(shape, height)| {
            [shape as f32, height * 2., 0., 0.]
        }),
    ];
    frame
        .gpu
        .queue
        .write_buffer(&res.uniforms, 0, bytemuck::cast_slice(&uniforms));
    let mut pass = frame
        .encoder
        .begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Heightmap viewer"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &res.attachments.color,
                resolve_target: Some(frame.target.view),
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Discard,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &res.attachments.depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.),
                    store: wgpu::StoreOp::Discard,
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        });
    pass.set_pipeline(&res.pipeline);
    pass.set_bind_group(0, &maps.group, &[]);
    pass.set_index_buffer(maps.indices.slice(..), wgpu::IndexFormat::Uint32);
    // The instance number says what is drawn. Two triangles share the corners 0 to 3.
    let quad = |pass: &mut wgpu::RenderPass<'_>, kind: u32| {
        pass.draw(0..3, kind..kind + 1);
        pass.draw(1..4, kind..kind + 1);
    };
    quad(&mut pass, 2);
    if scene.map.is_some() {
        quad(&mut pass, 5);
    } else {
        if scene.ground.is_some() {
            pass.draw_indexed(0..maps.counts[1], 0, 0..1);
            if scene.water.is_some() {
                pass.draw_indexed(0..maps.counts[0], 0, 4..5);
            }
        }
        if scene.plane {
            quad(&mut pass, 3);
        }
    }
    if let (Some(buffer), Some(points)) = (&res.marks.objects, &res.marks.points) {
        pass.set_pipeline(&res.object);
        pass.set_vertex_buffer(0, buffer.slice(..));
        pass.draw(0..OBJECT_CORNERS, 0..points.len() as u32);
    }
    let corners = [BRIDGE_CORNERS, HOUSE_CORNERS];
    for ((plans, pipeline), corners) in res.marks.plans.iter().zip(&res.built).zip(corners) {
        if let Some((buffer, count)) = plans {
            pass.set_pipeline(pipeline);
            pass.set_vertex_buffer(0, buffer.slice(..));
            pass.draw(0..corners, 0..*count);
        }
    }
    if let Some(buffer) = &res.marks.buffer {
        pass.set_pipeline(&res.marker);
        pass.set_vertex_buffer(0, buffer.slice(..));
        pass.draw(0..3, 0..res.marks.count);
        pass.draw(1..4, 0..res.marks.count);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: Point, b: Point) -> bool {
        (a.x - b.x).hypot(a.y - b.y) < 1e-5
    }

    #[test]
    fn the_map_stays_under_the_pointer() {
        let rect = Rect::from_xywh(100., 50., 600., 400.);
        let mut map = Map::default();
        let at = Point::new(250., 130.);
        let before = map.place(rect, at);
        map.zoom_at(rect, at, 3.);
        let after = map.place(rect, at);
        assert!(near(before, after));
        map.pan(rect.height(), Vec2::new(10., 6.));
        let moved = map.place(rect, at + Vec2::new(10., 6.));
        assert!(near(before, moved));
    }

    /// Water goes on into a bank at its level, so the shore is where the two meet.
    #[test]
    fn the_shore_is_between_the_samples() {
        for n in [65, 2 * MESH + 1] {
            let last = (n - 1) as f32;
            let slope = |x: f32| 0.2 + (x - 0.5) * 0.4;
            let ground = Field::generate(n, |x, _| slope(x));
            // Level water that ends a third of a sample past a column of them.
            let level = slope(0.5 + 0.33 / last);
            let water = Field::generate(n, |x, _| (level - slope(x)).max(0.));
            let depth = shored(&ground, &water);
            let row = n / 2 * n;
            for x in n / 2 - 4..=n / 2 + 1 + n.div_ceil(MESH) {
                let k = row + x;
                let surface = ground.data[k] + depth[k][0];
                assert!((surface - level).abs() < 1e-3 + 1e-5, "{n} {x}: {surface}");
            }
            assert!(depth[row + n / 2][1] > 0. && depth[row + n / 2 + 1][1] < 0.);
        }
        // It does not spread where the ground falls away beside it.
        let ground = Field::generate(33, |x, _| 1. - x);
        let water = Field::generate(33, |x, _| if x < 0.5 { 0.01 } else { 0. });
        let depth = shored(&ground, &water);
        assert!((0..33 * 33).all(|k| (depth[k][1] > 0.) == (water.data[k] > 0.)));
    }

    /// Zooming goes to what is under the pointer and stays above the ground.
    #[test]
    fn zoom_goes_to_the_pointer() {
        let rect = Rect::from_xywh(0., 0., 800., 500.);
        let field = Field::generate(65, |x, y| 0.3 * (x * 9.).sin().abs() + 0.2 * y);
        let at = Point::new(520., 300.);
        let mut eye = Eye::default();
        let under = |eye: Eye| {
            eye.ground(rect, at, 0.8, 0.4, &field)
                .expect("ground there")
        };
        let before = under(eye);
        for _ in 0..12 {
            eye.zoom(1., Some(under(eye)));
        }
        let after = under(eye);
        let apart: f32 = (0..3).map(|i| (before[i] - after[i]).abs()).sum();
        assert!(apart < 0.02, "{before:?} {after:?}");
        assert!(eye.distance < 0.7);
        // The sky has no ground.
        let sky = Point::new(400., -4000.);
        assert!(eye.ground(rect, sky, 0.8, 0.4, &field).is_none());
    }

    #[test]
    fn paths_become_short_pieces() {
        let line = Line {
            points: vec![[0., 0., 0.], [0.5, 0., 1.], [0.5, 0.5, 0.]],
            closed: false,
        };
        let marks = instances(Some(&line), Some(&vec![[0.1, 0.1, 0.]]), None);
        assert_eq!(marks.len(), 48 * 2 + 3 + 1);
        assert_eq!(marks[0][0][..2], [0., 0.]);
        assert!(marks[..96].iter().all(|m| m[2] == marks[0][2]));
    }
}
