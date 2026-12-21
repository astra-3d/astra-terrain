//! Points, lines and kernels.
use super::super::field::{Field, Line, Points, Value, parallel, ramp, smooth, smooth_max};
use super::super::noise::{hash, noise, random, unit};
use super::patterns::Near;
use super::{Node, Out, Setting, files, one, turned};
use std::collections::BinaryHeap;
use std::f32::consts::{PI, TAU};

pub const KERNELS: [&str; 9] = [
    "biweight",
    "cone",
    "cone_smooth",
    "cubic_pulse",
    "disk",
    "lorentzian",
    "smooth_cosine",
    "square",
    "tricube",
];

/// A square of weights that fall from 1 in the middle to 0 at the rim.
pub fn kernel(kind: usize, size: usize) -> Field {
    Field::generate(size, |x, y| {
        let (u, v) = (x * 2. - 1., y * 2. - 1.);
        let r = u.hypot(v);
        if KERNELS[kind.min(8)] == "square" {
            return 1.;
        }
        if r > 1. {
            return 0.;
        }
        match kind {
            0 => (1. - r * r).powi(2),
            2 => smooth(1. - r),
            3 => 1. - smooth(r),
            4 => 1.,
            5 => (1. / (1. + 9. * r * r) - 0.1) / 0.9,
            6 => (r * PI).cos() * 0.5 + 0.5,
            8 => (1. - r.powi(3)).powi(3),
            _ => 1. - r,
        }
    })
}
/// Cells across a kernel of a radius given in widths of the field. Always odd.
fn kernel_size(node: &Node<'_>) -> usize {
    ((node.f("radius") * node.n as f32).ceil() as usize).clamp(1, 64) * 2 + 1
}

pub fn compute(node: &Node<'_>) -> Option<Out> {
    let name = node.spec.name;
    if name.starts_with("Kernel") {
        return kernels(node);
    }
    if name.starts_with("Path") || name == "FindCutPath" {
        return paths(node);
    }
    match name {
        "Brush" => {
            let Setting::Canvas(canvas) = node.find("Heightmap")? else {
                return None;
            };
            // The strokes are painted on a coarse grid; the blur hides its steps.
            let field = canvas.resized(node.n).blurred(0.4 / canvas.n as f32);
            return one("out", field);
        }
        "Ridgelines" => return ridgelines(node),
        _ => {}
    }
    clouds(node)
}

fn kernels(node: &Node<'_>) -> Option<Out> {
    let size = kernel_size(node);
    let field = match node.spec.name {
        "KernelPrim" => kernel(node.pick("kernel"), size),
        "KernelGabor" => {
            let (angle, k) = (node.f("angle"), node.f("kw"));
            Field::generate(size, |x, y| {
                let [u, v] = turned(x, y, [0.5, 0.5], angle);
                (-(u * u + v * v) * 18.).exp() * (u * k * TAU).cos()
            })
        }
        name => {
            // A plateau up to the cutoff, then a dome or a soft edge.
            let cut = node.f("r_cutoff").clamp(0., 0.99);
            let dome = name == "KernelCupola";
            Field::generate(size, |x, y| {
                let r = (x * 2. - 1.).hypot(y * 2. - 1.);
                if dome {
                    let t = (r / (1. - cut * 0.9)).min(1.);
                    (1. - t * t).sqrt()
                } else {
                    1. - ramp(cut, 1., r)
                }
            })
        }
    };
    Some(vec![("kernel", kernel_value(field, node.on("normalize")))])
}
/// With `normalize` the weights add up to one, so that a convolution keeps the level.
pub fn kernel_value(field: Field, normalize: bool) -> Value {
    let sum: f32 = field.data.iter().sum();
    let field = if normalize && sum.abs() > 1e-9 {
        field.map(|v| v / sum)
    } else {
        field
    };
    Value::Kernel(field.into())
}

