//! Heightmaps and what nodes do to them. Everything here is Astra's own, written to give
//! the replica something real to show; it does not reproduce Hesiod's algorithms.
use std::sync::Arc;

/// A square heightmap.
#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    pub n: usize,
    pub data: Vec<f32>,
}

/// What a node's output carries.
#[derive(Clone, Debug)]
pub enum Value {
    Height(Arc<Field>),
    /// Colours of a square picture.
    Texture(Arc<(usize, Vec<[f32; 3]>)>),
}
impl Value {
    pub fn height(&self) -> Option<&Arc<Field>> {
        match self {
            Value::Height(field) => Some(field),
            Value::Texture(_) => None,
        }
    }
}

impl Field {
    /// Samples `f` over the unit square, on every core.
    pub fn generate(n: usize, f: impl Fn(f32, f32) -> f32 + Sync) -> Self {
        let mut data = vec![0.; n * n];
        let threads = std::thread::available_parallelism().map_or(4, usize::from);
        let rows = n.div_ceil(threads);
        let step = 1. / (n - 1).max(1) as f32;
        std::thread::scope(|scope| {
            for (band, chunk) in data.chunks_mut(rows * n).enumerate() {
                let f = &f;
                scope.spawn(move || {
                    for (i, v) in chunk.iter_mut().enumerate() {
                        let (x, y) = (i % n, i / n + band * rows);
                        *v = f(x as f32 * step, y as f32 * step);
                    }
                });
            }
        });
        Self { n, data }
    }
    pub fn map(&self, f: impl Fn(f32) -> f32) -> Self {
        Self {
            n: self.n,
            data: self.data.iter().map(|&v| f(v)).collect(),
        }
    }
    pub fn zip(&self, other: &Self, f: impl Fn(f32, f32) -> f32) -> Self {
        let same = other.n == self.n;
        let step = 1. / (self.n - 1).max(1) as f32;
        Self {
            n: self.n,
            data: self
                .data
                .iter()
                .enumerate()
                .map(|(i, &v)| {
                    let w = if same {
                        other.data[i]
                    } else {
                        other.at((i % self.n) as f32 * step, (i / self.n) as f32 * step)
                    };
                    f(v, w)
                })
                .collect(),
        }
    }
    /// The height at a point of the unit square, blended between samples.
    pub fn at(&self, x: f32, y: f32) -> f32 {
        let last = (self.n - 1) as f32;
        let (x, y) = (x.clamp(0., 1.) * last, y.clamp(0., 1.) * last);
        let (i, j) = (x as usize, y as usize);
        let (i1, j1) = ((i + 1).min(self.n - 1), (j + 1).min(self.n - 1));
        let (u, v) = (x - i as f32, y - j as f32);
        let g = |i: usize, j: usize| self.data[j * self.n + i];
        (g(i, j) * (1. - u) + g(i1, j) * u) * (1. - v) + (g(i, j1) * (1. - u) + g(i1, j1) * u) * v
    }
    /// The same heights at another resolution.
    pub fn resized(&self, n: usize) -> Self {
        Self::generate(n, |x, y| self.at(x, y))
    }
    /// A 16-bit greyscale PNG, stretched to the full range.
    pub fn write_png(&self, path: &std::path::Path) -> Result<(), String> {
        let file = std::fs::File::create(path).map_err(|e| e.to_string())?;
        let mut encoder =
            png::Encoder::new(std::io::BufWriter::new(file), self.n as u32, self.n as u32);
        encoder.set_color(png::ColorType::Grayscale);
        encoder.set_depth(png::BitDepth::Sixteen);
        let data: Vec<u8> = self
            .clone()
            .normalized()
            .data
            .iter()
            .flat_map(|v| ((v.clamp(0., 1.) * 65535.) as u16).to_be_bytes())
            .collect();
        encoder
            .write_header()
            .and_then(|mut w| w.write_image_data(&data))
            .map_err(|e| e.to_string())
    }
    pub fn range(&self) -> (f32, f32) {
        self.data
            .iter()
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), &v| {
                (lo.min(v), hi.max(v))
            })
    }
    /// Stretched to `0..=1`; a flat field keeps its height.
    pub fn normalized(self) -> Self {
        let (lo, hi) = self.range();
        if hi - lo < 1e-6 {
            return self;
        }
        self.map(|v| (v - lo) / (hi - lo))
    }
    pub fn slope(&self) -> Self {
        let n = self.n;
        let g = |x: usize, y: usize| self.data[y * n + x];
        let mut out = vec![0.; n * n];
        for y in 0..n {
            for x in 0..n {
                let dx = g((x + 1).min(n - 1), y) - g(x.saturating_sub(1), y);
                let dy = g(x, (y + 1).min(n - 1)) - g(x, y.saturating_sub(1));
                out[y * n + x] = dx.hypot(dy) * n as f32 * 0.5;
            }
        }
        Self { n, data: out }
    }
    /// Two passes of a box filter with a radius relative to the field's width.
    pub fn blurred(&self, radius: f32) -> Self {
        let r = (radius * self.n as f32).round() as usize;
        if r == 0 {
            return self.clone();
        }
        let n = self.n;
        let mut data = self.data.clone();
        let mut line = vec![0f32; n];
        for _ in 0..2 {
            for (stride, start) in [(1, n), (n, 1)] {
                for k in 0..n {
                    for (i, v) in line.iter_mut().enumerate() {
                        *v = data[k * start + i * stride];
                    }
                    let at = |i: isize| line[i.clamp(0, n as isize - 1) as usize];
                    let r = r as isize;
                    let mut sum: f32 = (-r..=r).map(at).sum();
                    for i in 0..n {
                        data[k * start + i * stride] = sum / (2 * r + 1) as f32;
                        sum += at(i as isize + r + 1) - at(i as isize - r);
                    }
                }
            }
        }
        Self { n, data }
    }
}

