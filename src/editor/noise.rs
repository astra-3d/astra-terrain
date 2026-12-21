//! Coherent noise: the base patterns and the ways of layering them.
use super::field::{ramp, smooth};
use std::f32::consts::TAU;

pub fn hash(x: i32, y: i32, seed: u32) -> u32 {
    let mut h = (x as u32)
        .wrapping_mul(0x9E37_79B1)
        .wrapping_add((y as u32).wrapping_mul(0x85EB_CA77))
        .wrapping_add(seed.wrapping_mul(0xC2B2_AE3D));
    h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
    h = (h ^ (h >> 12)).wrapping_mul(0x297A_2D39);
    h ^ (h >> 15)
}
/// `0..1` from a hash.
pub fn unit(h: u32) -> f32 {
    (h >> 8) as f32 / (1u32 << 24) as f32
}
/// Random numbers of a lattice point.
pub fn random<const N: usize>(x: i32, y: i32, seed: u32) -> [f32; N] {
    let mut h = hash(x, y, seed);
    std::array::from_fn(|_| {
        let v = unit(h);
        h = hash(h as i32, 17, seed ^ 0x5bd1);
        v
    })
}

/// Gradient noise in about `-1..=1`.
pub fn noise(x: f32, y: f32, seed: u32) -> f32 {
    let (i, j) = (x.floor(), y.floor());
    let (u, v) = (x - i, y - j);
    let corner = |di: i32, dj: i32| {
        let angle = unit(hash(i as i32 + di, j as i32 + dj, seed)) * TAU;
        angle.cos() * (u - di as f32) + angle.sin() * (v - dj as f32)
    };
    let fade = |t: f32| t * t * t * (t * (t * 6. - 15.) + 10.);
    let (a, b) = (fade(u), fade(v));
    let top = corner(0, 0) * (1. - a) + corner(1, 0) * a;
    let bottom = corner(0, 1) * (1. - a) + corner(1, 1) * a;
    (top * (1. - b) + bottom * b) * 1.5
}
/// Gradient noise on triangles: `reach` is the squared radius of each corner's influence.
fn triangles(x: f32, y: f32, seed: u32, reach: f32) -> f32 {
    const SKEW: f32 = 0.366_025_4;
    const BACK: f32 = 0.211_324_87;
    let s = (x + y) * SKEW;
    let (i, j) = ((x + s).floor(), (y + s).floor());
    let mut sum = 0.;
    for dj in -1..=2 {
        for di in -1..=2 {
            let (a, b) = (i + di as f32, j + dj as f32);
            let t = (a + b) * BACK;
            let (u, v) = (x - (a - t), y - (b - t));
            let w = reach - u * u - v * v;
            if w > 0. {
                let angle = unit(hash(a as i32, b as i32, seed)) * TAU;
                sum += w.powi(4) * (angle.cos() * u + angle.sin() * v);
            }
        }
    }
    sum * if reach < 0.55 { 85. } else { 26. }
}
/// Distances to the nearest two of one random point per cell, and the nearest's number.
/// `jitter` moves the points away from the middle of their cells.
pub fn cells(x: f32, y: f32, seed: u32, jitter: (f32, f32)) -> (f32, f32, f32) {
    let (i, j) = (x.floor() as i32, y.floor() as i32);
    let (mut a, mut b, mut value) = (9f32, 9f32, 0.);
    for dj in -1..=1 {
        for di in -1..=1 {
            let [u, v, w] = random(i + di, j + dj, seed);
            let px = (i + di) as f32 + 0.5 + (u - 0.5) * jitter.0;
            let py = (j + dj) as f32 + 0.5 + (v - 0.5) * jitter.1;
            let d = (px - x).hypot(py - y);
            if d < a {
                (a, b, value) = (d, a, w);
            } else {
                b = b.min(d);
            }
        }
    }
    (a, b, value)
}
fn lattice(x: f32, y: f32, seed: u32, how: usize) -> f32 {
    let (i, j) = (x.floor(), y.floor());
    let (u, v) = (x - i, y - j);
    let g = |di: i32, dj: i32| unit(hash(i as i32 + di, j as i32 + dj, seed));
    match how {
        // Cubic curves through four values each way.
        1 => {
            let cubic = |p: [f32; 4], t: f32| {
                p[1] + 0.5
                    * t
                    * (p[2] - p[0]
                        + t * (2. * p[0] - 5. * p[1] + 4. * p[2] - p[3]
                            + t * (3. * (p[1] - p[2]) + p[3] - p[0])))
            };
            let row = |dj: i32| cubic(std::array::from_fn(|k| g(k as i32 - 1, dj)), u);
            cubic(std::array::from_fn(|k| row(k as i32 - 1)), v).clamp(0., 1.)
        }
        // A flat triangle between three values.
        2 => {
            let (a, d) = (g(0, 0), g(1, 1));
            if u > v {
                a + (g(1, 0) - a) * u + (d - g(1, 0)) * v
            } else {
                a + (g(0, 1) - a) * v + (d - g(0, 1)) * u
            }
        }
        _ => {
            let (a, b) = if how == 3 {
                (u, v)
            } else {
                (smooth(u), smooth(v))
            };
            (g(0, 0) * (1. - a) + g(1, 0) * a) * (1. - b) + (g(0, 1) * (1. - a) + g(1, 1) * a) * b
        }
    }
}