fn clouds(node: &Node<'_>) -> Option<Out> {
    let name = node.spec.name;
    let seed = node.seed();
    let rand = |i: usize, k: i32| unit(hash(i as i32, k, seed));
    let out_name = node.spec.outputs[0].1;
    let done = |points: Points| one(out_name, points);
    let remapped = |mut points: Points| {
        let (a, b) = node.range("remap");
        points.iter_mut().for_each(|p| p[2] = a + p[2] * (b - a));
        one(out_name, points)
    };
    match name {
        "Cloud" => {
            let Setting::Points(points) = node.find("Points")? else {
                return None;
            };
            done(on_ground(points, node.height("background")))
        }
        "CloudFromCsv" => done(files::read_points(node.text("File"))?),
        "CloudLattice" => {
            let side = (node.f("npoints").max(1.).sqrt().round() as usize).max(1);
            let (jitter, stagger) = (node.f("jitter_ratio"), node.f("stagger_ratio"));
            remapped(
                (0..side * side)
                    .map(|i| {
                        let (x, y) = (i % side, i / side);
                        // Odd rows stand to the side.
                        let shift = if y % 2 == 1 { stagger * 0.5 } else { 0. };
                        let at = |v: usize, k: i32| {
                            (v as f32 + 0.5 + (rand(i, k) - 0.5) * jitter) / side as f32
                        };
                        let x = (at(x, 1) + shift / side as f32).rem_euclid(1.);
                        [x, at(y, 2).clamp(0., 1.), rand(i, 3)]
                    })
                    .collect(),
            )
        }
        "CloudMerge" => {
            let mut points = Vec::new();
            for name in ["cloud1", "cloud2"] {
                points.extend(node.cloud(name).into_iter().flatten());
            }
            done(points)
        }
        "CloudRandom" => {
            let count = node.i("npoints").max(1);
            remapped(match node.pick("method") {
                1 => {
                    let side = (count as f32).sqrt().ceil() as usize;
                    (0..count)
                        .map(|i| {
                            let at = |v: usize, k| (v as f32 + rand(i, k)) / side as f32;
                            [at(i % side, 1), at(i / side, 2), rand(i, 3)]
                        })
                        .collect()
                }
                2 => {
                    let mut points = Vec::new();
                    let mut apart = 0.8 / (count as f32).sqrt();
                    // Closer and closer until all of them fit.
                    while points.len() < count && apart > 1e-4 {
                        points = darts(seed, apart, |_, _, _| apart);
                        apart *= 0.92;
                    }
                    points.truncate(count);
                    points
                }
                3 => {
                    let digits = |mut i: usize, base: usize| {
                        let (mut f, mut r) = (1., 0.);
                        while i > 0 {
                            f /= base as f32;
                            r += f * (i % base) as f32;
                            i /= base;
                        }
                        r
                    };
                    (0..count)
                        .map(|i| {
                            let k = i + 1 + seed as usize;
                            [digits(k, 2), digits(k, 3), rand(i, 3)]
                        })
                        .collect()
                }
                _ => (0..count).map(|i| random(i as i32, 1, seed)).collect(),
            })
        }
        "CloudRandomDensity" => {
            let count = node.i("npoints").max(1);
            let density = node.height("density")?;
            let mut points = Vec::with_capacity(count);
            for i in 0..count * 60 {
                let [x, y, v, keep] = random(i as i32, 1, seed);
                if keep < density.at(x, y) {
                    points.push([x, y, v]);
                    if points.len() == count {
                        break;
                    }
                }
            }
            remapped(points)
        }
        "CloudRandomDistance" => {
            let (near, far) = distances(node);
            let density = node.sampler("density", 0.5);
            remapped(darts(seed, near, |x, y, _| {
                far + (near - far) * density(x, y).clamp(0., 1.)
            }))
        }
        "CloudRandomPowerLaw" => {
            let (near, far) = distances(node);
            // Many small gaps and few large ones.
            let k = 1. - node.f("alpha").max(1.01);
            let (a, b) = (near.powf(k), far.powf(k));
            remapped(darts(seed, near, |_, _, r| (a + (b - a) * r).powf(1. / k)))
        }
        "CloudRandomWeibull" => {
            let near = node.f("distance_min").max(4e-3);
            let (scale, shape) = (node.f("lambda"), node.f("k").max(0.1));
            remapped(darts(seed, near, |_, _, r| {
                near + scale * (-(1. - r * 0.999).ln()).powf(1. / shape)
            }))
        }
        "CloudRemapValues" => {
            let (a, b) = node.range("remap");
            let mut points = node.cloud("input")?.clone();
            let (lo, hi) = values(&points);
            points
                .iter_mut()
                .for_each(|p| p[2] = a + (p[2] - lo) / (hi - lo).max(1e-6) * (b - a));
            done(points)
        }
        "CloudSDF" => {
            let points = node.cloud("cloud")?;
            if points.is_empty() {
                return one("sdf", Field::constant(node.n, 1.));
            }
            let near = Near::new(points);
            one("sdf", node.make(|x, y| near.two(x, y)[0].0))
        }
        "CloudSetValuesFromBorderDistance" => {
            let mut points = node.cloud("cloud")?.clone();
            for p in &mut points {
                p[2] = p[0].min(1. - p[0]).min(p[1]).min(1. - p[1]).max(0.);
            }
            done(points)
        }
        "CloudSetValuesFromHeightmap" => done(on_ground(
            node.cloud("cloud")?,
            Some(node.height("heightmap")?),
        )),
        "CloudSetValuesFromMinDistance" => {
            let points = node.cloud("cloud")?;
            let near = Near::new(points);
            done(
                points
                    .iter()
                    .map(|p| {
                        // The nearest point is the point itself.
                        let d = near.two(p[0], p[1])[1].0;
                        [p[0], p[1], if d < 9. { d } else { 1. }]
                    })
                    .collect(),
            )
        }
        "CloudShuffle" => done(shuffled(node, node.cloud("input")?)),
        "CloudToArrayInterp" => one("heightmap", spread(node, node.cloud("cloud")?)),
        "CloudToPath" => {
            let mut points = node.cloud("cloud")?.clone();
            if node.on("reorder_nns") {
                for i in 1..points.len() {
                    let last = points[i - 1];
                    let next = (i..points.len())
                        .min_by(|&a, &b| apart(last, points[a]).total_cmp(&apart(last, points[b])));
                    points.swap(i, next.unwrap_or(i));
                }
            }
            one(
                "path",
                Line {
                    points,
                    closed: node.on("closed"),
                },
            )
        }
        "CloudToVectors" => {
            let points = node.cloud("cloud")?;
            let part =
                |k: usize| Value::Vector(points.iter().map(|p| p[k]).collect::<Vec<_>>().into());
            Some(vec![("x", part(0)), ("y", part(1)), ("v", part(2))])
        }
        _ => None,
    }
}