fn hash(x: i32, y: i32, seed: u32) -> u32 {
    let mut h = (x as u32)
        .wrapping_mul(0x9E37_79B1)
        .wrapping_add((y as u32).wrapping_mul(0x85EB_CA77))
        .wrapping_add(seed.wrapping_mul(0xC2B2_AE3D));
    h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
    h = (h ^ (h >> 12)).wrapping_mul(0x297A_2D39);
    h ^ (h >> 15)
}
fn unit(h: u32) -> f32 {
    (h >> 8) as f32 / (1u32 << 24) as f32
}

/// Gradient noise in about `-1..=1`.
pub fn noise(x: f32, y: f32, seed: u32) -> f32 {
    let (i, j) = (x.floor(), y.floor());
    let (u, v) = (x - i, y - j);
    let corner = |di: i32, dj: i32| {
        let angle = unit(hash(i as i32 + di, j as i32 + dj, seed)) * std::f32::consts::TAU;
        angle.cos() * (u - di as f32) + angle.sin() * (v - dj as f32)
    };
    let fade = |t: f32| t * t * t * (t * (t * 6. - 15.) + 10.);
    let (a, b) = (fade(u), fade(v));
    let top = corner(0, 0) * (1. - a) + corner(1, 0) * a;
    let bottom = corner(0, 1) * (1. - a) + corner(1, 1) * a;
    (top * (1. - b) + bottom * b) * 1.5
}
/// Distances to the nearest two of one random point per cell.
fn cells(x: f32, y: f32, seed: u32) -> (f32, f32) {
    let (i, j) = (x.floor() as i32, y.floor() as i32);
    let (mut a, mut b) = (9f32, 9f32);
    for dj in -1..=1 {
        for di in -1..=1 {
            let h = hash(i + di, j + dj, seed);
            let px = (i + di) as f32 + unit(h);
            let py = (j + dj) as f32 + unit(h.wrapping_mul(0x9E37_79B1));
            let d = (px - x).hypot(py - y);
            if d < a {
                (a, b) = (d, a);
            } else {
                b = b.min(d);
            }
        }
    }
    (a, b)
}

