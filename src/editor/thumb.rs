//! Pictures of projects for the welcome window: the terrain in perspective, computed small
//! and drawn on a thread, ray by ray.
use super::document::Document;
use super::eval::{self, Job};
use super::field::{Field, Picture, Value, parallel};
use super::library::specs;
use super::viewer::Eye;
use astra::Color;
use astra::render::GpuLayer;
use std::collections::HashMap;
use std::sync::{Arc, mpsc};

/// What to draw: a graph, and the ports that are the ground, the water and the colours.
pub struct Subject {
    job: Job,
    node: u64,
    /// Whether it is an input, and its number.
    ports: [Option<(bool, usize)>; 3],
    sand: bool,
    relief: f32,
}
impl Subject {
    /// What the viewport would show of this document.
    pub fn new(document: Document) -> Option<Self> {
        let port = |layer: usize| {
            let chosen = document.layers[layer].get_untracked();
            let ports = astra::reactive::untrack(|| document.ports(layer));
            ports.get(chosen).map(|p| (p.0, p.1))
        };
        let mut job = astra::reactive::untrack(|| document.job());
        job.resolution = SIDE;
        let sand = (job.steps.iter()).any(|s| specs()[s.spec].name.contains("Dune"));
        Some(Self {
            sand,
            // A little more than in the viewport, as the pictures are small.
            relief: job.world.relief() * 2.2,
            job,
            node: document.shown.get_untracked()?,
            ports: [port(1), port(5), port(0)],
        })
    }
}
/// Samples of the heightmap behind a picture.
const SIDE: usize = 256;
/// Size of a picture in pixels, twice that of a card.
const SIZE: (usize, usize) = (492, 248);

/// Pictures by the place of their subject, as they get ready.
pub type Pictures = mpsc::Receiver<(usize, GpuLayer)>;

/// Draws all of them, one after the other. It stops when nobody waits any more.
pub fn draw(subjects: Vec<(usize, Subject)>) -> Pictures {
    let (out, pictures) = mpsc::channel();
    std::thread::spawn(move || {
        for (place, subject) in subjects {
            if let Some(scene) = Scene::new(&subject)
                && out.send((place, scene.picture())).is_err()
            {
                return;
            }
        }
    });
    pictures
}

struct Scene {
    ground: Arc<Field>,
    water: Option<Arc<Field>>,
    color: Option<Arc<Picture>>,
    /// Without colours of its own, the ground is a desert.
    sand: bool,
    /// Height of the highest ground.
    relief: f32,
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn unit(a: [f32; 3]) -> [f32; 3] {
    let length = dot(a, a).sqrt().max(1e-6);
    a.map(|v| v / length)
}
fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t.clamp(0., 1.))
}