fn distances(node: &Node<'_>) -> (f32, f32) {
    // Below this a cloud would have more points than anyone can use.
    let near = node.f("distance_min").max(4e-3);
    (near, node.f("distance_max").max(near * 1.001))
}
fn apart(a: [f32; 3], b: [f32; 3]) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}
fn values(points: &[[f32; 3]]) -> (f32, f32) {
    points.iter().fold((f32::MAX, f32::MIN), |(lo, hi), p| {
        (lo.min(p[2]), hi.max(p[2]))
    })
}
fn on_ground(points: &[[f32; 3]], ground: Option<&Field>) -> Points {
    points
        .iter()
        .map(|&[x, y, z]| [x, y, ground.map_or(z, |g| g.at(x, y))])
        .collect()
}

/// Random points that keep a distance to all others. `gap` gives it for a place and a
/// random number.
pub fn darts(seed: u32, least: f32, gap: impl Fn(f32, f32, f32) -> f32) -> Points {
    let side = ((1. / least) as usize).clamp(1, 256);
    let mut squares: Vec<Vec<(f32, f32, f32)>> = vec![Vec::new(); side * side];
    let mut points = Vec::new();
    let mut missed = 0;
    let square = |v: f32| ((v * side as f32) as usize).min(side - 1);
    for i in 0..400_000 {
        let [x, y, v, r]: [f32; 4] = random(i, 2, seed);
        let d = gap(x, y, r).max(least);
        let far = (d * side as f32).ceil() as usize;
        let (i, j) = (square(x), square(y));
        let free = (j.saturating_sub(far)..=(j + far).min(side - 1)).all(|j| {
            (i.saturating_sub(far)..=(i + far).min(side - 1)).all(|i| {
                squares[j * side + i]
                    .iter()
                    .all(|p| (p.0 - x).hypot(p.1 - y) >= d.min(p.2))
            })
        });
        if free {
            squares[j * side + i].push((x, y, d));
            points.push([x, y, v]);
            missed = 0;
        } else {
            missed += 1;
            if missed > 2000 {
                break;
            }
        }
    }
    points
}

fn shuffled(node: &Node<'_>, points: &[[f32; 3]]) -> Points {
    let amounts = [node.f("dx"), node.f("dy"), node.f("dv")];
    points
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let r: [f32; 3] = random(i as i32, 6, node.seed());
            std::array::from_fn(|k| p[k] + (r[k] - 0.5) * 2. * amounts[k])
        })
        .collect()
}

/// A surface through the values of scattered points.
fn spread(node: &Node<'_>, points: &[[f32; 3]]) -> Field {
    let n = node.n;
    if points.is_empty() {
        return Field::constant(n, 0.);
    }
    let near = Near::new(points);
    let field = match node.pick("Interpolation Method") {
        1 => Field::generate(n, |x, y| points[near.two(x, y)[0].1][2]),
        2 => {
            // Every point pulls, the near ones the most.
            Field::generate(n.min(256), |x, y| {
                let (mut sum, mut total) = (0., 0.);
                for p in points {
                    let d = (p[0] - x).powi(2) + (p[1] - y).powi(2);
                    let w = 1. / (d * d + 1e-7);
                    sum += w * p[2];
                    total += w;
                }
                sum / total
            })
            .resized(n)
        }
        _ => {
            let mut out = Field::generate(n, |x, y| points[near.two(x, y)[0].1][2]);
            let last = (n - 1) as f32;
            for [a, b, c] in triangles(points) {
                let [a, b, c] = [a, b, c].map(|i| points[i]);
                let area = (b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1]);
                if area.abs() < 1e-12 {
                    continue;
                }
                let bound = |k: usize| {
                    let v = [a[k], b[k], c[k]];
                    let lo = v.iter().copied().fold(1., f32::min).max(0.) * last;
                    let hi = v.iter().copied().fold(0., f32::max).min(1.) * last;
                    lo.ceil() as usize..=hi as usize
                };
                for j in bound(1) {
                    for i in bound(0) {
                        let (x, y) = (i as f32 / last, j as f32 / last);
                        let u = ((x - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (y - a[1])) / area;
                        let v = ((b[0] - a[0]) * (y - a[1]) - (x - a[0]) * (b[1] - a[1])) / area;
                        if u >= -1e-5 && v >= -1e-5 && u + v <= 1.00001 {
                            out.data[j * n + i] = a[2] + (b[2] - a[2]) * u + (c[2] - a[2]) * v;
                        }
                    }
                }
            }
            out
        }
    };
    if node.height("dx").is_some() || node.height("dy").is_some() {
        node.make(|x, y| field.at(x, y))
    } else {
        field
    }
}