#[derive(Clone, Copy, PartialEq)]
pub enum Shape {
    Smooth,
    Ridged,
    Billow,
    Cells,
    Edges,
}
#[derive(Clone, Copy)]
pub struct Fractal {
    pub shape: Shape,
    pub frequency: f32,
    pub octaves: u32,
    pub persistence: f32,
    pub lacunarity: f32,
    pub seed: u32,
    /// How much rough detail keeps to high ground, from 0 to 1.
    pub weight: f32,
}
impl Fractal {
    pub fn sample(&self, x: f32, y: f32) -> f32 {
        let (mut f, mut amp, mut sum, mut total) = (self.frequency, 1., 0., 0.);
        for octave in 0..self.octaves {
            let seed = self.seed.wrapping_add(octave.wrapping_mul(131));
            let (px, py) = (x * f + octave as f32 * 5.3, y * f + octave as f32 * 9.7);
            let v = match self.shape {
                Shape::Smooth => noise(px, py, seed) * 0.5 + 0.5,
                Shape::Ridged => (1. - noise(px, py, seed).abs() * 1.6).max(0.).powi(2),
                Shape::Billow => (noise(px, py, seed).abs() * 1.6).min(1.),
                Shape::Cells => cells(px, py, seed).0.min(1.),
                Shape::Edges => {
                    let (a, b) = cells(px, py, seed);
                    1. - (b - a).min(1.)
                }
            };
            sum += v * amp;
            total += amp;
            amp *= self.persistence * (1. - self.weight + self.weight * v);
            f *= self.lacunarity;
        }
        sum / total
    }
}

pub struct Erosion {
    /// Drops per two cells.
    pub density: f32,
    pub seed: u32,
    pub capacity: f32,
    pub erosion: f32,
    pub deposition: f32,
    pub inertia: f32,
    pub drag: f32,
    pub evaporation: f32,
    pub deposit_only: bool,
    /// Extra pull along a direction, in radians.
    pub bias: Option<f32>,
}
impl Erosion {
    /// Follows drops of water downhill, carrying soil. Returns the new heights, how much
    /// was removed and how much was laid down.
    pub fn run(&self, input: &Field) -> [Field; 3] {
        let n = input.n;
        let mut h = input.data.clone();
        let mut removed = vec![0f32; n * n];
        let mut laid = vec![0f32; n * n];
        let drops = (self.density.max(0.) * (n * n / 2) as f32) as u32;
        let steps = 40 + n / 12;
        // Slopes are per width of the field, so results look alike at every size.
        let width = n as f32;
        let blend = |h: &[f32], x: f32, y: f32| {
            let (i, j) = (x as usize, y as usize);
            let (u, v) = (x - i as f32, y - j as f32);
            let k = j * n + i;
            let (a, b, c, d) = (h[k], h[k + 1], h[k + n], h[k + n + 1]);
            let height = (a * (1. - u) + b * u) * (1. - v) + (c * (1. - u) + d * u) * v;
            let gx = (b - a) * (1. - v) + (d - c) * v;
            let gy = (c - a) * (1. - u) + (d - b) * u;
            (height, gx, gy)
        };
        let inside = |v: f32| v >= 1. && v < width - 2.;
        for drop in 0..drops {
            let r = hash(drop as i32, 7, self.seed);
            let mut x = 1. + unit(r) * (width - 3.);
            let mut y = 1. + unit(hash(drop as i32, 11, self.seed)) * (width - 3.);
            let (mut dx, mut dy, mut speed, mut water, mut soil) = (0f32, 0f32, 1f32, 1f32, 0f32);
            let (mut height, mut gx, mut gy) = blend(&h, x, y);
            for _ in 0..steps {
                if let Some(angle) = self.bias {
                    let pull = 0.35 * gx.hypot(gy);
                    gx -= angle.cos() * pull;
                    gy -= angle.sin() * pull;
                }
                dx = dx * self.inertia - gx * width * (1. - self.inertia);
                dy = dy * self.inertia - gy * width * (1. - self.inertia);
                let length = dx.hypot(dy);
                if length < 1e-6 {
                    break;
                }
                (dx, dy) = (dx / length, dy / length);
                let cell = y as usize * n + x as usize;
                let (u, v) = (x.fract(), y.fract());
                (x, y) = (x + dx, y + dy);
                if !inside(x) || !inside(y) {
                    break;
                }
                let (next, next_gx, next_gy) = blend(&h, x, y);
                let fall = next - height;
                let slope = (-fall * width).max(0.02);
                let hold = slope * speed * water * self.capacity / (width * 2.2);
                if fall > 0. || soil > hold {
                    let amount = if fall > 0. {
                        soil.min(fall)
                    } else {
                        (soil - hold) * self.deposition
                    };
                    soil -= amount;
                    for (k, w) in [
                        (cell, (1. - u) * (1. - v)),
                        (cell + 1, u * (1. - v)),
                        (cell + n, (1. - u) * v),
                        (cell + n + 1, u * v),
                    ] {
                        h[k] += amount * w;
                        laid[k] += amount * w;
                    }
                } else if !self.deposit_only {
                    let amount = ((hold - soil) * self.erosion * 4.).min(-fall);
                    soil += amount;
                    // A soft brush: a single cell would dig a pit.
                    for (row, across) in [(cell - n, 0.25), (cell, 0.5), (cell + n, 0.25)] {
                        for (k, w) in [(row - 1, 0.25), (row, 0.5), (row + 1, 0.25)] {
                            h[k] -= amount * w * across;
                            removed[k] += amount * w * across;
                        }
                    }
                }
                speed =
                    (speed * speed - fall * width * 0.05).clamp(0.05, 9.).sqrt() * (1. - self.drag);
                water *= 1. - self.evaporation;
                (height, gx, gy) = (next, next_gx, next_gy);
            }
        }
        let field = |data| Field { n, data };
        [field(h), field(removed), field(laid)]
    }
}