/// The base patterns every fractal node offers. `Noise` has [`BASES_ALL`].
pub const BASES: [&str; 10] = [
    "OpenSimplex2",
    "OpenSimplex2S",
    "Perlin",
    "Perlin (billow)",
    "Perlin (half)",
    "Value",
    "Value (cubic)",
    "Worley",
    "Worley (double)",
    "Worley (value)",
];
pub const BASES_ALL: [&str; 12] = [
    "OpenSimplex2",
    "OpenSimplex2S",
    "Perlin",
    "Perlin (billow)",
    "Perlin (half)",
    "Value",
    "Value (cubic)",
    "Worley",
    "Worley (double)",
    "Worley (value)",
    "Value (delaunay)",
    "Value (linear)",
];
pub const PERLIN: usize = 2;
/// A base pattern in about `0..=1`.
pub fn base(kind: usize, x: f32, y: f32, seed: u32) -> f32 {
    match kind {
        0 => triangles(x, y, seed, 0.5) * 0.5 + 0.5,
        1 => triangles(x, y, seed, 2. / 3.) * 0.5 + 0.5,
        3 => (noise(x, y, seed).abs() * 1.6).min(1.),
        4 => noise(x, y, seed).max(0.),
        5 => lattice(x, y, seed, 0),
        6 => lattice(x, y, seed, 1),
        7 => cells(x, y, seed, (1., 1.)).0.min(1.),
        8 => {
            let (a, b, _) = cells(x, y, seed, (1., 1.));
            (a * b).min(1.)
        }
        9 => cells(x, y, seed, (1., 1.)).2,
        10 => lattice(x, y, seed, 2),
        11 => lattice(x, y, seed, 3),
        _ => noise(x, y, seed) * 0.5 + 0.5,
    }
}

