//! Nodes that turn one or more heightmaps into another, value by value or neighbourhood by
//! neighbourhood.
use super::super::field::{Field, Value, parallel, ramp, smooth_max, smooth_min};
use super::super::noise::{hash, noise, unit};
use super::{Node, Out, contrast, direction, geometry, one, turned};
use std::f32::consts::TAU;

pub const BLEND_METHODS: [&str; 13] = [
    "add",
    "exclusion",
    "gradients",
    "maximum",
    "maximum_smooth",
    "minimum",
    "minimum_smooth",
    "multiply",
    "multiply_add",
    "negate",
    "overlay",
    "soft",
    "substract",
];

pub fn filter(node: &Node<'_>) -> Option<Out> {
    let n = node.n;
    let name = node.spec.name;
    let h = node.height(if name == "PostProcess" { "in" } else { "input" })?;
    let (lo, hi) = h.range();
    let span = (hi - lo).max(1e-6);
    let field = match name {
        "PostProcess" => return one("out", h.clone()),
        "Bulkify" => {
            let centre = node.place("center");
            let (amount, shape) = (node.f("amplitude"), node.pick("bulk_type"));
            let swell = node.make(|x, y| {
                let r = ((x - centre[0]).hypot(y - centre[1]) * 1.6).min(1.);
                match shape {
                    1 => (1. - r * r * (3. - 2. * r)).max(0.),
                    2 => (1. - r * r).sqrt(),
                    3 => (-r * r * 4.).exp(),
                    _ => 1. - r,
                }
            });
            h.zip(&swell, |v, s| v + s * amount)
        }
        "Falloff" => {
            let (strength, metric) = (node.f("strength"), node.pick("distance_function"));
            let dr = node.sampler("dr", 0.);
            h.each(|v, x, y| {
                let r = reach(metric, x, y) + dr(x, y);
                v - strength * r.max(0.).powi(2) * span
            })
        }
        "ZeroedEdges" => {
            let (power, metric) = (node.f("Falloff Exponent"), node.pick("Distance Function"));
            let dr = node.sampler("dr", 0.);
            h.each(|v, x, y| {
                let r = (reach(metric, x, y) + dr(x, y)).clamp(0., 1.);
                lo + (v - lo) * (1. - r.powf(power.max(0.05)))
            })
        }
        "SetBorders" => {
            let radius = node.f("radius").max(1e-4);
            let west = node.f("value_west");
            let same = node.on("unique_border_value");
            let side = |name| if same { west } else { node.f(name) };
            let (east, north, south) =
                (side("value_east"), side("value_north"), side("value_south"));
            h.each(|v, x, y| {
                let sides = [(x, west), (1. - x, east), (y, north), (1. - y, south)];
                let (mut sum, mut total, mut nearest) = (0., 0., f32::MAX);
                for (d, value) in sides {
                    let w = (1. - d / radius).max(0.).powi(2);
                    sum += value * w;
                    total += w;
                    nearest = nearest.min(d);
                }
                if total == 0. {
                    return v;
                }
                let t = ramp(0., radius, nearest);
                sum / total * (1. - t) + v * t
            })
        }

        "ProjectTalus" => {
            let slope = node.f("Slope") * span;
            project(h, node.i("Propagation Direction (D8)"), slope)
        }
        "SpectralEqualizer" => {
            let Some(super::Setting::Curve(weights)) = node.find("Band Weights") else {
                return one("output", h.clone());
            };
            let (small, large) = (node.f("Radius Min.").max(1e-3), node.f("Radius Max."));
            let large = large.max(small * 1.01);
            const BANDS: usize = 6;
            // Each band is what one blur takes away from the one before.
            let mut last = h.clone();
            let mut out = Field::constant(n, 0.);
            for band in 0..BANDS {
                let t = band as f32 / (BANDS - 1) as f32;
                let next = h.blurred(small * (large / small).powf(t));
                let w = weights[(t * (weights.len() - 1) as f32) as usize] * 2.;
                let detail = last.zip(&next, |a, b| (a - b) * w);
                out = out.zip(&detail, |a, b| a + b);
                last = next;
            }
            out.zip(&last, |a, b| a + b)
        }
        "FillTalus" => fill_talus(node, h),
        "Clamp" => {
            let (a, b) = node.range("Clamp");
            let (kmin, kmax) = (node.f("K Min") * 0.5, node.f("K Max") * 0.5);
            let kmin = if node.on("Smooth Min") { kmin } else { 0. };
            let kmax = if node.on("Smooth Max") { kmax } else { 0. };
            let out = h.map(|v| smooth_min(smooth_max(v, a, kmin), b, kmax));
            if node.on("Remap") {
                out.normalized()
            } else {
                out
            }
        }
        "ClampOblique" => {
            let (angle, centre) = (node.f("Angle"), node.place("Center"));
            let (slope, level) = (node.f("Slope"), node.f("Clamp Value"));
            let (k, above) = (node.f("Smoothing") * 0.5, node.on("Clamp Mode"));
            h.each(|v, x, y| {
                let plane = level + turned(x, y, centre, angle)[0] * slope;
                if above {
                    smooth_max(v, plane, k)
                } else {
                    smooth_min(v, plane, k)
                }
            })
        }
        "Remap" => {
            let (a, b) = node.range("remap");
            h.map(|v| a + (v - lo) / span * (b - a))
        }
        "Rescale" => {
            let k = node.f("scaling");
            let middle = if node.on("centered") { h.mean() } else { 0. };
            h.map(|v| middle + (v - middle) * k)
        }
        "ShiftElevation" => {
            let shift = node.f("shift");
            h.map(|v| v + shift)
        }
        "ExpandShrink" => {
            let radius = node.f("radius");
            let kernel = match node.kernel("kernel") {
                Some(kernel) => kernel.resized(17).normalized(),
                None => geometry::kernel(node.pick("kernel"), 17),
            };
            let shrink = node.on("shrink");
            let mut out = h.clone();
            for _ in 0..node.i("iterations") {
                out = weighted_extreme(&out, &kernel, radius, !shrink, span);
            }
            out
        }
        "Fold" => {
            let k = node.f("k") * span * 0.5;
            let mut out = h.clone();
            for _ in 0..node.i("iterations") {
                let (a, b) = out.range();
                let middle = (a + b) / 2.;
                out = out.map(|v| smooth_max(v - middle, middle - v, k));
            }
            out
        }
        "Equalize" => {
            let mut order: Vec<u32> = (0..h.data.len() as u32).collect();
            order.sort_unstable_by(|&a, &b| h.data[a as usize].total_cmp(&h.data[b as usize]));
            // Ranks alone make the heights even; a reference lends its own spread.
            let model = node.height("reference").map(|r| {
                let mut values = r.data.clone();
                values.sort_unstable_by(f32::total_cmp);
                values
            });
            let last = (order.len() - 1).max(1) as f32;
            let mut out = h.clone();
            for (rank, &k) in order.iter().enumerate() {
                let t = rank as f32 / last;
                out.data[k as usize] = match &model {
                    Some(values) => values[(t * (values.len() - 1) as f32) as usize],
                    None => lo + t * span,
                };
            }
            out
        }
        "Gain" => {
            let k = node.f("Gain Factor");
            h.map(|v| lo + contrast((v - lo) / span, k) * span)
        }
        "GammaCorrection" => {
            let k = node.f("Gamma Exponent").max(0.01);
            h.map(|v| lo + ((v - lo) / span).max(0.).powf(k) * span)
        }
        "GammaCorrectionLocal" => {
            // The same between the lowest and highest ground nearby.
            let (k, radius) = (node.f("Gamma Exponent").max(0.01), node.f("Radius"));
            let soft = node.f("Smoothing") * span;
            let low = h.extreme(radius, false, false).blurred(radius);
            let high = h.extreme(radius, true, false).blurred(radius);
            let data = parallel(n, |x, y| {
                let i = y * n + x;
                let (a, b) = (low.data[i], high.data[i].max(low.data[i]));
                let width = b - a + soft + 1e-6;
                let t = ((h.data[i] - a) / width).clamp(0., 1.);
                a + t.powf(k) * width
            });
            Field { n, data }
        }
        "Plateau" => {
            let (k, radius) = (node.f("factor").max(0.01), node.f("radius"));
            let low = h.extreme(radius, false, false).blurred(radius);
            let high = h.extreme(radius, true, false).blurred(radius);
            let data = parallel(n, |x, y| {
                let i = y * n + x;
                let (a, b) = (low.data[i], high.data[i]);
                let t = ((h.data[i] - a) / (b - a).max(1e-6)).clamp(0., 1.);
                // Pushed to the higher or lower flat, whichever is nearer.
                a + contrast(t, k) * (b - a)
            });
            Field { n, data }
        }
        "Recurve" => {
            let Some(super::Setting::Curve(curve)) = node.find("Curve") else {
                return one("output", h.clone());
            };
            let last = (curve.len() - 1) as f32;
            h.map(|v| {
                let t = ((v - lo) / span).clamp(0., 1.) * last;
                let i = (t as usize).min(curve.len() - 2);
                let value = curve[i] + (curve[i + 1] - curve[i]) * (t - i as f32);
                lo + value * span
            })
        }
        "RecurveKura" => {
            let (a, b) = (node.f("a").max(0.01), node.f("b").max(0.01));
            h.map(|v| {
                let t = ((v - lo) / span).clamp(0., 1.);
                lo + (1. - (1. - t.powf(a)).max(0.).powf(b)) * span
            })
        }
        "ReverseAboveThreshold" => {
            let (level, k) = (node.f("threshold_value"), node.f("scaling"));
            let width = node.f("transition_extent");
            let threshold = node.sampler("threshold", level);
            h.each(|v, x, y| {
                let level = threshold(x, y);
                let folded = level - (v - level) * k;
                let t = ramp(level, level + width.max(1e-4), v);
                v + (folded - v) * t
            })
        }
        "Saturate" => {
            let (a, b) = node.range("range");
            let k = node.f("k_smoothing") * 0.5;
            h.map(|v| {
                let t = smooth_min(smooth_max((v - lo) / span, a, k), b, k);
                lo + (t - a) / (b - a).max(1e-6) * span
            })
        }
        "DirectionalBlur" => {
            let (angle, radius) = (node.f("angle"), node.f("radius"));
            let count = node.i("steps").max(1) as i32;
            let turn = node.sampler("angle", 0.);
            h.each(|_, x, y| {
                let [c, s] = direction(angle + turn(x, y) * 360.);
                let (mut sum, mut total) = (0., 0.);
                for i in -count..=count {
                    let t = i as f32 / count as f32;
                    let w = 1. - t.abs() * 0.8;
                    sum += h.at(x + c * t * radius, y + s * t * radius) * w;
                    total += w;
                }
                sum / total
            })
        }
        "Laplace" => {
            let k = node.f("sigma") * 0.25;
            let mut out = h.clone();
            for _ in 0..node.i("iterations") {
                let old = out;
                let data = parallel(n, |x, y| {
                    let i = y * n + x;
                    let near = [
                        old.data[y * n + x.saturating_sub(1)],
                        old.data[y * n + (x + 1).min(n - 1)],
                        old.data[y.saturating_sub(1) * n + x],
                        old.data[(y + 1).min(n - 1) * n + x],
                    ];
                    old.data[i] + k * (near.iter().sum::<f32>() - 4. * old.data[i])
                });
                out = Field { n, data };
            }
            out
        }
        "Median3x3" => {
            // The setting only chose where Hesiod computes it; the result is the same.
            node.on("GPU");
            let data = parallel(n, |x, y| {
                let mut near = [0.; 9];
                for (k, v) in near.iter_mut().enumerate() {
                    let i = (x + k % 3).saturating_sub(1).min(n - 1);
                    let j = (y + k / 3).saturating_sub(1).min(n - 1);
                    *v = h.data[j * n + i];
                }
                near.sort_unstable_by(f32::total_cmp);
                near[4]
            });
            Field { n, data }
        }
        "SmoothCpulse" => h.blurred(node.f("Radius")),
        "SmoothFill" => {
            let k = node.f("k") * span;
            let out = h.zip(&h.blurred(node.f("Radius")), |a, b| smooth_max(a, b, k));
            let mut laid = out.zip(h, |a, b| a - b);
            if node.on("normalized_map") {
                laid = laid.normalized();
            }
            return Some(vec![("output", out.into()), ("deposition", laid.into())]);
        }
        "SmoothFillHoles" => h.zip(&h.blurred(node.f("radius")), f32::max),
        "SmoothFillSmearPeaks" => h.zip(&h.blurred(node.f("radius")), f32::min),
        _ => return None,
    };
    one("output", field)
}

