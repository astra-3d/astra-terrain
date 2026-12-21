//! Primitives that cover the field with a pattern: noises, cells, lines, stamps.
use super::super::field::{Field, Points, parallel, ramp, smooth, smooth_max, smooth_min};
use super::super::noise::{BASES_ALL, Fractal, Layering, cells, hash, random, unit, waves};
use super::{Node, Out, direction, one, turned, wander};
use std::f32::consts::{PI, TAU};

/// What cell patterns can give back.
pub const RETURNS: [&str; 8] = [
    "F1",
    "F2",
    "F1 * F2",
    "F1 / F2",
    "F2 - F1",
    "edge decay",
    "edge distance",
    "cell value",
];

pub fn compute(node: &Node<'_>) -> Option<Out> {
    let name = node.spec.name;
    let fbm = |layering| {
        let f = node.fractal(layering);
        let control = node.sampler("control", 1.);
        node.make(|x, y| f.controlled(x, y, control(x, y).max(0.)))
            .normalized()
    };
    let field = match name {
        "White" | "WhiteSparse" | "WhiteDensityMap" => white(node),
        "Noise" => {
            let f = Fractal {
                base: node.pick("Type").min(BASES_ALL.len() - 1),
                octaves: 1,
                ..node.fractal(Layering::Plain)
            };
            node.make(|x, y| f.sample(x, y)).normalized()
        }
        "NoiseFbm" => fbm(Layering::Plain),
        "NoiseIq" => fbm(Layering::Eroded(node.f("gradient_scale"))),
        "NoiseJordan" => fbm(Layering::Jordan(node.f("gradient_scale"))),
        "NoiseParberry" => fbm(Layering::Rare(node.f("mu"))),
        "NoisePingpong" => fbm(Layering::Folded(2.)),
        "NoiseRidged" => fbm(Layering::Ridged(node.f("k_smoothing"))),
        "NoiseSwiss" => fbm(Layering::Swiss(node.f("warp_scale"))),
        "GaborWaveFbm" => gabor(node),
        "Gavoronoise" => gullies(node),
        "WaveletNoise" => wavelets(node),
        "Phasor" => phasor(node),
        "HemisphereFieldFbm" => shapes(node, true),
        "PolygonField" | "PolygonFieldFbm" => shapes(node, false),
        "Voronoi" | "VoronoiFbm" => voronoi(node),
        "Vorolines" | "VorolinesFbm" => lines(node),
        "Vororand" => scattered(node),
        "Voronoise" => voronoise(node),
        "Stamping" => stamps(node)?,
        _ => return None,
    };
    let output = node.spec.outputs[0].1;
    one(output, field)
}

/// Adds up `octaves` of a pattern, each finer and fainter. The pattern gets the place in
/// its own cells and a seed.
fn layered(node: &Node<'_>, f: impl Fn(f32, f32, u32) -> f32 + Sync) -> Field {
    let layers = node.fractal(Layering::Plain);
    let control = node.sampler("control", 1.);
    node.make(|x, y| {
        let (mut frequency, mut amount) = (layers.frequency, 1.);
        let (mut sum, mut total) = (0., 0.);
        for octave in 0..layers.octaves {
            let v = f(
                x * frequency + octave as f32 * 5.3,
                y * frequency + octave as f32 * 9.1,
                layers.seed.wrapping_add(octave * 131),
            );
            sum += v * amount;
            total += amount;
            let kept = 1. - layers.weight + layers.weight * v.clamp(0., 1.);
            amount *= layers.persistence * kept * control(x, y).max(0.);
            frequency *= layers.lacunarity;
        }
        sum / total
    })
}

fn white(node: &Node<'_>) -> Field {
    let (n, seed) = (node.n, node.seed());
    let share: Box<dyn Fn(f32, f32) -> f32 + Sync> = match node.spec.name {
        "WhiteSparse" => {
            let share = node.f("Density");
            Box::new(move |_, _| share)
        }
        "WhiteDensityMap" => Box::new(node.sampler("density", 1.)),
        _ => Box::new(|_, _| 1.),
    };
    let step = 1. / (n - 1).max(1) as f32;
    let data = parallel(n, |i, j| {
        let h = hash(i as i32, j as i32, seed);
        let there = unit(hash(h as i32, 5, seed)) < share(i as f32 * step, j as f32 * step);
        if there { unit(h) } else { 0. }
    });
    Field { n, data }
}