/// How octaves are added up.
#[derive(Clone, Copy, PartialEq)]
pub enum Layering {
    Plain,
    /// Creases, rounded by the number.
    Ridged(f32),
    /// Folded back and forth this many times.
    Folded(f32),
    /// Detail fades on slopes, by the number.
    Eroded(f32),
    /// Squared octaves that also shift the ones after them.
    Jordan(f32),
    /// Ridges warped down their own slope.
    Swiss(f32),
    /// Steep gradients become rare as the number grows.
    Rare(f32),
}
#[derive(Clone, Copy)]
pub struct Fractal {
    pub base: usize,
    pub layering: Layering,
    pub frequency: f32,
    pub octaves: u32,
    pub persistence: f32,
    pub lacunarity: f32,
    pub seed: u32,
    /// How much rough detail keeps to high ground, from 0 to 1.
    pub weight: f32,
}
impl Fractal {
    pub fn new(frequency: f32, octaves: u32, seed: u32) -> Self {
        Self {
            base: PERLIN,
            layering: Layering::Plain,
            frequency,
            octaves,
            persistence: 0.5,
            lacunarity: 2.,
            seed,
            weight: 0.,
        }
    }
    pub fn ridged(self) -> Self {
        Self {
            layering: Layering::Ridged(0.),
            ..self
        }
    }
    pub fn sample(&self, x: f32, y: f32) -> f32 {
        self.controlled(x, y, 1.)
    }
    /// `control` scales the weight of all octaves after the first.
    pub fn controlled(&self, x: f32, y: f32, control: f32) -> f32 {
        let (mut f, mut amp, mut sum, mut total) = (self.frequency, 1., 0., 0.);
        let (mut gx, mut gy) = (0f32, 0f32);
        for octave in 0..self.octaves {
            let seed = self.seed.wrapping_add(octave.wrapping_mul(131));
            let (ox, oy) = (octave as f32 * 5.3, octave as f32 * 9.7);
            let raw = |x: f32, y: f32| base(self.base, x * f + ox, y * f + oy, seed);
            // How the pattern falls away here, per cell.
            let slope = |x: f32, y: f32, v: f32| {
                let e = 0.02 / f;
                ((raw(x + e, y) - v) / 0.02, (raw(x, y + e) - v) / 0.02)
            };
            let v = match self.layering {
                Layering::Plain => raw(x, y),
                Layering::Ridged(k) => {
                    let d = (raw(x, y) * 2. - 1.) * 1.6;
                    let crease = (d * d + k * k * 0.25).sqrt();
                    (1. - crease).max(0.).powi(2)
                }
                Layering::Folded(times) => {
                    let t = (raw(x, y) * times).rem_euclid(2.);
                    if t < 1. { t } else { 2. - t }
                }
                Layering::Eroded(k) => {
                    let v = raw(x, y);
                    let (a, b) = slope(x, y, v);
                    (gx, gy) = (gx + a * amp, gy + b * amp);
                    v / (1. + k * (gx * gx + gy * gy))
                }
                Layering::Jordan(k) => {
                    let (px, py) = (x + gx * k * 0.1 / f, y + gy * k * 0.1 / f);
                    let v = raw(px, py) * 2. - 1.;
                    let (a, b) = slope(px, py, raw(px, py));
                    (gx, gy) = (gx + a * v * amp, gy + b * v * amp);
                    (v * v * 1.8).min(1.)
                }
                Layering::Swiss(k) => {
                    let (px, py) = (x + gx * k * 0.2 / f, y + gy * k * 0.2 / f);
                    let d = raw(px, py);
                    let (a, b) = slope(px, py, d);
                    let sign = if d < 0.5 { 1. } else { -1. };
                    (gx, gy) = (gx - a * sign * amp, gy - b * sign * amp);
                    (1. - (d * 2. - 1.).abs() * 1.4).max(0.)
                }
                Layering::Rare(mu) => {
                    let pick = hash(
                        (x * f + ox).floor() as i32,
                        (y * f + oy).floor() as i32,
                        seed,
                    );
                    let steep = mu.max(1.).powf(-3. * unit(pick));
                    let blend = ramp(0., 0.3, edge(x * f + ox).min(edge(y * f + oy)));
                    (raw(x, y) - 0.5) * (1. + (steep - 1.) * blend) + 0.5
                }
            };
            sum += v * amp;
            total += amp;
            amp *= self.persistence * (1. - self.weight + self.weight * v.clamp(0., 1.)) * control;
            f *= self.lacunarity;
        }
        sum / total
    }
}
/// Distance to the nearest whole number.
fn edge(x: f32) -> f32 {
    let t = x - x.floor();
    t.min(1. - t)
}

/// Waves of one direction per cell, blended where cells meet. `turn` gives the direction
/// of the waves in a cell, from three random numbers. Returns the wave's cosine and sine.
pub fn waves(
    x: f32,
    y: f32,
    frequency: f32,
    seed: u32,
    turn: impl Fn([f32; 3]) -> f32,
) -> (f32, f32) {
    let (i, j) = (x.floor() as i32, y.floor() as i32);
    let (mut c, mut s, mut total) = (0., 0., 1e-9);
    for dj in -1..=1 {
        for di in -1..=1 {
            let r: [f32; 3] = random(i + di, j + dj, seed);
            let (u, v) = (x - (i + di) as f32 - r[0], y - (j + dj) as f32 - r[1]);
            let w = (-(u * u + v * v) * 2.5).exp();
            let (sin, cos) = turn(r).sin_cos();
            let phase = (u * cos + v * sin) * frequency * TAU + r[2] * TAU;
            c += phase.cos() * w;
            s += phase.sin() * w;
            total += w;
        }
    }
    (c / total, s / total)
}