impl Scene {
    fn new(subject: &Subject) -> Option<Self> {
        let results = eval::once(&subject.job);
        let made = results.get(&subject.node)?;
        let port = |i: usize| {
            let (input, port) = subject.ports[i]?;
            let side = if input { &made.inputs } else { &made.outputs };
            side.get(port)?.clone()
        };
        Some(Self {
            sand: subject.sand,
            relief: subject.relief,
            ground: port(0)?.height()?.clone(),
            water: port(1).and_then(|v| v.height().cloned()),
            color: match port(2) {
                Some(Value::Texture(t)) => Some(t),
                _ => None,
            },
        })
    }
    /// Height of the ground, and of what covers it, at a point of the ground plane.
    fn heights(&self, x: f32, z: f32) -> (f32, f32) {
        let (u, v) = (x * 0.5 + 0.5, z * 0.5 + 0.5);
        let ground = self.ground.at(u, v) * self.relief;
        let depth = self
            .water
            .as_ref()
            .map_or(0., |w| w.at(u, v).max(0.) * self.relief);
        (ground, depth)
    }
    fn picture(&self) -> GpuLayer {
        let pixels: Vec<Color> = (self.pixels().iter())
            .map(|c| Color::rgba(c[0], c[1], c[2], 1.))
            .collect();
        GpuLayer::from_pixels(SIZE.0 as u32, SIZE.1 as u32, &pixels)
    }
    fn pixels(&self) -> Vec<[f32; 3]> {
        let eye = Eye {
            yaw: 0.5,
            pitch: 0.55,
            distance: 3.05,
            target: [0., 0.08, 0.],
        };
        let [right, up, forward] = eye.axes();
        let from: [f32; 3] = std::array::from_fn(|i| eye.target[i] - forward[i] * eye.distance);
        let (width, height) = SIZE;
        let zoom = 0.29;
        let mut square = parallel(width, |i, j| {
            if j >= height {
                return [0.; 3];
            }
            // Four rays for every pixel.
            let mut sum = [0.; 3];
            for (a, b) in [(0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)] {
                let x = ((i as f32 + a) - width as f32 / 2.) / (height as f32 / 2.) * zoom;
                let y = -((j as f32 + b) / (height as f32 / 2.) - 1.) * zoom;
                let ray: [f32; 3] = std::array::from_fn(|k| forward[k] + right[k] * x + up[k] * y);
                let color = self.color(from, unit(ray), j as f32 / height as f32);
                sum = std::array::from_fn(|k| sum[k] + color[k] / 4.);
            }
            sum
        });
        square.truncate(width * height);
        square
    }
    /// What a ray hits.
    fn color(&self, from: [f32; 3], ray: [f32; 3], down: f32) -> [f32; 3] {
        let sky = [0.21 + 0.09 * down; 3];
        // The part of the ray inside the box around the terrain.
        let (mut near, mut far) = (0_f32, f32::MAX);
        for (k, (low, high)) in [(-1., 1.), (-0.03, self.relief * 1.6), (-1., 1.)]
            .into_iter()
            .enumerate()
        {
            let (a, b) = ((low - from[k]) / ray[k], (high - from[k]) / ray[k]);
            near = near.max(a.min(b));
            far = far.min(a.max(b));
        }
        if near >= far {
            return sky;
        }
        let at = |t: f32| -> [f32; 3] { std::array::from_fn(|k| from[k] + ray[k] * t) };
        let above = |t: f32| {
            let p = at(t);
            let (ground, depth) = self.heights(p[0], p[2]);
            p[1] - ground - depth
        };
        let mut t = near + 1e-4;
        if above(t) < 0. {
            // The cut side.
            return [0.105; 3];
        }
        let step = 0.008;
        loop {
            let next = t + step;
            if next > far {
                return sky;
            }
            if above(next) < 0. {
                break;
            }
            t = next;
        }
        let (mut low, mut high) = (t, t + step);
        for _ in 0..6 {
            let middle = (low + high) / 2.;
            if above(middle) < 0. {
                high = middle;
            } else {
                low = middle;
            }
        }
        self.surface(at(low))
    }
    fn surface(&self, p: [f32; 3]) -> [f32; 3] {
        const E: f32 = 1.6 / SIDE as f32;
        let (x, z) = (p[0], p[2]);
        let slope =
            |dx: f32, dz: f32| self.heights(x - dx, z - dz).0 - self.heights(x + dx, z + dz).0;
        let normal = unit([slope(E, 0.), 2. * E, slope(0., E)]);
        let sun = unit([-0.62, 0.62, 0.35]);
        let (ground, depth) = self.heights(x, z);
        let mut light = dot(normal, sun).max(0.);
        for i in 1..24 {
            let far = i as f32 * 0.03;
            if ground + depth + sun[1] * far < self.heights(x + sun[0] * far, z + sun[2] * far).0 {
                light *= 0.35;
                break;
            }
        }
        let height = ground / self.relief;
        let base = match &self.color {
            Some(texture) => {
                let c = texture.at(x * 0.5 + 0.5, z * 0.5 + 0.5);
                [c[0], c[1], c[2]]
            }
            None if self.sand => mix([0.62, 0.40, 0.22], [0.92, 0.72, 0.47], height * 1.3),
            // Grass, rock and snow, by height and slope.
            None => {
                let rock = mix([0.52, 0.47, 0.41], [0.72, 0.68, 0.62], height);
                let grass = mix([0.36, 0.43, 0.28], [0.55, 0.52, 0.38], height * 1.4);
                let steep = (1. - normal[1]) * 4. - 0.5;
                let snow = (height - 0.78) * 8. - steep.max(0.);
                mix(mix(grass, rock, steep), [0.95, 0.96, 0.98], snow)
            }
        };
        let lit = base.map(|c| c * (0.22 + 1.0 * light));
        if depth < 0.0015 {
            return lit;
        }
        let water = mix([0.26, 0.52, 0.58], [0.06, 0.25, 0.38], depth * 9.);
        mix(lit, water, 0.55 + depth * 8.)
    }
}

/// Subjects of examples and files, prepared on a document nobody sees.
pub fn subjects(files: &[std::path::PathBuf]) -> Vec<(usize, Subject)> {
    let hidden = Document::new();
    let mut out = Vec::new();
    for (i, example) in super::document::EXAMPLES.iter().enumerate() {
        hidden.load(example);
        out.extend(Subject::new(hidden).map(|s| (i, s)));
    }
    let first = super::document::EXAMPLES.len();
    for (i, file) in files.iter().enumerate() {
        let read = std::fs::read_to_string(file).ok();
        if read.is_some_and(|text| hidden.read_text(&text).is_ok()) {
            out.extend(Subject::new(hidden).map(|s| (first + i, s)));
        }
    }
    hidden.discard();
    out
}

/// Pictures that are ready.
pub type Gallery = HashMap<usize, GpuLayer>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_example_has_a_picture() {
        let subjects = subjects(&[]);
        assert_eq!(subjects.len(), super::super::document::EXAMPLES.len());
        for (i, subject) in &subjects {
            assert!(Scene::new(subject).is_some(), "example {i}");
        }
    }

    /// Writes the pictures of the examples, three in a row, to the file `ASTRA_SHEET` names.
    #[test]
    #[ignore = "makes a picture to look at"]
    fn sheet() {
        let path = std::env::var("ASTRA_SHEET").expect("a file name");
        let (width, height) = SIZE;
        let mut image = vec![0u8; width * 3 * height * 3 * 3];
        for (i, subject) in subjects(&[]) {
            let pixels = Scene::new(&subject).expect("a terrain").pixels();
            for (k, c) in pixels.iter().enumerate() {
                let x = i % 3 * width + k % width;
                let y = i / 3 * height + k / width;
                let at = (y * width * 3 + x) * 3;
                for (to, v) in image[at..at + 3].iter_mut().zip(c) {
                    *to = (v.clamp(0., 1.) * 255.) as u8;
                }
            }
        }
        let file = std::fs::File::create(path).unwrap();
        let mut png = png::Encoder::new(file, (width * 3) as u32, (height * 3) as u32);
        png.set_color(png::ColorType::Rgb);
        let mut writer = png.write_header().unwrap();
        writer.write_image_data(&image).unwrap();
    }
}