/// Triangles between points such that no point lies in the circle around another's
/// triangle. Points are added one by one, in order from left to right.
fn triangles(points: &[[f32; 3]]) -> Vec<[usize; 3]> {
    struct Tri {
        corners: [usize; 3],
        centre: [f64; 2],
        reach: f64,
    }
    let count = points.len();
    let mut all: Vec<[f64; 2]> = points
        .iter()
        .enumerate()
        // A tiny shift keeps points of a grid from lying on one circle.
        .map(|(i, p)| {
            let shift = |k| f64::from(unit(hash(i as i32, k, 5)) - 0.5) * 1e-6;
            [f64::from(p[0]) + shift(1), f64::from(p[1]) + shift(2)]
        })
        .collect();
    all.extend([[-30., -20.], [30., -20.], [0.5, 40.]]);
    let make = |corners: [usize; 3], all: &[[f64; 2]]| {
        let [a, b, c] = corners.map(|i| all[i]);
        let d = 2. * (a[0] * (b[1] - c[1]) + b[0] * (c[1] - a[1]) + c[0] * (a[1] - b[1]));
        let [sa, sb, sc] = [a, b, c].map(|p| p[0] * p[0] + p[1] * p[1]);
        let centre = [
            (sa * (b[1] - c[1]) + sb * (c[1] - a[1]) + sc * (a[1] - b[1])) / d,
            (sa * (c[0] - b[0]) + sb * (a[0] - c[0]) + sc * (b[0] - a[0])) / d,
        ];
        Tri {
            corners,
            centre,
            reach: (a[0] - centre[0]).powi(2) + (a[1] - centre[1]).powi(2),
        }
    };
    let mut order: Vec<usize> = (0..count).collect();
    order.sort_by(|&a, &b| all[a][0].total_cmp(&all[b][0]));
    let mut open = vec![make([count, count + 1, count + 2], &all)];
    let mut done: Vec<[usize; 3]> = Vec::new();
    for i in order {
        let p = all[i];
        let mut edges: Vec<[usize; 2]> = Vec::new();
        open.retain(|t| {
            let across = p[0] - t.centre[0];
            if across > 0. && across * across > t.reach {
                // No later point can reach this circle.
                done.push(t.corners);
                return false;
            }
            if across * across + (p[1] - t.centre[1]).powi(2) < t.reach {
                let [a, b, c] = t.corners;
                edges.extend([[a, b], [b, c], [c, a]]);
                return false;
            }
            true
        });
        for (k, &[a, b]) in edges.iter().enumerate() {
            let shared = edges
                .iter()
                .enumerate()
                .any(|(l, e)| l != k && (*e == [b, a] || *e == [a, b]));
            if !shared {
                open.push(make([a, b, i], &all));
            }
        }
    }
    done.extend(open.into_iter().map(|t| t.corners));
    done.retain(|t| t.iter().all(|&i| i < count));
    done
}

type Segment = ([f32; 3], [f32; 3]);
/// The segments of a path in groups with a box around each, to find the nearest quickly.
pub struct Rails {
    groups: Vec<([f32; 4], Vec<Segment>)>,
}
impl Rails {
    pub fn new(line: &Line) -> Self {
        let mut segments: Vec<_> = line.segments().collect();
        if let ([p], true) = (&line.points[..], segments.is_empty()) {
            segments.push((*p, *p));
        }
        let groups = segments
            .chunks(12)
            .map(|part| {
                let mut b = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
                for p in part.iter().flat_map(|s| [s.0, s.1]) {
                    b = [
                        b[0].min(p[0]),
                        b[1].min(p[1]),
                        b[2].max(p[0]),
                        b[3].max(p[1]),
                    ];
                }
                (b, part.to_vec())
            })
            .collect();
        Self { groups }
    }
    /// Distance to the path, its value there and the place on it.
    pub fn nearest(&self, x: f32, y: f32) -> Option<(f32, f32, [f32; 2])> {
        let mut best: Option<(f32, f32, [f32; 2])> = None;
        for (b, part) in &self.groups {
            let u = (b[0] - x).max(x - b[2]).max(0.);
            let v = (b[1] - y).max(y - b[3]).max(0.);
            if best.is_some_and(|(d, ..)| u.hypot(v) > d) {
                continue;
            }
            for (p, q) in part {
                let (dx, dy) = (q[0] - p[0], q[1] - p[1]);
                let length = dx * dx + dy * dy;
                let t = if length > 0. {
                    (((x - p[0]) * dx + (y - p[1]) * dy) / length).clamp(0., 1.)
                } else {
                    0.
                };
                let at = [p[0] + dx * t, p[1] + dy * t];
                let d = (at[0] - x).hypot(at[1] - y);
                if best.is_none_or(|b| d < b.0) {
                    best = Some((d, p[2] + (q[2] - p[2]) * t, at));
                }
            }
        }
        best
    }
}
/// Whether a place lies inside a path, as if it were closed.
fn inside(points: &[[f32; 3]], x: f32, y: f32) -> bool {
    let n = points.len();
    (0..n)
        .filter(|&i| {
            let (a, b) = (points[i], points[(i + 1) % n]);
            (a[1] > y) != (b[1] > y) && x < (b[0] - a[0]) * (y - a[1]) / (b[1] - a[1]) + a[0]
        })
        .count()
        % 2
        == 1
}