fn gabor(node: &Node<'_>) -> Field {
    let base = node.f("angle").to_radians();
    let spread = node.f("angle_spread_ratio");
    let turn = node.sampler("angle", 0.);
    let layers = node.fractal(Layering::Plain);
    let control = node.sampler("control", 1.);
    node.make(|x, y| {
        let angle = -base + turn(x, y) * TAU;
        let (mut f, mut amount, mut sum, mut total) = (layers.frequency, 1., 0., 0.);
        for octave in 0..layers.octaves {
            let seed = layers.seed.wrapping_add(octave * 131);
            let (v, _) = waves(x * f, y * f, 1., seed, |r| {
                angle + (r[0] - 0.5) * TAU * spread
            });
            let v = v * 0.5 + 0.5;
            sum += v * amount;
            total += amount;
            amount *= layers.persistence
                * (1. - layers.weight + layers.weight * v)
                * control(x, y).max(0.);
            f *= layers.lacunarity;
        }
        sum / total
    })
    .normalized()
}

/// Ridges and gullies that run down a base of plain noise, each octave across the last.
fn gullies(node: &Node<'_>) -> Field {
    let layers = node.fractal(Layering::Plain);
    let hills = Fractal {
        octaves: 4,
        ..layers
    };
    let [ax, ay] = direction(node.f("angle"));
    let (amplitude, spread) = (node.f("amplitude"), node.f("angle_spread_ratio"));
    let (branch, slope) = (node.f("branch_strength"), node.f("slope_strength"));
    let scale = layers.frequency * node.f("kw_multiplier");
    let (low, high) = (node.f("z_cut_min"), node.f("z_cut_max"));
    let (turn, control) = (node.sampler("angle", 0.), node.sampler("control", 1.));
    node.make(|x, y| {
        let base = hills.sample(x, y);
        let e = 0.002;
        // The fall of the base, plus a steady pull along the angle.
        let (s, c) = (turn(x, y) * TAU).sin_cos();
        let mut gx =
            (hills.sample(x + e, y) - base) / e * slope + (ax * c - ay * s) * (1. - spread);
        let mut gy =
            (hills.sample(x, y + e) - base) / e * slope + (ax * s + ay * c) * (1. - spread);
        let (mut f, mut amount, mut sum, mut total) = (scale, 1., 0., 1e-6);
        for octave in 0..layers.octaves {
            let across = (gx).atan2(-gy);
            let seed = layers.seed.wrapping_add(500 + octave * 71);
            let (wave, side) = waves(x * f, y * f, 1., seed, |r| across + (r[0] - 0.5) * spread);
            sum += (wave * 0.5 + 0.5) * amount;
            total += amount;
            gx += across.cos() * side * branch * amount;
            gy += across.sin() * side * branch * amount;
            amount *= layers.persistence * control(x, y).max(0.);
            f *= layers.lacunarity;
        }
        // Gullies fade out at the bottom of valleys and on the highest tops.
        let shown = ramp(low - 0.1, low + 0.1, base) * (1. - ramp(high - 0.1, high + 0.1, base));
        base + (sum / total - 0.5) * amplitude * shown
    })
    .normalized()
}

fn wavelets(node: &Node<'_>) -> Field {
    let (density, swirl) = (node.f("density"), node.f("vorticity"));
    let pitch = node.f("kw_multiplier");
    layered(node, move |x, y, seed| {
        let [u, v] = wander(x * 0.5, y * 0.5, seed ^ 77);
        let (x, y) = (x + v * swirl, y - u * swirl);
        let (i, j) = (x.floor() as i32, y.floor() as i32);
        let mut sum = 0.;
        for dj in -1..=1 {
            for di in -1..=1 {
                let r: [f32; 4] = random(i + di, j + dj, seed);
                if r[3] > density {
                    continue;
                }
                let (u, v) = (x - (i + di) as f32 - r[0], y - (j + dj) as f32 - r[1]);
                let d = (u * u + v * v).min(1.);
                let (s, c) = (r[2] * TAU).sin_cos();
                sum += ((u * c + v * s) * pitch * TAU).cos() * (1. - d).powi(3);
            }
        }
        sum * 0.5 + 0.5
    })
    .normalized()
}