/// 0 in the middle, 1 at the edge.
fn reach(metric: usize, x: f32, y: f32) -> f32 {
    let (u, v) = ((x * 2. - 1.).abs(), (y * 2. - 1.).abs());
    match metric {
        1 => (u + v) / 2.,
        2 => u.max(v),
        3 => (u.hypot(v) + u.max(v)) / 2.,
        _ => u.hypot(v),
    }
}

/// Every height casts a slope along one of the eight directions.
fn project(h: &Field, d8: usize, slope: f32) -> Field {
    let n = h.n;
    let (dx, dy) = super::super::field::EIGHT[d8 % 8];
    let fall = slope * (dx as f32).hypot(dy as f32) / n as f32;
    let mut out = h.clone();
    let order = |d: i64| -> Box<dyn Iterator<Item = usize>> {
        if d < 0 {
            Box::new((0..n).rev())
        } else {
            Box::new(0..n)
        }
    };
    for y in order(dy) {
        for x in order(dx) {
            let (i, j) = (x as i64 - dx, y as i64 - dy);
            if i >= 0 && j >= 0 && i < n as i64 && j < n as i64 {
                let from = out.data[j as usize * n + i as usize] - fall;
                let v = &mut out.data[y * n + x];
                *v = v.max(from);
            }
        }
    }
    out
}

