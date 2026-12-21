//! The 3D viewer: a perspective camera over the heightmap, drawn on the GPU.
use super::document::Document;
use super::field::{Field, Value};
use crate::relief::gpu::{Attachments, DEPTH, SAMPLES};
use astra::reactive::{Signal, signal};
use astra::render::{
    GpuFrame,
    wgpu::{self, util::DeviceExt},
};
use astra::ui::{Element, Event, EventCx, Propagation};
use astra::viewport::Viewport;
use astra::{CursorIcon, Key, NamedKey, Point, PointerButton, ScrollDelta};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Eye {
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
    pub target: [f32; 3],
}
impl Default for Eye {
    /// About where the reference capture looks from.
    fn default() -> Self {
        Self {
            yaw: 0.16,
            pitch: 0.72,
            distance: 3.3,
            target: [0., 0.12, 0.],
        }
    }
}
impl Eye {
    /// Right, up and forward.
    fn axes(self) -> [[f32; 3]; 3] {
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
    fn zoom(&mut self, steps: f32) {
        self.distance = (self.distance * 0.88f32.powf(steps)).clamp(0.4, 20.);
    }
    fn pan(&mut self, dx: f32, dy: f32) {
        let [right, up, _] = self.axes();
        for i in 0..3 {
            self.target[i] += (up[i] * dy - right[i] * dx) * self.distance;
        }
    }
}

/// Everything the "Render settings" panel edits.
#[derive(Clone, Copy)]
pub struct Options {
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
}
impl Options {
    pub fn new() -> Self {
        Self {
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
            azimuth: signal(215.),
            zenith: signal(42.),
            shadows: signal(true),
        }
    }
}

struct Scene {
    ground: Option<Arc<Field>>,
    water: Option<Arc<Field>>,
    color: Option<Value>,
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
}
fn same(a: &Option<Value>, b: &Option<Value>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(Value::Height(a)), Some(Value::Height(b))) => Arc::ptr_eq(a, b),
        (Some(Value::Texture(a)), Some(Value::Texture(b))) => Arc::ptr_eq(a, b),
        _ => false,
    }
}
fn same_field(a: &Option<Arc<Field>>, b: &Option<Arc<Field>>) -> bool {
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
                (s.eye, s.height, s.fov, s.sun),
                (s.shadows, s.wireframe, s.normals, s.tonemap, s.plane),
                (s.gamma, s.normal_scale),
            )
        };
        looks(self) == looks(o)
            && same_field(&self.ground, &o.ground)
            && same_field(&self.water, &o.water)
            && same(&self.color, &o.color)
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
        "3D viewer",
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
                eye: o.eye.get(),
                height: o.height.get() as f32 * 0.45,
                fov: (o.fov.get() as f32).to_radians(),
                sun: [sa * ce, se, ca * ce],
                shadows: o.shadows.get(),
                wireframe: o.wireframe.get(),
                normals: o.normals.get(),
                tonemap: o.tonemap.get(),
                plane: o.plane.get(),
                gamma: o.gamma.get() as f32,
                normal_scale: o.normal_scale.get() as f32,
            }
        },
        move |scene, frame| draw(&mut resources, scene, frame),
    )
    .on_event(move |cx, event| navigation.input(options, cx, event));
    Element::new(view)
}

#[derive(Default)]
struct Navigation {
    drag: Option<(PointerButton, Point)>,
    last: Option<std::time::Duration>,
}
impl Navigation {
    fn input(&mut self, options: Options, cx: &mut EventCx<'_>, event: &Event) -> Propagation {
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
            Event::Scroll { delta, .. } => {
                let steps = match *delta {
                    ScrollDelta::Lines { y, .. } => y,
                    ScrollDelta::Pixels { y, .. } => y / 48.,
                };
                eye.update(|e| e.zoom(steps));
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
}

/// The largest number of mesh vertices along a side; finer detail is in the shading.
const MESH: usize = 512;

struct Maps {
    ground: Arc<Field>,
    water: Option<Arc<Field>>,
    color: Option<Value>,
    mesh: usize,
    indices: wgpu::Buffer,
    /// Of the surface, and of the surface with its walls.
    counts: [u32; 2],
    group: wgpu::BindGroup,
}
struct Resources {
    device: wgpu::Device,
    attachments: Attachments,
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::RenderPipeline,
    uniforms: wgpu::Buffer,
    maps: Option<Maps>,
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
        Some(Value::Texture(t)) => (
            t.0,
            t.1.iter()
                .flat_map(|&[r, g, b]| [byte(r), byte(g), byte(b), 255])
                .collect(),
        ),
        Some(Value::Height(f)) => {
            let (lo, hi) = f.range();
            let span = (hi - lo).max(1e-6);
            let grey = f.data.iter().flat_map(|v| {
                let v = byte((v - lo) / span * 0.86);
                [v, v, v, 255]
            });
            (f.n, grey.collect())
        }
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
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Heightmap viewer"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Heightmap viewer"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vertex"),
                compilation_options: Default::default(),
                buffers: &[],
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
                entry_point: Some("fragment"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: GpuFrame::FORMAT,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        Self {
            device: device.clone(),
            attachments: Attachments::new(device, width, height),
            layout,
            pipeline,
            uniforms: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Heightmap viewer"),
                size: 7 * 16,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            maps: None,
        }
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
                && same_field(&m.water, &scene.water)
                && same(&m.color, &scene.color)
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
            heights(gpu, scene.water.as_deref()),
            colors(gpu, scene.color.as_ref()),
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
    let maps = res.maps.as_ref().expect("just updated");

    let [right, up, forward] = scene.eye.axes();
    let near = 0.02;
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