fn length(line: &Line) -> f32 {
    line.segments().map(|(a, b)| apart(a, b)).sum()
}
/// Points every `step` along a path, keeping its ends.
fn resampled(line: &Line, step: f32) -> Line {
    let total = length(line);
    if line.points.len() < 2 || total <= 0. {
        return line.clone();
    }
    let count = ((total / step.max(5e-4)).round() as usize).clamp(1, 20_000);
    let step = total / count as f32;
    let mut points = vec![line.points[0]];
    let (mut left, mut passed) = (step, 0.);
    for (a, b) in line.segments() {
        let d = apart(a, b);
        while left <= d + 1e-7 && points.len() <= count {
            let t = if d > 0. { left / d } else { 1. };
            points.push(std::array::from_fn(|k| a[k] + (b[k] - a[k]) * t.min(1.)));
            left += step;
        }
        left -= d;
        passed += d;
    }
    debug_assert!(passed > 0.);
    if line.closed {
        points.truncate(count);
    } else {
        points.truncate(count);
        points.extend(line.points.last());
    }
    Line {
        points,
        closed: line.closed,
    }
}
/// Cuts out loops where a path crosses itself.
fn without_loops(line: &mut Line) {
    let mut i = 0;
    while i + 3 < line.points.len() {
        let (a, b) = (line.points[i], line.points[i + 1]);
        // The last crossing removes the most at once.
        let hit = (i + 2..line.points.len() - 1).rev().find_map(|j| {
            let (c, d) = (line.points[j], line.points[j + 1]);
            let (rx, ry, sx, sy) = (b[0] - a[0], b[1] - a[1], d[0] - c[0], d[1] - c[1]);
            let cross = rx * sy - ry * sx;
            if cross.abs() < 1e-12 {
                return None;
            }
            let t = ((c[0] - a[0]) * sy - (c[1] - a[1]) * sx) / cross;
            let u = ((c[0] - a[0]) * ry - (c[1] - a[1]) * rx) / cross;
            ((0. ..=1.).contains(&t) && (0. ..=1.).contains(&u)).then(|| {
                let at = std::array::from_fn(|k| a[k] + (b[k] - a[k]) * t);
                (j, at)
            })
        });
        if let Some((j, at)) = hit {
            line.points.splice(i + 1..=j, [at]);
        }
        i += 1;
    }
}
/// The direction across a path at each of its points.
fn across(line: &Line) -> Vec<[f32; 2]> {
    let n = line.points.len();
    (0..n)
        .map(|i| {
            let step = |d: usize| {
                if line.closed {
                    line.points[(i + n + d - 1) % n]
                } else {
                    line.points[(i + d).saturating_sub(1).min(n - 1)]
                }
            };
            let (a, b) = (step(0), step(2));
            let d = apart(a, b).max(1e-9);
            [-(b[1] - a[1]) / d, (b[0] - a[0]) / d]
        })
        .collect()
}

fn paths(node: &Node<'_>) -> Option<Out> {
    let seed = node.seed();
    let output = node.spec.outputs[0].1;
    let line = match node.spec.name {
        "Path" => {
            let Setting::Points(points) = node.find("Points")? else {
                return None;
            };
            Line {
                points: on_ground(points, node.height("background")),
                closed: node.on("Closed Path"),
            }
        }
        "PathFromCsv" => Line {
            points: files::read_points(node.text("File"))?,
            closed: false,
        },
        "FindCutPath" => cut_path(node)?,
        "PathFind" => find_path(node)?,
        "PathDig" => return one("output", dig(node)?),
        "PathSDF" => {
            let path = node.path("path")?;
            let rails = Rails::new(path);
            return one(
                "sdf",
                node.make(|x, y| {
                    let d = rails.nearest(x, y).map_or(1., |b| b.0);
                    // Inside a closed path the distance is negative.
                    if path.closed && inside(&path.points, x, y) {
                        -d
                    } else {
                        d
                    }
                }),
            );
        }
        "PathToCloud" => return one("cloud", node.path("path")?.points.clone()),
        "PathToHeightmap" => {
            let path = node.path("path")?;
            let rails = Rails::new(path);
            let filled = node.on("filled");
            let thin = 1.2 / node.n as f32;
            return one(
                "heightmap",
                Field::generate(node.n, |x, y| {
                    rails.nearest(x, y).map_or(0., |(d, z, _)| {
                        if filled && inside(&path.points, x, y) {
                            z
                        } else {
                            z * (1. - ramp(thin * 0.5, thin * 1.5, d))
                        }
                    })
                }),
            );
        }
        "PathDecimate" => {
            let mut line = node.path("input")?.clone();
            let count = node.i("Point Count Target").max(2);
            while line.points.len() > count {
                // Drop the point whose loss changes the shape the least.
                let n = line.points.len();
                let range = if line.closed { 0..n } else { 1..n - 1 };
                let least = range.min_by(|&i, &j| {
                    let area = |i: usize| {
                        let [a, b, c] = [(i + n - 1) % n, i, (i + 1) % n].map(|k| line.points[k]);
                        ((b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1])).abs()
                    };
                    area(i).total_cmp(&area(j))
                });
                match least {
                    Some(i) => line.points.remove(i),
                    None => break,
                };
            }
            line
        }
        "PathFractalize" => {
            let mut line = node.path("input")?.clone();
            let (mut sigma, keep) = (node.f("Sigma"), node.f("Persistence"));
            let side = node.f("Orientation");
            let seed = node.f("Random Seed") as u32;
            for round in 0..node.i("Iterations").min(10) {
                let mut points = Vec::with_capacity(line.points.len() * 2);
                for (i, (a, b)) in line.segments().enumerate() {
                    let r = unit(hash(i as i32, round as i32, seed)) * 2. - 1.;
                    // To one side only, or to both.
                    let r = if side == 0. {
                        r
                    } else {
                        r.abs() * side.signum()
                    };
                    points.push(a);
                    points.push([
                        (a[0] + b[0]) / 2. - (b[1] - a[1]) * r * sigma,
                        (a[1] + b[1]) / 2. + (b[0] - a[0]) * r * sigma,
                        (a[2] + b[2]) / 2.,
                    ]);
                }
                if !line.closed {
                    points.extend(line.points.last());
                }
                line.points = points;
                sigma *= keep;
            }
            if node.on("Remove Geometric Loops") {
                without_loops(&mut line);
            }
            line
        }
        "PathInflate" => {
            let mut line = node.path("input")?.clone();
            if node.on("Enable Resampling") {
                line = resampled(&line, node.f("Step Size"));
            }
            let mut radius = node.f("Inflation Radius");
            // Outwards, whichever way the path goes round.
            let turn: f32 = line
                .segments()
                .map(|(a, b)| a[0] * b[1] - b[0] * a[1])
                .sum();
            if turn > 0. {
                radius = -radius;
            }
            let side = across(&line);
            for (p, d) in line.points.iter_mut().zip(side) {
                p[0] += d[0] * radius;
                p[1] += d[1] * radius;
            }
            line
        }
        "PathMeanderize" => {
            let line = node.path("input")?;
            let parts = node.i("Edge Divisions").max(1) * line.segments().count().max(1);
            let step = length(line) / parts as f32;
            let mut line = resampled(line, step);
            let (ratio, rough) = (node.f("Meander Ratio"), node.f("Noise Ratio"));
            for round in 0..node.i("Solver Iterations").min(60) {
                let side = across(&line);
                let n = line.points.len();
                let old = line.points.clone();
                for i in 0..n {
                    if !line.closed && (i == 0 || i == n - 1) {
                        continue;
                    }
                    // Bends grow outwards, and noise starts new ones.
                    let (a, b) = (old[(i + n - 1) % n], old[(i + 1) % n]);
                    let bend = ((old[i][0] - (a[0] + b[0]) / 2.) * side[i][0]
                        + (old[i][1] - (a[1] + b[1]) / 2.) * side[i][1])
                        / step.max(1e-6);
                    let push = bend * ratio * 1.6
                        + noise(i as f32 * 0.37, round as f32 * 0.1, seed) * rough * 0.4;
                    let push = push.clamp(-0.5, 0.5) * step;
                    line.points[i][0] += side[i][0] * push;
                    line.points[i][1] += side[i][1] * push;
                }
                // Even spacing keeps it from bunching up.
                line = averaged(&resampled(&line, step), 1, 0.35, 0.);
            }
            if node.on("Remove Geometric Loops") {
                without_loops(&mut line);
            }
            line
        }
        "PathResample" => {
            let mut line = node.path("input")?.clone();
            line.closed |= node.on("Close Path");
            let rate = node.i("Sampling Rate").clamp(1, 64);
            let mut line = curved(&line, node.pick("Interpolation"), rate);
            if node.on("Enable Decimation") {
                line = resampled(&line, node.f("Step Size"));
            }
            line
        }
        "PathShuffle" => {
            let line = node.path("input")?;
            Line {
                points: shuffled(node, &line.points),
                closed: line.closed,
            }
        }
        "PathSmooth" => averaged(
            node.path("input")?,
            node.i("navg").max(1),
            node.f("averaging_intensity"),
            node.f("inertia"),
        ),
        _ => return None,
    };
    one(output, line)
}