fn phasor(node: &Node<'_>) -> Field {
    let layers = node.fractal(Layering::Plain);
    let (shape, sharp) = (node.pick("Waveform Profile"), node.f("Profile Sharpness"));
    let soft = node.f("Phase Transition Smoothing");
    let base = node.f("Angle Offset").to_radians();
    let turn = node.sampler("angle", 0.);
    let (nx, ny) = (node.sampler("noise_x", 0.), node.sampler("noise_y", 0.));
    node.make(|x, y| {
        let angle = -base + turn(x, y) * TAU;
        let (x, y) = (x + nx(x, y), y + ny(x, y));
        let (mut f, mut amount, mut sum, mut total) = (layers.frequency, 1., 0., 0.);
        for octave in 0..layers.octaves {
            let seed = layers.seed.wrapping_add(octave * 131);
            let (c, s) = waves(x * f, y * f, 1.5, seed, |_| angle);
            // Where neighbouring waves cancel, the phase jumps.
            let steady = ramp(0., soft * 0.5, c.hypot(s));
            let v = wave(shape, s.atan2(c), sharp) * steady + 0.5 * (1. - steady);
            sum += v * amount;
            total += amount;
            amount *= layers.persistence * (1. - layers.weight + layers.weight * v);
            f *= layers.lacunarity;
        }
        sum / total
    })
    .normalized()
}
/// A wave in `0..=1` from its phase in radians.
fn wave(shape: usize, phase: f32, sharpness: f32) -> f32 {
    let t = (phase / TAU).rem_euclid(1.);
    let v = match shape {
        1 => 1. - (t * 2. - 1.).abs(),
        2 => t,
        3 => ramp(0.2, 0.3, t) - ramp(0.7, 0.8, t),
        _ => phase.sin() * 0.5 + 0.5,
    };
    v.powf(0.25 + sharpness * 3.5)
}

/// Domes or polygons, one in some of the cells.
fn shapes(node: &Node<'_>, domes: bool) -> Field {
    let (small, large) = (node.f("rmin"), node.f("rmax"));
    let (large, small) = (large.max(small), small.min(large));
    let jitter = [node.f("jitter.x"), node.f("jitter.y")];
    let (share, shift) = (node.f("density"), node.f("shift"));
    let uneven = node.f_or("amplitude_random_ratio", 0.);
    let (reach, round) = (node.f_or("clamping_dist", 1.), node.f_or("clamping_k", 0.));
    let corners = (
        node.f_or("n_vertices_min", 3.).max(3.),
        node.f_or("n_vertices_max", 3.).max(3.),
    );
    let (density, dr) = (node.sampler("density", 1.), node.sampler("dr", 0.));
    let size = node.sampler("size", 1.);
    let layers = node.fractal(Layering::Plain);
    let octaves = if node.spec.name == "PolygonField" {
        1
    } else {
        layers.octaves
    };
    let field = node.make(|px, py| {
        let (share, size, dr) = (share * density(px, py), size(px, py), dr(px, py));
        let (mut f, mut amount, mut sum) = (layers.frequency, 1., 0.);
        for octave in 0..octaves {
            let seed = layers.seed.wrapping_add(octave * 131);
            let (x, y) = (px * f + octave as f32 * 5.3, py * f);
            let (i, j) = (x.floor() as i32, y.floor() as i32);
            let mut best = 0f32;
            for dj in -1..=1 {
                for di in -1..=1 {
                    let r: [f32; 7] = random(i + di, j + dj, seed);
                    if r[2] > share {
                        continue;
                    }
                    // Every other row can stand to the side, as in a wall of bricks.
                    let side = shift * ((j + dj) & 1) as f32;
                    let u = x - (i + di) as f32 - side - 0.5 - (r[0] - 0.5) * jitter[0];
                    let v = y - (j + dj) as f32 - 0.5 - (r[1] - 0.5) * jitter[1];
                    let radius = ((small + (large - small) * r[3]) * size + dr).max(1e-3);
                    let height = 1. - uneven * r[4];
                    let d = u.hypot(v);
                    let here = if domes {
                        (1. - (d / radius).powi(2)).max(0.).sqrt() * radius / large.max(1e-3)
                    } else {
                        let count = (corners.0 + (corners.1 - corners.0) * r[5]).round();
                        let part = TAU / count;
                        let a = (v.atan2(u) + r[6] * TAU).rem_euclid(part) - part / 2.;
                        // Distance from the nearest side, as a share of the radius.
                        let inside = (part / 2.).cos() - d * a.cos() / radius;
                        smooth_min(inside.max(0.) / reach.max(1e-3), 1., round * 0.99)
                    };
                    best = best.max(here * height);
                }
            }
            sum += best * amount;
            amount *= layers.persistence;
            f *= layers.lacunarity;
        }
        sum
    });
    field.normalized()
}