/// Heights spread down from the highest ground at a steady slope, with some scatter.
fn fill_talus(node: &Node<'_>, h: &Field) -> Field {
    let n = h.n;
    let (slope, scatter, seed) = (node.f("slope"), node.f("noise_ratio"), node.seed());
    let passes = node.i("Radius Search").max(1);
    let mut out = match node.height("seed_mask") {
        Some(mask) => h.zip(mask, |v, m| v * m),
        None => h.clone(),
    };
    // Far jumps first and then nearer ones reach everywhere in a few passes.
    let mut jump = n / 2;
    while jump >= 1 {
        let old = out;
        let step = jump as i64;
        let data = parallel(n, |x, y| {
            let mut best = old.data[y * n + x];
            for (dx, dy) in super::super::field::EIGHT {
                let (i, j) = (x as i64 + dx * step, y as i64 + dy * step);
                if i < 0 || j < 0 || i >= n as i64 || j >= n as i64 {
                    continue;
                }
                let k = j as usize * n + i as usize;
                let r = unit(hash(k as i32, (y * n + x) as i32, seed)) - 0.5;
                let d = ((dx * dx + dy * dy) as f32).sqrt() * step as f32 / n as f32;
                best = best.max(old.data[k] - slope * d * (1. + r * scatter));
            }
            best
        });
        out = Field { n, data };
        jump /= 2;
    }
    for _ in 1..passes {
        let raised = project(&project(&out, 0, slope), 4, slope);
        out = project(&project(&raised, 2, slope), 6, slope);
    }
    out
}