/// Every point moves towards the mean of its neighbours. With inertia it also follows how
/// the one before it moved.
fn averaged(line: &Line, reach: usize, amount: f32, inertia: f32) -> Line {
    let n = line.points.len();
    let mut out = line.clone();
    let mut last = [0f32; 3];
    for i in 0..n {
        if !line.closed && (i == 0 || i + 1 == n) {
            continue;
        }
        let (mut sum, mut count) = ([0f32; 3], 0.);
        for d in 0..=2 * reach {
            let k = if line.closed {
                (i + n * reach + d - reach) % n
            } else if i + d >= reach && i + d - reach < n {
                i + d - reach
            } else {
                continue;
            };
            for (s, v) in sum.iter_mut().zip(line.points[k]) {
                *s += v;
            }
            count += 1.;
        }
        for k in 0..3 {
            let step = (sum[k] / count - line.points[i][k]) * amount;
            last[k] = step * (1. - inertia) + last[k] * inertia;
            out.points[i][k] += last[k];
        }
    }
    out
}

/// Replaces corners with curves of `rate` points per edge.
fn curved(line: &Line, kind: usize, rate: usize) -> Line {
    let n = line.points.len();
    if n < 3 && kind != 0 {
        return curved(line, 0, rate);
    }
    let at = |i: i64| {
        if line.closed {
            line.points[i.rem_euclid(n as i64) as usize]
        } else {
            line.points[i.clamp(0, n as i64 - 1) as usize]
        }
    };
    let mix = |a: [f32; 3], b: [f32; 3], t: f32| -> [f32; 3] {
        std::array::from_fn(|k| a[k] + (b[k] - a[k]) * t)
    };
    let mut points = Vec::new();
    if kind == 4 {
        // One curve pulled by all the points at once.
        let control: Vec<_> = (0..n + usize::from(line.closed))
            .map(|i| at(i as i64))
            .collect();
        for s in 0..=(n - 1) * rate {
            let t = s as f32 / ((n - 1) * rate) as f32;
            let mut row = control.clone();
            while row.len() > 1 {
                row = row.windows(2).map(|w| mix(w[0], w[1], t)).collect();
            }
            points.push(row[0]);
        }
        return Line {
            points,
            closed: line.closed,
        };
    }
    for i in 0..line.segments().count() as i64 {
        let (p, a, b, q) = (at(i - 1), at(i), at(i + 1), at(i + 2));
        for s in 0..rate {
            let t = s as f32 / rate as f32;
            points.push(match kind {
                1 | 2 => {
                    // Handles along the line between the neighbours, longer for rounder.
                    let pull = if kind == 1 { 1. / 6. } else { 1. / 3. };
                    let c: [f32; 3] = std::array::from_fn(|k| a[k] + (b[k] - p[k]) * pull);
                    let d: [f32; 3] = std::array::from_fn(|k| b[k] - (q[k] - a[k]) * pull);
                    let (x, y, z) = (mix(a, c, t), mix(c, d, t), mix(d, b, t));
                    mix(mix(x, y, t), mix(y, z, t), t)
                }
                3 => std::array::from_fn(|k| {
                    let u = 1. - t;
                    (u.powi(3) * p[k]
                        + (3. * t.powi(3) - 6. * t * t + 4.) * a[k]
                        + (-3. * t.powi(3) + 3. * t * t + 3. * t + 1.) * b[k]
                        + t.powi(3) * q[k])
                        / 6.
                }),
                _ => mix(a, b, t),
            });
        }
    }
    if !line.closed {
        points.extend(line.points.last());
    }
    Line {
        points,
        closed: line.closed,
    }
}