/// What a cell pattern gives back, from the distances to the nearest two points.
#[derive(Clone, Copy)]
struct Look {
    what: usize,
    decay: f32,
    round: f32,
    root: bool,
}
impl Look {
    fn new(node: &Node<'_>) -> Self {
        let what = if node.spec.name.starts_with("Voronoi") {
            "Return Type"
        } else {
            "return_type"
        };
        Self {
            what: node.pick(what),
            decay: node.f("exp_sigma").max(1e-3),
            round: node.f("k_smoothing"),
            root: node.on("sqrt_output"),
        }
    }
    fn value(self, a: f32, b: f32, cell: f32) -> f32 {
        let edge = smooth_max((b - a) * 0.5, 0., self.round);
        let v = match self.what {
            1 => b * b,
            2 => a * b,
            3 => a / b.max(1e-6),
            4 => edge * 2.,
            5 => (-(edge / self.decay).powi(2) * 0.5).exp(),
            6 => edge,
            7 => cell,
            _ => smooth_max(a * a, 0., self.round),
        };
        if self.root { v.max(0.).sqrt() } else { v }
    }
}

fn voronoi(node: &Node<'_>) -> Field {
    let jitter = (node.f("jitter.x"), node.f("jitter.y"));
    let look = Look::new(node);
    if node.spec.name == "VoronoiFbm" {
        return layered(node, move |x, y, seed| {
            let (a, b, cell) = cells(x, y, seed, jitter);
            look.value(a, b, cell)
        })
        .normalized();
    }
    let f = node.fractal(Layering::Plain);
    // The control input widens or narrows the points' play.
    let control = node.sampler("control", 1.);
    node.make(|x, y| {
        let c = control(x, y).clamp(0., 1.);
        let (a, b, cell) = cells(
            x * f.frequency,
            y * f.frequency,
            f.seed,
            (jitter.0 * c, jitter.1 * c),
        );
        look.value(a, b, cell)
    })
    .normalized()
}

/// Distances to lines through random points.
fn lines(node: &Node<'_>) -> Field {
    let look = Look::new(node);
    let (angle, span) = (
        node.f("angle").to_radians(),
        node.f("angle_span").to_radians(),
    );
    let count = (node.f("density") * 24.).round().max(2.) as i32;
    let layers = node.fractal(Layering::Plain);
    let octaves = if node.spec.name == "VorolinesFbm" {
        layers.octaves.min(6)
    } else {
        1
    };
    let sets: Vec<Vec<[f32; 5]>> = (0..octaves)
        .map(|octave| {
            let count = count as f32 * layers.lacunarity.powi(octave as i32);
            (0..count.min(400.) as i32)
                .map(|i| {
                    let r: [f32; 4] = random(i, octave as i32, layers.seed);
                    let (s, c) = (-angle + (r[2] - 0.5) * span).sin_cos();
                    [r[0], r[1], -s, c, r[3]]
                })
                .collect()
        })
        .collect();
    node.make(|x, y| {
        let (mut sum, mut total, mut amount) = (0., 0., 1.);
        for (octave, set) in sets.iter().enumerate() {
            let (mut a, mut b, mut cell) = (f32::MAX, f32::MAX, 0.);
            for line in set {
                let d = ((x - line[0]) * line[2] + (y - line[1]) * line[3]).abs();
                if d < a {
                    (a, b, cell) = (d, a, line[4]);
                } else {
                    b = b.min(d);
                }
            }
            // Distances in cells, so that every octave reaches the same height.
            let scale = count as f32 * layers.lacunarity.powi(octave as i32);
            let v = look.value(a * scale, b * scale, cell);
            sum += v * amount;
            total += amount;
            amount *= layers.persistence * (1. - layers.weight + layers.weight * v.min(1.));
        }
        sum / total
    })
    .normalized()
}