/// The highest or lowest nearby value after taking off what the kernel leaves out.
fn weighted_extreme(h: &Field, kernel: &Field, radius: f32, highest: bool, span: f32) -> Field {
    let n = h.n;
    let far = (radius * n as f32).ceil();
    let last = (kernel.n - 1) as f32;
    let spots: Vec<(i64, i64, f32)> = (0..kernel.data.len())
        .filter_map(|k| {
            let (x, y) = ((k % kernel.n) as f32, (k / kernel.n) as f32);
            let w = kernel.data[k];
            (w > 0.001).then_some((
                ((x / last * 2. - 1.) * far).round() as i64,
                ((y / last * 2. - 1.) * far).round() as i64,
                (1. - w) * span,
            ))
        })
        .collect();
    let sign = if highest { 1. } else { -1. };
    let data = parallel(n, |x, y| {
        let mut best = h.data[y * n + x] * sign;
        for &(dx, dy, loss) in &spots {
            let i = (x as i64 + dx).clamp(0, n as i64 - 1) as usize;
            let j = (y as i64 + dy).clamp(0, n as i64 - 1) as usize;
            best = best.max(h.data[j * n + i] * sign - loss);
        }
        best * sign
    });
    Field { n, data }
}

pub fn math(node: &Node<'_>) -> Option<Out> {
    let name = node.spec.name;
    match name {
        "RadialDisplacementToXy" => {
            let (dr, centre) = (node.height("dr")?, node.place("center"));
            let soft = node.f("smoothing");
            let side = |k: usize| {
                dr.each(|v, x, y| {
                    let d = [x - centre[0], y - centre[1]];
                    v * d[k] / (d[0].hypot(d[1]) + soft).max(1e-6)
                })
            };
            return Some(vec![("dx", side(0).into()), ("dy", side(1).into())]);
        }
        "RotateDisplacement" => {
            let delta = node.height("delta")?;
            let [c, s] = direction(node.f("angle"));
            return Some(vec![
                ("dx", delta.map(|v| v * c).into()),
                ("dy", delta.map(|v| v * s).into()),
            ]);
        }
        "Lerp" => {
            let (mut a, mut b) = (node.height("a")?, node.height("b")?);
            if node.on("Swap Inputs") {
                std::mem::swap(&mut a, &mut b);
            }
            let k = node.f("Blend Factor 't' (a -> b)");
            let t = node.sampler("t", k);
            let change = b.zip(a, |b, a| b - a).each(|v, x, y| v * t(x, y));
            return one("output", a.zip(&change, |a, c| a + c));
        }
        _ => {}
    }
    let h = node.height("input")?;
    let field = match name {
        "Abs" => {
            let shift = node.f("vshift");
            h.map(|v| (v - shift).abs())
        }
        "AbsSmooth" => {
            let (mu, shift) = (node.f("mu"), node.f("vshift"));
            h.map(|v| ((v - shift).powi(2) + mu * mu).sqrt())
        }
        "Cos" => {
            let (f, phase) = (node.f("frequency"), node.f("phase_shift"));
            h.map(|v| (v * f + phase).cos())
        }
        "GaussianDecay" => {
            let sigma = node.f("sigma").max(1e-3);
            h.map(|v| (-0.5 * (v / sigma).powi(2)).exp())
        }
        "Inverse" => h.map(|v| -v),
        "Smoothstep" => {
            let order = node.pick("order");
            h.map(|v| {
                let t = v.clamp(0., 1.);
                match order {
                    1 => t * t * t * (t * (t * 6. - 15.) + 10.),
                    2 => t.powi(4) * (35. + t * (-84. + t * (70. - 20. * t))),
                    _ => t * t * (3. - 2. * t),
                }
            })
        }
        "ConvolveSVD" => convolve(h, node.kernel("kernel")?, node.i("rank").max(1)),
        "Gradient" => {
            let [dx, dy] = h.gradient();
            return Some(vec![("dx", dx.into()), ("dy", dy.into())]);
        }
        "GradientAngle" => {
            let [dx, dy] = h.blurred(node.f("smoothing_radius")).gradient();
            dx.zip(&dy, |x, y| (y.atan2(-x) / TAU).rem_euclid(1.))
        }
        "GradientNorm" => {
            let [dx, dy] = h.gradient();
            dx.zip(&dy, f32::hypot)
        }
        "GradientTalus" => {
            // The steepest way down to one of the eight neighbours.
            let n = h.n;
            let data = parallel(n, |x, y| {
                let k = y * n + x;
                super::super::field::neighbours(n, k)
                    .map(|m| {
                        let straight = m.abs_diff(k) == 1 || m.abs_diff(k) == n;
                        (h.data[k] - h.data[m]) * n as f32 * if straight { 1. } else { 0.707 }
                    })
                    .fold(0., f32::max)
            });
            Field { n, data }
        }
        _ => return None,
    };
    one("output", field)
}