/// From one side of the field to another, bending where the ground is low.
fn cut_path(node: &Node<'_>) -> Option<Line> {
    let h = node.height("input")?;
    let seed = node.seed();
    let (central, low, sinks) = (
        node.on("Favor Boundary Center"),
        node.on("Favor Lower Elevation"),
        node.on("Favor Sinks (Local Minima)"),
    );
    let (lo, hi) = h.range();
    let height = |x: f32, y: f32| (h.at(x, y) - lo) / (hi - lo).max(1e-6);
    let tries = node.i("Search Steps").max(1) as i32;
    let end = |side: usize, k: i32| {
        let place = |t: f32| match side {
            0 => [0., t],
            1 => [1., t],
            2 => [t, 0.],
            _ => [t, 1.],
        };
        (0..tries.max(8))
            .map(|i| 0.05 + 0.9 * unit(hash(i, k, seed)))
            .map(|t| {
                let [x, y] = place(t);
                let mut cost = 0.;
                if central {
                    cost += (t - 0.5).abs() * 2.;
                }
                if low {
                    cost += height(x, y) * 2.;
                }
                if sinks {
                    let near = [t - 0.03, t + 0.03].map(|t| {
                        let [x, y] = place(t);
                        height(x, y)
                    });
                    cost += (height(x, y) - near[0].min(near[1])) * 8.;
                }
                (cost, [x, y])
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|e| e.1)
    };
    let mut points = vec![
        end(node.pick("Start Boundary"), 1)?,
        end(node.pick("End Boundary"), 2)?,
    ];
    let radius = node.f("Midpoint Radius");
    let count = node.i("Samples").max(3);
    let mut round = 0;
    while points.len() < count {
        let mut next = Vec::with_capacity(points.len() * 2);
        for (i, w) in points.windows(2).enumerate() {
            let (a, b) = (w[0], w[1]);
            let d = (b[0] - a[0]).hypot(b[1] - a[1]);
            let middle = [(a[0] + b[0]) / 2., (a[1] + b[1]) / 2.];
            // The lowest of some places around the middle.
            let best = (0..tries)
                .map(|t| {
                    let r: [f32; 2] = random(t, (round * 1000 + i) as i32, seed);
                    let (s, c) = (r[0] * TAU).sin_cos();
                    let far = r[1].sqrt() * radius * d;
                    [middle[0] + c * far, middle[1] + s * far].map(|v| v.clamp(0., 1.))
                })
                .min_by(|a, b| height(a[0], a[1]).total_cmp(&height(b[0], b[1])))
                .unwrap_or(middle);
            next.push(a);
            next.push(best);
        }
        next.extend(points.last());
        points = next;
        round += 1;
    }
    let line = Line {
        points: points.iter().map(|&[x, y]| [x, y, h.at(x, y)]).collect(),
        closed: false,
    };
    Some(if node.on("Enable Path Smoothing") {
        averaged(&averaged(&line, 2, 0.8, 0.), 2, 0.8, 0.)
    } else {
        line
    })
}

/// The easiest way over the ground through the points of a path.
fn find_path(node: &Node<'_>) -> Option<Line> {
    let (h, stops) = (node.height("heightmap")?, node.path("waypoints")?);
    let coarse = node.i("downsampling").max(1);
    let size = (h.n / coarse).clamp(16, 512);
    let ground = h.resized(size);
    let closed: Vec<bool> = match node.height("mask nogo") {
        Some(mask) => mask.resized(size).data.iter().map(|&v| v > 0.5).collect(),
        None => vec![false; size * size],
    };
    let (steep, power) = (
        node.f("elevation_ratio"),
        node.f("distance_exponent").max(0.1),
    );
    let last = (size - 1) as f32;
    let cell = |p: [f32; 3]| {
        let [x, y] = [p[0], p[1]].map(|v| (v.clamp(0., 1.) * last).round() as usize);
        y * size + x
    };
    #[derive(PartialEq)]
    struct Next(f32, u32);
    impl Eq for Next {}
    impl PartialOrd for Next {
        fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
            Some(self.cmp(other))
        }
    }
    impl Ord for Next {
        fn cmp(&self, other: &Self) -> std::cmp::Ordering {
            other.0.total_cmp(&self.0).then(other.1.cmp(&self.1))
        }
    }
    let mut points: Points = Vec::new();
    for (a, b) in stops.segments() {
        let (from, to) = (cell(a), cell(b));
        let mut cost = vec![f32::MAX; size * size];
        let mut back = vec![from as u32; size * size];
        let mut queue = BinaryHeap::from([Next(0., from as u32)]);
        cost[from] = 0.;
        while let Some(Next(c, k)) = queue.pop() {
            let k = k as usize;
            if k == to {
                break;
            }
            if c > cost[k] {
                continue;
            }
            let (x, y) = ((k % size) as i64, (k / size) as i64);
            // Knight's moves too, so that ways need not follow eight directions.
            for (dx, dy) in (-2i64..=2).flat_map(|dy| (-2i64..=2).map(move |dx| (dx, dy))) {
                let (i, j) = (x + dx, y + dy);
                if (dx, dy) == (0, 0)
                    || dx.abs() == 2 && dy != 1 && dy != -1
                    || dy.abs() == 2 && dx != 1 && dx != -1
                    || i < 0
                    || j < 0
                    || i >= size as i64
                    || j >= size as i64
                {
                    continue;
                }
                let m = j as usize * size + i as usize;
                if closed[m] && m != to {
                    continue;
                }
                let d = ((dx * dx + dy * dy) as f32).sqrt();
                let climb = (ground.data[m] - ground.data[k]).abs() * last;
                let next = c + (d.powf(power) * (1. - steep) + climb * steep * 4.).max(1e-6);
                if next < cost[m] {
                    cost[m] = next;
                    back[m] = k as u32;
                    queue.push(Next(next, m as u32));
                }
            }
        }
        let mut way = vec![b];
        let mut k = to;
        while k != from && way.len() < size * size {
            k = back[k] as usize;
            let (x, y) = ((k % size) as f32 / last, (k / size) as f32 / last);
            way.push([x, y, 0.]);
        }
        way.push(a);
        way.dedup();
        way.reverse();
        points.extend(way);
    }
    points.dedup();
    let line = Line {
        points: on_ground(&points, Some(h)),
        closed: false,
    };
    Some(averaged(&line, 1, 0.7, 0.))
}