/// Points sorted into squares, to find the nearest quickly.
pub struct Near<'a> {
    points: &'a [[f32; 3]],
    side: usize,
    squares: Vec<Vec<u32>>,
}
impl<'a> Near<'a> {
    pub fn new(points: &'a [[f32; 3]]) -> Self {
        let side = ((points.len() as f32 / 2.).sqrt() as usize).clamp(1, 256);
        let mut squares = vec![Vec::new(); side * side];
        for (i, p) in points.iter().enumerate() {
            let [x, y] = [p[0], p[1]].map(|v| Self::square(v, side));
            squares[y * side + x].push(i as u32);
        }
        Self {
            points,
            side,
            squares,
        }
    }
    fn square(v: f32, side: usize) -> usize {
        (v.clamp(0., 1.) * side as f32).min(side as f32 - 1.) as usize
    }
    /// Distances to and numbers of the nearest two points.
    pub fn two(&self, x: f32, y: f32) -> [(f32, usize); 2] {
        let mut best = [(f32::MAX, 0); 2];
        let (i, j) = (
            Self::square(x, self.side) as i64,
            Self::square(y, self.side) as i64,
        );
        let side = self.side as i64;
        for ring in 0..=side {
            // Nothing in a further ring can be nearer than its inner edge.
            if best[1].0 < (ring - 1) as f32 / self.side as f32 {
                break;
            }
            for v in j - ring..=j + ring {
                for u in i - ring..=i + ring {
                    let edge = (u - i).abs().max((v - j).abs()) == ring;
                    if !edge || u < 0 || v < 0 || u >= side || v >= side {
                        continue;
                    }
                    for &k in &self.squares[(v * side + u) as usize] {
                        let p = self.points[k as usize];
                        let d = (p[0] - x).hypot(p[1] - y);
                        if d < best[0].0 {
                            best = [(d, k as usize), best[0]];
                        } else if d < best[1].0 {
                            best[1] = (d, k as usize);
                        }
                    }
                }
            }
        }
        best
    }
}

/// Cells around the points of a cloud, or around random ones.
fn scattered(node: &Node<'_>) -> Field {
    let look = Look::new(node);
    let (seed, uneven) = (node.seed(), node.f("variability"));
    let mut points: Points = match node.cloud("cloud") {
        Some(cloud) => cloud.clone(),
        None => (0..(node.f("density") * 400.).max(2.) as i32)
            .map(|i| random(i, 3, seed))
            .collect(),
    };
    // Some cells grow at the cost of others: their points attract from further away.
    let pull: Vec<f32> = (0..points.len())
        .map(|i| (unit(hash(i as i32, 9, seed)) - 0.5) * uneven)
        .collect();
    if points.is_empty() {
        points.push([0.5, 0.5, 1.]);
    }
    let scale = (points.len() as f32).sqrt();
    let near = Near::new(&points);
    node.make(|x, y| {
        let [a, b] = near.two(x, y);
        let weigh = |p: (f32, usize)| {
            let pull = pull.get(p.1).copied().unwrap_or(0.);
            (p.0 * scale * (1. + pull)).min(4.)
        };
        let (d, e) = (weigh(a), weigh(b));
        look.value(d.min(e), d.max(e), points[a.1][2])
    })
    .normalized()
}

/// From even cells (`u` 0) to scattered ones, and from hard cells (`v` 0) to soft noise.
fn voronoise(node: &Node<'_>) -> Field {
    let f = node.fractal(Layering::Plain);
    let (scatter, soft) = (node.f("u"), node.f("v").clamp(0., 1.));
    let sharp = 2. + 120. * (1. - soft).powi(3);
    node.make(|x, y| {
        let (x, y) = (x * f.frequency, y * f.frequency);
        let (i, j) = (x.floor() as i32, y.floor() as i32);
        let mut near: [(f32, f32); 25] = [(0., 0.); 25];
        let mut least = f32::MAX;
        for (k, spot) in near.iter_mut().enumerate() {
            let (di, dj) = (k as i32 % 5 - 2, k as i32 / 5 - 2);
            let r: [f32; 3] = random(i + di, j + dj, f.seed);
            let u = (i + di) as f32 + 0.5 + (r[0] - 0.5) * scatter - x;
            let v = (j + dj) as f32 + 0.5 + (r[1] - 0.5) * scatter - y;
            let d = u * u + v * v;
            least = least.min(d);
            *spot = (d, r[2]);
        }
        let (mut sum, mut total) = (0., 0.);
        for (d, value) in near {
            let w = (-(d - least) * sharp).exp() * smooth(1.8 - d * 0.45);
            sum += w * value;
            total += w;
        }
        sum / total.max(1e-9)
    })
    .normalized()
}