/// Convolution with the sum of the kernel's `rank` strongest products of a column and a
/// row, found by power iteration.
fn convolve(h: &Field, kernel: &Field, rank: usize) -> Field {
    let (n, m) = (h.n, kernel.n);
    let mut rest = kernel.data.clone();
    let mut out = Field::constant(n, 0.);
    for _ in 0..rank.min(m) {
        let mut row = vec![1f32; m];
        let mut column = vec![0f32; m];
        for _ in 0..24 {
            for (j, c) in column.iter_mut().enumerate() {
                *c = (0..m).map(|i| rest[j * m + i] * row[i]).sum();
            }
            let length = column.iter().map(|v| v * v).sum::<f32>().sqrt();
            if length < 1e-9 {
                return out;
            }
            column.iter_mut().for_each(|v| *v /= length);
            for (i, r) in row.iter_mut().enumerate() {
                *r = (0..m).map(|j| rest[j * m + i] * column[j]).sum();
            }
        }
        for j in 0..m {
            for i in 0..m {
                rest[j * m + i] -= column[j] * row[i];
            }
        }
        let half = m as i64 / 2;
        let pass = |from: &[f32], weights: &[f32], down: bool| {
            parallel(n, |x, y| {
                let mut sum = 0.;
                for (k, w) in weights.iter().enumerate() {
                    let d = k as i64 - half;
                    let (i, j) = if down { (0, d) } else { (d, 0) };
                    let i = (x as i64 + i).clamp(0, n as i64 - 1) as usize;
                    let j = (y as i64 + j).clamp(0, n as i64 - 1) as usize;
                    sum += from[j * n + i] * w;
                }
                sum
            })
        };
        let data = pass(&pass(&h.data, &row, false), &column, true);
        out = out.zip(&Field { n, data }, |a, b| a + b);
    }
    out
}

/// Two heightmaps into one. `k` rounds the smooth methods and `radius` is how far the
/// gradient method looks.
fn blend(method: usize, a: &Field, b: &Field, k: f32, radius: f32) -> Field {
    if BLEND_METHODS[method.min(12)] == "gradients" {
        // Whichever is steeper nearby shows through.
        let (sa, sb) = (a.slope().blurred(radius), b.slope().blurred(radius));
        let share = sa.zip(&sb, |x, y| ramp(-0.5, 0.5, (y - x) / (x + y).max(1e-6)));
        let change = b.zip(a, |b, a| b - a).zip(&share, |c, s| c * s);
        return a.zip(&change, |a, c| a + c);
    }
    a.zip(b, |a, b| match method {
        0 => a + b,
        1 => a + b - 2. * a * b,
        3 => a.max(b),
        4 => smooth_max(a, b, k),
        5 => a.min(b),
        6 => smooth_min(a, b, k),
        7 => a * b,
        8 => a * (b + 1.),
        9 => 1. - (1. - a - b).abs(),
        10 if a < 0.5 => 2. * a * b,
        10 => 1. - 2. * (1. - a) * (1. - b),
        11 => (1. - a) * a * b + a * (1. - (1. - a) * (1. - b)),
        _ => a - b,
    })
}