/// A trench along a path.
fn dig(node: &Node<'_>) -> Option<Field> {
    let (h, path) = (node.height("input")?, node.path("path")?);
    let (width, depth) = (node.f("width").max(1e-4), node.f("depth"));
    let (decay, flat) = (node.f("decay").max(1e-4), node.f("flattening_radius"));
    let mut line = resampled(path, 0.01);
    let calm = h.blurred(flat);
    line.points
        .iter_mut()
        .for_each(|p| p[2] = calm.at(p[0], p[1]));
    if node.on("force_downhill") && !line.points.is_empty() {
        // From its higher end the bed may never rise.
        if line.points[0][2] < line.points[line.points.len() - 1][2] {
            line.points.reverse();
        }
        for i in 1..line.points.len() {
            line.points[i][2] = line.points[i][2].min(line.points[i - 1][2]);
        }
    }
    let rails = Rails::new(&line);
    Some(h.each(|v, x, y| {
        let Some((d, z, _)) = rails.nearest(x, y) else {
            return v;
        };
        let share = 1. - ramp(width, width + decay, d);
        v + (z - depth - v) * share
    }))
}

/// Ground that falls away from a ridge line at a steady slope.
fn ridgelines(node: &Node<'_>) -> Option<Out> {
    let rails = Rails::new(node.path("path")?);
    let (slope, width) = (node.f("talus_global"), node.f("width"));
    let (low, k) = (node.f("vmin"), node.f("k_smoothing") * 0.5);
    one(
        "heightmap",
        node.make(|x, y| {
            let (d, z, _) = rails.nearest(x, y).unwrap_or((1., 0., [0.; 2]));
            smooth_max(z - (d - width).max(0.) * slope, low, k)
        }),
    )
}

/// Draws a line or points into rows of pixels, for the pictures on the cards.
pub fn coverage(n: usize, points: &[[f32; 3]], line: Option<&Line>, thick: f32) -> Vec<f32> {
    let rails = line.map(Rails::new);
    let near = (!points.is_empty()).then(|| Near::new(points));
    let last = (n - 1).max(1) as f32;
    parallel(n, |i, j| {
        let (x, y) = (i as f32 / last, j as f32 / last);
        let mut d = near.as_ref().map_or(9., |p| p.two(x, y)[0].0 - thick);
        if let Some((e, ..)) = rails.as_ref().and_then(|r| r.nearest(x, y)) {
            d = d.min(e - thick * 0.5);
        }
        (0.5 - d * last).clamp(0., 1.)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn triangles_cover_the_points() {
        // A grid of 5 by 5 points has 32 triangles between them.
        let points: Points = (0..25)
            .map(|i| [(i % 5) as f32 / 4., (i / 5) as f32 / 4., 0.])
            .collect();
        let area: f32 = triangles(&points)
            .iter()
            .map(|t| {
                let [a, b, c] = t.map(|i| points[i]);
                ((b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1])).abs() / 2.
            })
            .sum();
        assert!((area - 1.).abs() < 1e-3, "{area}");
    }

    #[test]
    fn a_resampled_path_keeps_its_ends() {
        let line = Line {
            points: vec![[0., 0., 0.], [1., 0., 1.], [1., 1., 0.]],
            closed: false,
        };
        let fine = resampled(&line, 0.1);
        assert_eq!(fine.points.len(), 21);
        assert_eq!(fine.points[0], line.points[0]);
        assert_eq!(fine.points[20], line.points[2]);
        assert!((length(&fine) - 2.).abs() < 1e-3);
        for kind in 0..5 {
            let curve = curved(&line, kind, 8);
            assert!(curve.points.iter().flatten().all(|v| v.is_finite()));
        }
    }

    #[test]
    fn loops_are_cut_out() {
        let mut line = Line {
            points: vec![
                [0., 0., 0.],
                [0.8, 0., 0.],
                [0.8, 0.5, 0.],
                [0.4, 0.5, 0.],
                [0.4, -0.5, 0.],
            ],
            closed: false,
        };
        without_loops(&mut line);
        assert_eq!(line.points.len(), 3);
        assert!((line.points[1][0] - 0.4).abs() < 1e-5);
    }
}
