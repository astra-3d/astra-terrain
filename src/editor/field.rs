//! Heightmaps and what nodes do to them. Everything here is Astra's own, written to give
//! the nodes something real to compute; it does not reproduce Hesiod's algorithms.
use super::noise::{hash, unit};
use std::collections::BinaryHeap;
use std::sync::Arc;

/// A square heightmap.
#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    pub n: usize,
    pub data: Vec<f32>,
}

/// A square picture with opacity.
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub n: usize,
    pub data: Vec<[f32; 4]>,
}
impl Picture {
    /// Computes every pixel from its place in the unit square, on every core.
    pub fn generate(n: usize, f: impl Fn(f32, f32) -> [f32; 4] + Sync) -> Self {
        let step = 1. / (n - 1).max(1) as f32;
        let data = parallel(n, |i, j| f(i as f32 * step, j as f32 * step));
        Self { n, data }
    }
    pub fn at(&self, x: f32, y: f32) -> [f32; 4] {
        let last = (self.n - 1) as f32;
        let (x, y) = (x.clamp(0., 1.) * last, y.clamp(0., 1.) * last);
        let (i, j) = (x as usize, y as usize);
        let (i1, j1) = ((i + 1).min(self.n - 1), (j + 1).min(self.n - 1));
        let (u, v) = (x - i as f32, y - j as f32);
        let g = |i: usize, j: usize| self.data[j * self.n + i];
        let (a, b, c, d) = (g(i, j), g(i1, j), g(i, j1), g(i1, j1));
        std::array::from_fn(|k| {
            (a[k] * (1. - u) + b[k] * u) * (1. - v) + (c[k] * (1. - u) + d[k] * u) * v
        })
    }
    /// One channel as a heightmap.
    pub fn channel(&self, k: usize) -> Field {
        Field {
            n: self.n,
            data: self.data.iter().map(|c| c[k]).collect(),
        }
    }
}

/// Points of a cloud or path: a place in the unit square and a value.
pub type Points = Vec<[f32; 3]>;
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Line {
    pub points: Points,
    pub closed: bool,
}
impl Line {
    /// Pairs of neighbouring points.
    pub fn segments(&self) -> impl Iterator<Item = ([f32; 3], [f32; 3])> + '_ {
        let n = self.points.len();
        let count = if n < 2 {
            0
        } else if self.closed {
            n
        } else {
            n - 1
        };
        (0..count).map(move |i| (self.points[i], self.points[(i + 1) % n]))
    }
}