pub fn operator(node: &Node<'_>) -> Option<Out> {
    let n = node.n;
    let field = match node.spec.name {
        "Blend" => {
            let (mut a, mut b) = (node.height("input 1"), node.height("input 2"));
            if node.on("swap_inputs") {
                std::mem::swap(&mut a, &mut b);
            }
            let (wa, wb) = (node.f("input1_weight"), node.f("input2_weight"));
            match (a, b) {
                (Some(a), Some(b)) => blend(
                    node.pick("Method"),
                    &a.map(|v| v * wa),
                    &b.map(|v| v * wb),
                    node.f("k"),
                    node.f("radius"),
                ),
                (a, b) => a.or(b)?.clone(),
            }
        }
        "Blend3" => {
            let mut inputs = [
                (node.height("input 1"), node.f("input1_weight")),
                (node.height("input 2"), node.f("input2_weight")),
                (node.height("input 3"), node.f("input3_weight")),
            ];
            if node.on("swap_inputs_12") {
                inputs.swap(0, 1);
            }
            if node.on("swap_inputs_23") {
                inputs.swap(1, 2);
            }
            let mut out: Option<Field> = None;
            let settings = [
                ("blending_method1", "k1", "radius1"),
                ("blending_method2", "k2", "radius2"),
            ];
            for (i, (field, weight)) in inputs.into_iter().enumerate() {
                let Some(field) = field else { continue };
                let next = field.map(|v| v * weight);
                out = Some(match out {
                    None => next,
                    Some(last) => {
                        let (method, k, radius) = settings[i.max(1) - 1];
                        blend(node.pick(method), &last, &next, node.f(k), node.f(radius))
                    }
                });
            }
            out?
        }
        "BlendPoissonBf" => {
            let (base, detail) = (node.height("input 1")?, node.height("input 2")?);
            let mask = match node.height("mask") {
                Some(mask) => mask.clone(),
                None => Field::generate(n, |x, y| ramp(0., 0.25, x.min(1. - x).min(y).min(1. - y))),
            };
            // Heights whose fall follows the steeper of the two inside the mask. The large
            // comes first and the detail after, so few rounds go far.
            let rounds = node.i("iterations").max(1);
            let mut out = base.resized(n.min(64));
            let mut size = out.n;
            loop {
                let [b, d, m] = [base, detail, &mask].map(|f| f.resized(size));
                let pull = |x: usize, y: usize, i: usize, j: usize| {
                    let (k, l) = (y * size + x, j * size + i);
                    let (p, q) = (b.data[k] - b.data[l], d.data[k] - d.data[l]);
                    p + (q - p) * m.data[k]
                };
                for _ in 0..rounds {
                    let old = out;
                    let data = parallel(size, |x, y| {
                        let k = y * size + x;
                        if x == 0 || y == 0 || x == size - 1 || y == size - 1 || m.data[k] <= 0. {
                            return b.data[k];
                        }
                        let near = [(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)];
                        near.iter()
                            .map(|&(i, j)| old.data[j * size + i] + pull(x, y, i, j))
                            .sum::<f32>()
                            / 4.
                    });
                    out = Field { n: size, data };
                }
                if size == n {
                    break;
                }
                // Carry the change up and take the detail from the larger size.
                let change = out.zip(&b, |a, b| a - b);
                size = (size * 2).min(n);
                let next = base.resized(size);
                out = next.zip(&change, |a, b| a + b);
            }
            out
        }
        "Mixer" => {
            let fields: Vec<&Field> = ["input 1", "input 2", "input 3", "input 4"]
                .into_iter()
                .filter_map(|name| node.height(name))
                .collect();
            let first = *fields.first()?;
            let gain = node.f("gain_factor").max(0.01);
            let t = node.sampler("t", 0.5);
            let last = (fields.len() - 1) as f32;
            first.each(|_, x, y| {
                let t = t(x, y).clamp(0., 1.) * last;
                let i = (t as usize).min(fields.len() - 1);
                let j = (i + 1).min(fields.len() - 1);
                let k = contrast(t - i as f32, gain);
                fields[i].at(x, y) * (1. - k) + fields[j].at(x, y) * k
            })
        }
        "Transfer" => {
            let (source, target) = (node.height("source")?, node.height("target")?);
            let (radius, amount) = (node.f("radius"), node.f("amplitude"));
            let detail = source.zip(&source.blurred(radius), |a, b| (a - b) * amount);
            let base = if node.on("target_prefiltering") {
                target.blurred(radius)
            } else {
                target.clone()
            };
            node.masked(target, base.zip(&detail, |a, b| a + b))
        }
        "QuiltingBlend" | "QuiltingExpand" | "QuiltingShuffle" => {
            let sources: Vec<&Field> = node
                .inputs
                .iter()
                .flatten()
                .filter_map(Value::height)
                .map(|f| &**f)
                .collect();
            let plan = Quilt::new(node, sources.first()?, sources.len());
            plan.field(&sources)
        }
        "MakePeriodic" | "MakePeriodicStitching" => {
            let h = node.height("input")?;
            let overlap = node.f("overlap").clamp(0.01, 0.5);
            if node.spec.name == "MakePeriodic" {
                let kind = node.pick("periodicity_type");
                let across = if kind == 2 {
                    h.clone()
                } else {
                    wrapped(h, overlap, false)
                };
                if kind == 1 {
                    across
                } else {
                    wrapped(&across, overlap, true)
                }
            } else {
                stitched(&stitched(h, overlap, false), overlap, true)
            }
        }
        "Rotate" => {
            let h = node.height("input")?;
            let angle = node.f("angle");
            let (s, c) = angle.to_radians().sin_cos();
            // Large enough that no corner of the turned field shows.
            let zoom = if node.on("zoom_in") {
                1. / (s.abs() + c.abs())
            } else {
                1.
            };
            h.each(|_, x, y| {
                let [u, v] = turned(x, y, [0.5, 0.5], angle).map(|v| v * zoom);
                h.at(0.5 + u, 0.5 + v)
            })
        }
        "Translate" => {
            let h = node.height("input")?;
            let to = node.place("center");
            let around = node.on("periodic");
            node.make(|x, y| look(h, x - to[0] + 0.5, y - to[1] + 0.5, around))
        }
        "Warp" => {
            let h = node.height("input")?;
            let (sx, sy) = (node.f("scaling.x"), node.f("scaling.y"));
            let (dx, dy) = (node.sampler("dx", 0.), node.sampler("dy", 0.));
            h.each(|_, x, y| h.at(x + dx(x, y) * sx, y + dy(x, y) * sy))
        }
        "Zoom" => {
            let h = node.height("input")?;
            let (centre, k) = (node.place("center"), node.f("zoom_factor").max(0.01));
            let around = node.on("periodic");
            let out = node.make(|x, y| {
                let [u, v] = [(x, 0), (y, 1)].map(|(p, i)| centre[i] + (p - centre[i]) / k);
                look(h, u, v, around)
            });
            if node.on("remap") {
                out.normalized()
            } else {
                out
            }
        }
        _ => return None,
    };
    one("output", field)
}

fn look(h: &Field, x: f32, y: f32, around: bool) -> f32 {
    if around {
        h.at(x.rem_euclid(1.), y.rem_euclid(1.))
    } else {
        h.at(x, y)
    }
}