/// How much water passes each cell if rain falls everywhere, as `0..=1` on a log scale.
pub fn flow(field: &Field) -> Field {
    let n = field.n;
    let mut order: Vec<u32> = (0..(n * n) as u32).collect();
    order.sort_unstable_by(|&a, &b| field.data[b as usize].total_cmp(&field.data[a as usize]));
    let mut area = vec![1f32; n * n];
    for &k in &order {
        let k = k as usize;
        let (x, y) = (k % n, k / n);
        let mut best = (0f32, k);
        for (dx, dy) in [
            (-1i32, -1i32),
            (0, -1),
            (1, -1),
            (-1, 0),
            (1, 0),
            (-1, 1),
            (0, 1),
            (1, 1),
        ] {
            let (i, j) = (x as i32 + dx, y as i32 + dy);
            if i < 0 || j < 0 || i >= n as i32 || j >= n as i32 {
                continue;
            }
            let m = j as usize * n + i as usize;
            let fall = (field.data[k] - field.data[m]) / (dx as f32).hypot(dy as f32);
            if fall > best.0 {
                best = (fall, m);
            }
        }
        if best.1 != k {
            area[best.1] += area[k];
        }
    }
    let top = ((n * n) as f32).ln();
    Field {
        n,
        data: area.into_iter().map(|a| a.ln() / top).collect(),
    }
}

/// Lets slopes steeper than `talus` slide.
pub fn relax(field: &Field, talus: f32, passes: usize) -> Field {
    let n = field.n;
    let limit = talus / n as f32;
    let mut h = field.data.clone();
    for _ in 0..passes {
        let old = h.clone();
        for y in 1..n - 1 {
            for x in 1..n - 1 {
                let k = y * n + x;
                for m in [k - 1, k + 1, k - n, k + n] {
                    let d = old[k] - old[m];
                    if d > limit {
                        let slide = (d - limit) * 0.2;
                        h[k] -= slide;
                        h[m] += slide;
                    }
                }
            }
        }
    }
    Field { n, data: h }
}