/// A kernel pressed onto the field at every point of a cloud.
fn stamps(node: &Node<'_>) -> Option<Field> {
    let (cloud, kernel) = (node.cloud("cloud")?, node.kernel("kernel")?);
    let (seed, radius) = (node.seed(), node.f("kernel_radius").max(1e-3));
    let method = node.pick("blend_method");
    let (flip, turn) = (node.on("kernel_flip"), node.on("kernel_rotate"));
    let (tall, wide) = (
        node.on("kernel_scale_amplitude"),
        node.on("kernel_scale_radius"),
    );
    let round = node.f("k_smoothing");
    let n = node.n;
    let (lo, hi) = kernel.range();
    let span = (hi - lo).max(1e-9);
    let start = match method {
        1 | 3 | 4 => 1.,
        _ => 0.,
    };
    let mut out = Field::constant(n, start);
    let last = (n - 1) as f32;
    for (i, &[x, y, value]) in cloud.iter().enumerate() {
        let r: [f32; 3] = random(i as i32, 1, seed);
        let height = if tall { value } else { 1. };
        let reach = if wide { radius * value.max(0.) } else { radius };
        if reach < 1e-4 {
            continue;
        }
        let angle = if turn { r[0] * TAU } else { 0. };
        let mirror = [
            if flip && r[1] < 0.5 { -1. } else { 1. },
            if flip && r[2] < 0.5 { -1. } else { 1. },
        ];
        let (s, c) = angle.sin_cos();
        let bound = |v: f32| (v * last).clamp(0., last) as usize;
        let far = reach * if turn { 1.415 } else { 1. };
        for j in bound(y - far)..=bound(y + far) {
            for i in bound(x - far)..=bound(x + far) {
                let (u, v) = (i as f32 / last - x, j as f32 / last - y);
                let (u, v) = ((u * c + v * s) * mirror[0], (v * c - u * s) * mirror[1]);
                let (u, v) = (u / reach * 0.5 + 0.5, v / reach * 0.5 + 0.5);
                if !(0. ..=1.).contains(&u) || !(0. ..=1.).contains(&v) {
                    continue;
                }
                let stamp = (kernel.at(u, v) - lo) / span * height;
                let spot = &mut out.data[j * n + i];
                *spot = match method {
                    1 => smooth_min(*spot, 1. - stamp, round),
                    2 => *spot + stamp,
                    3 => *spot * (1. - stamp),
                    4 => *spot - stamp,
                    _ => smooth_max(*spot, stamp, round),
                };
            }
        }
    }
    Some(out)
}

/// A dune-like, sine, square or triangular wave across the field.
pub fn stripes(node: &Node<'_>) -> Field {
    let (frequency, phase) = (node.f("kw"), node.f("phase_shift"));
    let angle = node.f("angle");
    let dr = node.sampler("dr", 0.);
    let along: Box<dyn Fn(f32) -> f32 + Sync> = match node.spec.name {
        "WaveSine" => Box::new(|t| (t * TAU).sin() * 0.5 + 0.5),
        "WaveSquare" => Box::new(|t| if t < 0.5 { 1. } else { 0. }),
        "WaveTriangular" => {
            // Where between the feet the top is.
            let top = node.f("slant_ratio").clamp(0.01, 0.99);
            Box::new(move |t| {
                if t < top {
                    t / top
                } else {
                    (1. - t) / (1. - top)
                }
            })
        }
        _ => {
            let (top, bottom) = (node.f("xtop"), node.f("xbottom"));
            let top = top.clamp(0.02, 0.97);
            let bottom = bottom.clamp(top + 0.02, 1.);
            Box::new(move |t| {
                if t < top {
                    // The long windward side.
                    let u = t / top;
                    u * u * (3. - 2. * u)
                } else if t < bottom {
                    let u = (t - top) / (bottom - top);
                    ((u * PI).cos() * 0.5 + 0.5) * (1. - u * 0.2)
                } else {
                    0.
                }
            })
        }
    };
    node.make(|x, y| {
        let [u, _] = turned(x, y, [0.5, 0.5], angle);
        along(((u + 0.5 + dr(x, y)) * frequency + phase).rem_euclid(1.))
    })
}

/// A value for tests and pictures that need any noise at all.
#[cfg(test)]
pub fn sample_field(n: usize, seed: u32) -> super::super::field::Value {
    use super::super::noise::noise;
    Field::generate(n, |x, y| {
        0.5 + 0.35 * noise(x * 3., y * 3., seed) + 0.15 * noise(x * 9., y * 9., seed + 1)
    })
    .into()
}