/// Fades one side into the other so that opposite edges meet.
fn wrapped(h: &Field, overlap: f32, down: bool) -> Field {
    h.each(|v, x, y| {
        let t = if down { y } else { x };
        if t >= overlap {
            return v;
        }
        // The start fades in from what lies just past the end.
        let past = t + 1. - overlap;
        let w = ramp(0., overlap, t);
        let other = if down { h.at(x, past) } else { h.at(past, y) };
        let edge = if down { h.at(x, 1.) } else { h.at(1., y) };
        let seam = if down {
            h.at(x, 1. - overlap)
        } else {
            h.at(1. - overlap, y)
        };
        (edge + (other - seam) * w) * (1. - w) + v * w
    })
}
/// The same, but along the line where the two sides differ least.
fn stitched(h: &Field, overlap: f32, down: bool) -> Field {
    let n = h.n;
    let width = ((overlap * n as f32) as usize).clamp(2, n / 2);
    let at = |along: usize, across: usize| {
        if down {
            h.data[across * n + along]
        } else {
            h.data[along * n + across]
        }
    };
    let cost: Vec<Vec<f32>> = (0..n)
        .map(|k| {
            (0..width)
                .map(|t| (at(k, t) - at(k, n - width + t)).powi(2))
                .collect()
        })
        .collect();
    let cut = seam(&cost);
    let soft = (width as f32 / 8.).max(1.);
    let mut out = h.clone();
    for (k, &cut) in cut.iter().enumerate() {
        for t in 0..width {
            // Both edges get the same blend, so they meet.
            let w = ramp(-soft, soft, t as f32 - cut as f32);
            let (a, b) = (at(k, n - width + t), at(k, t));
            let v = a * (1. - w) + b * w;
            let (i, j) = if down {
                (t * n + k, (n - width + t) * n + k)
            } else {
                (k * n + t, k * n + n - width + t)
            };
            out.data[i] = v;
            // The far side keeps its own ground until the seam is near.
            let near = ramp(0., width as f32 * 0.5, t as f32);
            out.data[j] = a + (v - a) * near;
        }
    }
    // The last column is the first one again.
    for k in 0..n {
        let (first, last) = if down {
            (k, (n - 1) * n + k)
        } else {
            (k * n, k * n + n - 1)
        };
        out.data[last] = out.data[first];
    }
    out
}
/// The cheapest way from the first row to the last, moving at most one step aside.
fn seam(cost: &[Vec<f32>]) -> Vec<usize> {
    let width = cost[0].len();
    let mut total = cost.to_vec();
    for r in 1..cost.len() {
        for c in 0..width {
            let best = (c.saturating_sub(1)..=(c + 1).min(width - 1))
                .map(|k| total[r - 1][k])
                .fold(f32::MAX, f32::min);
            total[r][c] += best;
        }
    }
    let mut path = vec![0; cost.len()];
    let mut at = (0..width)
        .min_by(|&a, &b| total[cost.len() - 1][a].total_cmp(&total[cost.len() - 1][b]))
        .unwrap_or(0);
    for r in (0..cost.len()).rev() {
        path[r] = at;
        if r > 0 {
            at = (at.saturating_sub(1)..=(at + 1).min(width - 1))
                .min_by(|&a, &b| total[r - 1][a].total_cmp(&total[r - 1][b]))
                .unwrap_or(at);
        }
    }
    path
}