/// What a node's output carries.
#[derive(Clone, Debug)]
pub enum Value {
    Height(Arc<Field>),
    Texture(Arc<Picture>),
    Cloud(Arc<Points>),
    Path(Arc<Line>),
    /// A small matrix of weights.
    Kernel(Arc<Field>),
    Vector(Arc<Vec<f32>>),
}
impl Value {
    pub fn height(&self) -> Option<&Arc<Field>> {
        match self {
            Value::Height(field) => Some(field),
            _ => None,
        }
    }
    /// Whether both are the same result, not merely equal.
    pub fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Value::Height(a), Value::Height(b)) | (Value::Kernel(a), Value::Kernel(b)) => {
                Arc::ptr_eq(a, b)
            }
            (Value::Texture(a), Value::Texture(b)) => Arc::ptr_eq(a, b),
            (Value::Cloud(a), Value::Cloud(b)) => Arc::ptr_eq(a, b),
            (Value::Path(a), Value::Path(b)) => Arc::ptr_eq(a, b),
            (Value::Vector(a), Value::Vector(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
}

/// Computes a square of values from column and row, on every core.
pub fn parallel<T: Clone + Default + Send>(
    n: usize,
    f: impl Fn(usize, usize) -> T + Sync,
) -> Vec<T> {
    let mut data = vec![T::default(); n * n];
    let threads = std::thread::available_parallelism().map_or(4, usize::from);
    let rows = n.div_ceil(threads).max(1);
    std::thread::scope(|scope| {
        for (band, chunk) in data.chunks_mut(rows * n).enumerate() {
            let f = &f;
            scope.spawn(move || {
                for (i, v) in chunk.iter_mut().enumerate() {
                    *v = f(i % n, i / n + band * rows);
                }
            });
        }
    });
    data
}

pub fn smooth(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}
/// From 0 at `a` to 1 at `b`, smoothly.
pub fn ramp(a: f32, b: f32, x: f32) -> f32 {
    if (b - a).abs() < 1e-9 {
        return if x < a { 0. } else { 1. };
    }
    smooth((x - a) / (b - a))
}
/// The larger of two, rounded off where they are closer than `k`.
pub fn smooth_max(a: f32, b: f32, k: f32) -> f32 {
    if k < 1e-6 {
        return a.max(b);
    }
    let h = (k - (a - b).abs()).max(0.) / k;
    a.max(b) + h * h * k * 0.25
}
pub fn smooth_min(a: f32, b: f32, k: f32) -> f32 {
    -smooth_max(-a, -b, k)
}

impl Field {
    /// Samples `f` over the unit square, on every core.
    pub fn generate(n: usize, f: impl Fn(f32, f32) -> f32 + Sync) -> Self {
        let step = 1. / (n - 1).max(1) as f32;
        let data = parallel(n, |i, j| f(i as f32 * step, j as f32 * step));
        Self { n, data }
    }
    pub fn constant(n: usize, v: f32) -> Self {
        Self {
            n,
            data: vec![v; n * n],
        }
    }
    /// `f` of every height and its place in the unit square.
    pub fn each(&self, f: impl Fn(f32, f32, f32) -> f32 + Sync) -> Self {
        let step = 1. / (self.n - 1).max(1) as f32;
        let data = parallel(self.n, |i, j| {
            f(self.data[j * self.n + i], i as f32 * step, j as f32 * step)
        });
        Self { n: self.n, data }
    }
    /// How heights change along x and y, per width of the field.
    pub fn gradient(&self) -> [Self; 2] {
        let (n, last) = (self.n, self.n - 1);
        let g = |x: usize, y: usize| self.data[y * n + x];
        let scale = last.max(1) as f32;
        let along = |f: &(dyn Fn(usize, usize) -> f32 + Sync)| Self {
            n,
            data: parallel(n, f),
        };
        [
            along(&|x, y| {
                let (a, b) = (x.saturating_sub(1), (x + 1).min(last));
                (g(b, y) - g(a, y)) * scale / (b - a).max(1) as f32
            }),
            along(&|x, y| {
                let (a, b) = (y.saturating_sub(1), (y + 1).min(last));
                (g(x, b) - g(x, a)) * scale / (b - a).max(1) as f32
            }),
        ]
    }
    pub fn mean(&self) -> f32 {
        (self.data.iter().map(|&v| f64::from(v)).sum::<f64>() / self.data.len().max(1) as f64)
            as f32
    }
    /// Curvature at a scale: positive where the ground bulges.
    pub fn bulge(&self, radius: f32) -> Self {
        let blurred = self.blurred(radius.max(1.5 / self.n as f32));
        self.zip(&blurred, |a, b| a - b)
    }
    /// The value a share of the field lies below.
    pub fn quantile(&self, share: f32) -> f32 {
        let step = (self.data.len() / 4096).max(1);
        let mut some: Vec<f32> = self.data.iter().copied().step_by(step).collect();
        some.sort_unstable_by(f32::total_cmp);
        some[((some.len() - 1) as f32 * share.clamp(0., 1.)) as usize]
    }
    /// Stretched so that all but `share` at either end fits into `0..=1`.
    pub fn saturated(&self, share: f32) -> Self {
        let (lo, hi) = (self.quantile(share), self.quantile(1. - share));
        if hi - lo < 1e-9 {
            return self.clone().normalized();
        }
        self.map(|v| ((v - lo) / (hi - lo)).clamp(0., 1.))
    }
    /// The highest (or lowest) value within a radius, in a disc or a square.
    pub fn extreme(&self, radius: f32, highest: bool, square: bool) -> Self {
        let n = self.n;
        let r = (radius * n as f32).round() as usize;
        if r == 0 {
            return self.clone();
        }
        let sign = if highest { 1. } else { -1. };
        let source: Vec<f32> = self.data.iter().map(|v| v * sign).collect();
        // One sliding maximum per width of the disc's rows.
        let slide = |half: usize| -> Vec<f32> {
            let mut out = vec![0.; n * n];
            let mut queue = std::collections::VecDeque::new();
            for (row, out) in source.chunks(n).zip(out.chunks_mut(n)) {
                queue.clear();
                for i in 0..n + half {
                    if i < n {
                        while queue.back().is_some_and(|&k: &usize| row[k] <= row[i]) {
                            queue.pop_back();
                        }
                        queue.push_back(i);
                    }
                    if i >= half {
                        while queue.front().is_some_and(|&k| k + half < i - half) {
                            queue.pop_front();
                        }
                        out[i - half] = row[queue[0]];
                    }
                }
            }
            out
        };
        let halves: Vec<usize> = (0..=r)
            .map(|d| {
                if square {
                    r
                } else {
                    ((r * r - d * d) as f32).sqrt() as usize
                }
            })
            .collect();
        let mut rows: Vec<(usize, Vec<f32>)> = Vec::new();
        std::thread::scope(|scope| {
            let mut widths = halves.clone();
            widths.dedup();
            let threads = std::thread::available_parallelism().map_or(4, usize::from);
            for part in widths.chunks(threads) {
                let jobs: Vec<_> = part
                    .iter()
                    .map(|&w| {
                        (
                            w,
                            scope.spawn({
                                let slide = &slide;
                                move || slide(w)
                            }),
                        )
                    })
                    .collect();
                rows.extend(
                    jobs.into_iter()
                        .map(|(w, job)| (w, job.join().expect("a sliding maximum"))),
                );
            }
        });
        let by_row: Vec<&Vec<f32>> = halves
            .iter()
            .map(|w| &rows.iter().find(|r| r.0 == *w).expect("computed above").1)
            .collect();
        let data = parallel(n, |i, j| {
            let mut best = f32::NEG_INFINITY;
            for (d, row) in by_row.iter().enumerate() {
                if j >= d {
                    best = best.max(row[(j - d) * n + i]);
                }
                if j + d < n {
                    best = best.max(row[(j + d) * n + i]);
                }
            }
            best * sign
        });
        Self { n, data }
    }
    /// Distance to the nearest place where `on` holds, in widths of the field.
    pub fn distance(&self, metric: usize, on: impl Fn(f32) -> bool) -> Self {
        let n = self.n;
        const FAR: f32 = 1e9;
        let mut d: Vec<f32> = self
            .data
            .iter()
            .map(|&v| if on(v) { 0. } else { FAR })
            .collect();
        if metric == 0 {
            for (stride, start) in [(1, n), (n, 1)] {
                let mut line = vec![0.; n];
                for k in 0..n {
                    for (i, v) in line.iter_mut().enumerate() {
                        *v = d[k * start + i * stride];
                    }
                    for (i, v) in lowest_parabola(&line, 1.).into_iter().enumerate() {
                        d[k * start + i * stride] = v;
                    }
                }
            }
            d.iter_mut().for_each(|v| *v = v.sqrt());
        } else {
            // Steps along the axes, and for the chessboard metric along diagonals too.
            let corner = if metric == 1 { 2. } else { 1. };
            let mut pass = |order: &mut dyn Iterator<Item = usize>, s: i64| {
                for k in order {
                    let (x, y) = ((k % n) as i64, (k / n) as i64);
                    for (dx, dy, w) in [(-s, 0, 1.), (0, -s, 1.), (-s, -s, corner), (s, -s, corner)]
                    {
                        let (i, j) = (x + dx, y + dy);
                        if i >= 0 && j >= 0 && i < n as i64 && j < n as i64 {
                            d[k] = d[k].min(d[j as usize * n + i as usize] + w);
                        }
                    }
                }
            };
            pass(&mut (0..n * n), 1);
            pass(&mut (0..n * n).rev(), -1);
        }
        let scale = 1. / n as f32;
        Self {
            n,
            data: d.into_iter().map(|v| (v * scale).min(2.)).collect(),
        }
    }
    /// Fills hollows up to where they would overflow, leaving a slight fall.
    pub fn filled(&self, fall: f32) -> Self {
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
        let n = self.n;
        let mut out = self.data.clone();
        let mut seen = vec![false; n * n];
        let mut queue = BinaryHeap::new();
        for k in 0..n {
            for m in [k, (n - 1) * n + k, k * n, k * n + n - 1] {
                if !std::mem::replace(&mut seen[m], true) {
                    queue.push(Next(out[m], m as u32));
                }
            }
        }
        while let Some(Next(level, k)) = queue.pop() {
            for m in neighbours(n, k as usize) {
                if !std::mem::replace(&mut seen[m], true) {
                    out[m] = out[m].max(level + fall);
                    queue.push(Next(out[m], m as u32));
                }
            }
        }
        Self { n, data: out }
    }
    /// Connected places where `on` holds: a number per place, 0 for none, and the size of
    /// each group.
    pub fn groups(&self, on: impl Fn(f32) -> bool) -> (Vec<u32>, Vec<usize>) {
        let n = self.n;
        let mut group = vec![0u32; n * n];
        let mut sizes = vec![0];
        let mut stack = Vec::new();
        for start in 0..n * n {
            if group[start] != 0 || !on(self.data[start]) {
                continue;
            }
            let number = sizes.len() as u32;
            let mut size = 0;
            group[start] = number;
            stack.push(start);
            while let Some(k) = stack.pop() {
                size += 1;
                for m in neighbours(n, k) {
                    if group[m] == 0 && on(self.data[m]) {
                        group[m] = number;
                        stack.push(m);
                    }
                }
            }
            sizes.push(size);
        }
        (group, sizes)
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
    /// Extra pull along a direction, in radians.
    pub bias: Option<f32>,
}
impl Erosion {
    /// Follows drops of water downhill, carrying soil. Returns the new heights, how much
    /// was removed and how much was laid down.
    pub fn run(&self, input: &Field, moisture: Option<&Field>) -> [Field; 3] {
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
        // Water that leaves over the border must not dig a trench on its way.
        let calm = |x: f32, y: f32| {
            let edge = x.min(y).min(width - x).min(width - y);
            ramp(0., 0.05, edge / width)
        };
        for drop in 0..drops {
            let r = hash(drop as i32, 7, self.seed);
            let mut x = 1. + unit(r) * (width - 3.);
            let mut y = 1. + unit(hash(drop as i32, 11, self.seed)) * (width - 3.);
            let rain = moisture.map_or(1., |m| m.at(x / width, y / width).max(0.));
            let (mut dx, mut dy, mut speed, mut water, mut soil) = (0f32, 0f32, 1f32, rain, 0f32);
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
                // Steep ground feeds the water far more than gentle ground.
                let hold = slope * slope.min(4.) * speed * water * self.capacity / (width * 2.6);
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
                } else {
                    let amount = ((hold - soil) * self.erosion * 4. * calm(x, y)).min(-fall);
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
        // Single drops leave scratches one cell wide, which water would have filled.
        let change = field(h).zip(input, |a, b| a - b).blurred(1.3 / width);
        [
            input.zip(&change, |a, c| a + c),
            field(removed),
            field(laid),
        ]
    }
}

/// The up to eight cells around `k`.
pub fn neighbours(n: usize, k: usize) -> impl Iterator<Item = usize> {
    let (x, y) = ((k % n) as i64, (k / n) as i64);
    EIGHT.iter().filter_map(move |&(dx, dy)| {
        let (i, j) = (x + dx, y + dy);
        (i >= 0 && j >= 0 && i < n as i64 && j < n as i64).then(|| j as usize * n + i as usize)
    })
}
/// The eight directions, counted from east against the clock on a map.
pub const EIGHT: [(i64, i64); 8] = [
    (1, 0),
    (1, -1),
    (0, -1),
    (-1, -1),
    (-1, 0),
    (-1, 1),
    (0, 1),
    (1, 1),
];

/// For every `i` the smallest `line[k] + a * (i - k)²`.
fn lowest_parabola(line: &[f32], a: f32) -> Vec<f32> {
    let n = line.len();
    let a = a.max(1e-12);
    let mut hull: Vec<(usize, f32)> = Vec::with_capacity(n);
    for q in 0..n {
        let mut start = f32::NEG_INFINITY;
        while let Some(&(p, from)) = hull.last() {
            let (qf, pf) = (q as f32, p as f32);
            let cross = ((line[q] - line[p]) / a + qf * qf - pf * pf) / (2. * (qf - pf));
            if cross > from {
                start = cross;
                break;
            }
            hull.pop();
        }
        hull.push((q, start));
    }
    let mut at = 0;
    (0..n)
        .map(|i| {
            while at + 1 < hull.len() && hull[at + 1].1 < i as f32 {
                at += 1;
            }
            let d = i as f32 - hull[at].0 as f32;
            line[hull[at].0] + a * d * d
        })
        .collect()
}

/// Rain over the field, passed on to every lower neighbour by the `spread`th power of the
/// fall. Returns the number of cells that drain through each cell.
pub fn drained(field: &Field, spread: f32) -> Vec<f32> {
    let n = field.n;
    let h = field.filled(1e-6).data;
    let mut order: Vec<u32> = (0..(n * n) as u32).collect();
    order.sort_unstable_by(|&a, &b| h[b as usize].total_cmp(&h[a as usize]));
    let mut area = vec![1f32; n * n];
    for &k in &order {
        let k = k as usize;
        let mut to = [(0usize, 0f32); 8];
        let (mut count, mut total) = (0, 0.);
        for m in neighbours(n, k) {
            let fall = h[k] - h[m];
            if fall > 0. {
                let straight = m.abs_diff(k) == 1 || m.abs_diff(k) == n;
                let slope = fall * n as f32 * if straight { 1. } else { 0.707 };
                let w = slope.powf(spread).max(1e-20);
                to[count] = (m, w);
                count += 1;
                total += w;
            }
        }
        for &(m, w) in &to[..count] {
            area[m] += area[k] * w / total;
        }
    }
    area
}
/// [`drained`] as `0..=1` on a log scale.
pub fn flow(field: &Field) -> Field {
    let n = field.n;
    let top = ((n * n) as f32).ln();
    Field {
        n,
        data: drained(field, 2.)
            .into_iter()
            .map(|a| a.ln() / top)
            .collect(),
    }
}

/// Lets slopes steeper than `limit` slide, first in the large and then in detail, so the
/// result does not depend on the resolution. `limit` is a slope per width of the field.
pub fn slide(field: &Field, limit: &Field, duration: f32) -> Field {
    let mut h = field.clone();
    let passes = (duration * 60.).round() as usize;
    if passes == 0 {
        return h;
    }
    let mut sizes: Vec<usize> = [128, 256, 512]
        .into_iter()
        .filter(|&s| s < field.n)
        .collect();
    sizes.push(field.n);
    for size in sizes {
        let small = size < field.n;
        let start = if small { h.resized(size) } else { h.clone() };
        let limits = limit.resized(size);
        // Fine passes move material only a cell at a time; the large ones did the work.
        let count = if size > 512 {
            passes.div_ceil(4)
        } else {
            passes
        };
        let mut now = start.data.clone();
        for _ in 0..count {
            let old = now;
            now = parallel(size, |x, y| {
                let k = y * size + x;
                let mut change = 0.;
                for (inside, m) in [
                    (x > 0, k.wrapping_sub(1)),
                    (x + 1 < size, k + 1),
                    (y > 0, k.wrapping_sub(size)),
                    (y + 1 < size, k + size),
                ] {
                    if inside {
                        let fall = old[m] - old[k];
                        let top = if fall > 0. { m } else { k };
                        let over = fall.abs() - limits.data[top] / size as f32;
                        change += over.max(0.).copysign(fall) * 0.2;
                    }
                }
                old[k] + change
            });
        }
        if small {
            let change = Field {
                n: size,
                data: now.iter().zip(&start.data).map(|(a, b)| a - b).collect(),
            };
            h = h.zip(&change, |a, b| a + b);
        } else {
            h.data = now;
        }
    }
    h
}