/// How patches of one field are laid out to make another. Made from a guide, it can be
/// applied to any number of layers.
pub struct Quilt {
    /// For each patch: which source, where from, and whether flipped or swapped.
    patches: Vec<(usize, f32, f32, [bool; 3])>,
    side: usize,
    /// Patch width and overlap, in widths of the source.
    width: f32,
    overlap: f32,
    soft: f32,
    scale: f32,
    n: usize,
}
impl Quilt {
    pub fn new(node: &Node<'_>, guide: &Field, sources: usize) -> Self {
        let width = node.f("patch_width").clamp(0.05, 0.9);
        let overlap = width * node.f("overlap").clamp(0.05, 0.9);
        let scale = node.f_or("expansion_ratio", 1.).max(1.);
        let step = width - overlap;
        let side = ((scale - overlap) / step).ceil().max(1.) as usize;
        let (flip, turn, swap) = (
            node.on("patch_flip"),
            node.on("patch_rotate"),
            node.on("patch_transpose"),
        );
        let seed = node.seed();
        let mut quilt = Self {
            patches: Vec::new(),
            side,
            width,
            overlap,
            soft: node.f("filter_width_ratio").clamp(0.01, 1.),
            scale,
            n: node.n,
        };
        // Each patch is the best of some random ones, judged where it covers the last ones.
        const TRIES: usize = 24;
        const CHECKS: usize = 10;
        for p in 0..side * side {
            let (px, py) = (p % side, p / side);
            let mut best = (f32::MAX, (0, 0., 0., [false; 3]));
            for t in 0..TRIES {
                let r = |k: i32| unit(hash((p * TRIES + t) as i32, k, seed));
                let room = 1. - width;
                let ways = [
                    (flip && r(4) < 0.5) ^ (turn && r(6) < 0.5),
                    (flip && r(5) < 0.5) ^ (turn && r(6) < 0.5),
                    swap && r(7) < 0.5,
                ];
                let patch = (
                    (r(3) * sources as f32) as usize,
                    r(1) * room,
                    r(2) * room,
                    ways,
                );
                let mut cost = 0.;
                for k in 0..CHECKS {
                    let along = (k as f32 + 0.5) / CHECKS as f32 * width;
                    for across in [0.25, 0.75].map(|v| v * overlap) {
                        for (there, neighbour, from) in [
                            (px > 0, p.wrapping_sub(1), (across, along)),
                            (py > 0, p.wrapping_sub(side), (along, across)),
                        ] {
                            if there {
                                let v = quilt.inside(patch, from.0, from.1);
                                let (u, w) = if neighbour + 1 == p {
                                    (from.0 + step, from.1)
                                } else {
                                    (from.0, from.1 + step)
                                };
                                let q = quilt.inside(quilt.patches[neighbour], u, w);
                                cost += (guide.at(v[0], v[1]) - guide.at(q[0], q[1])).powi(2);
                            }
                        }
                    }
                }
                if cost < best.0 {
                    best = (cost, patch);
                }
            }
            quilt.patches.push(best.1);
        }
        quilt
    }
    /// A place in the source from a place in a patch.
    fn inside(&self, patch: (usize, f32, f32, [bool; 3]), u: f32, v: f32) -> [f32; 2] {
        let (_, x, y, [flip_x, flip_y, swap]) = patch;
        let (u, v) = if swap { (v, u) } else { (u, v) };
        let u = if flip_x { self.width - u } else { u };
        let v = if flip_y { self.width - v } else { v };
        [x + u, y + v]
    }
    /// Lays the patches of any layer: `f` reads a source at a place.
    pub fn lay<const N: usize>(
        &self,
        f: impl Fn(usize, f32, f32) -> [f32; N] + Sync,
    ) -> Vec<[f32; N]>
    where
        [f32; N]: Default,
    {
        let step = self.width - self.overlap;
        let last = (self.n - 1).max(1) as f32;
        parallel(self.n, |i, j| {
            let (x, y) = (i as f32 / last * self.scale, j as f32 / last * self.scale);
            let find = |v: f32| ((v / step) as usize).min(self.side - 1);
            let (px, py) = (find(x), find(y));
            let (u, v) = (x - px as f32 * step, y - py as f32 * step);
            // The line between two patches wanders inside their overlap.
            let line = |t: f32, k: usize| {
                let bend = noise(t * 3. / self.width, k as f32 * 7.7, 91) * 0.3;
                self.overlap * (0.5 + bend)
            };
            let half = self.overlap * self.soft * 0.5;
            let share = |u: f32, line: f32, inner: bool| {
                // Both patches must be there across the whole change.
                let half = half.min(line).min(self.overlap - line);
                if inner {
                    ramp(line - half, line + half, u)
                } else {
                    1.
                }
            };
            let wx = share(u, line(y, px), px > 0);
            let wy = share(v, line(x, py + 50), py > 0);
            let mut out = [0.; N];
            for (dx, a) in [(0usize, wx), (1, 1. - wx)] {
                for (dy, b) in [(0usize, wy), (1, 1. - wy)] {
                    let w = a * b;
                    if w <= 0. {
                        continue;
                    }
                    let patch = self.patches[(py - dy) * self.side + px - dx];
                    let at = self.inside(patch, u + dx as f32 * step, v + dy as f32 * step);
                    let value = f(patch.0, at[0], at[1]);
                    for (o, v) in out.iter_mut().zip(value) {
                        *o += v * w;
                    }
                }
            }
            out
        })
    }
    pub fn field(&self, sources: &[&Field]) -> Field {
        let data = self.lay(|i, x, y| [sources[i.min(sources.len() - 1)].at(x, y)]);
        Field {
            n: self.n,
            data: data.into_iter().map(|[v]| v).collect(),
        }
    }
}

pub fn route(node: &Node<'_>) -> Option<Out> {
    let output = node.spec.outputs.first().map(|o| o.1);
    match node.spec.name {
        "Toggle" => {
            let name = if node.on("toggle") {
                "input B"
            } else {
                "input A"
            };
            one("output", node.height(name)?.clone())
        }
        "Compare" => {
            let (mut a, mut b) = (node.height("a")?, node.height("b")?);
            if node.on("Swap Inputs") {
                std::mem::swap(&mut a, &mut b);
            }
            let (u, v) = (node.f("X-cutslice Position"), node.f("Y-cutslice Position"));
            // `a` shows in two opposite quarters.
            one(
                "output",
                a.each(|h, x, y| if (x < u) == (y < v) { h } else { b.at(x, y) }),
            )
        }
        "Preview" | "Debug" => Some(Vec::new()),
        "Thru" if node.on("block_update") => Some(Vec::new()),
        // Broadcast and Thru hand on what they get. Receive gets the broadcast heightmap as
        // if it were linked to it.
        _ => one(
            output?,
            node.inputs
                .iter()
                .flatten()
                .find_map(Value::height)?
                .as_ref()
                .clone(),
        ),
    }
}
