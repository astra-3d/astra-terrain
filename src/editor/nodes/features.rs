//! What a terrain is like at each place: curvature, slope, valleys, regions.
use super::super::field::{Field, drained, ramp};
use super::super::noise::{hash, unit};
use super::{Node, Out, contrast, one};
use std::f32::consts::{PI, TAU};

pub const CURVATURES: [&str; 9] = [
    "mean",
    "gaussian",
    "maximal",
    "minimal",
    "profile",
    "plan",
    "ring",
    "shape index",
    "unsphericity",
];
pub const METRICS: [&str; 7] = [
    "rugosity",
    "ruggedness",
    "convexity",
    "relative elevation",
    "elevation range",
    "standard deviation",
    "surface ratio",
];
pub const MORPHOLOGY: [&str; 8] = [
    "dilation",
    "erosion",
    "opening",
    "closing",
    "gradient",
    "top hat",
    "black hat",
    "border",
];

pub fn compute(node: &Node<'_>) -> Option<Out> {
    let n = node.n;
    let name = node.spec.name;
    match name {
        "KmeansClustering2" | "KmeansClustering3" => return clusters(node),
        "CombineMask" => {
            let (mut a, mut b) = (node.height("input 1")?, node.height("input 2")?);
            if node.on("swap_inputs") {
                std::mem::swap(&mut a, &mut b);
            }
            let method = node.pick("method");
            return one(
                "output",
                a.zip(b, |a, b| match method {
                    1 => a.min(b),
                    // What is in the first but not in the second.
                    2 => a.min(1. - b),
                    _ => a.max(b),
                }),
            );
        }
        "SelectTransitions" => {
            let (a, b) = (node.height("input 1")?, node.height("input 2")?);
            let blend = node.height("blend")?;
            // A blend is a transition where it equals neither of its sources.
            let away = blend.zip(a, |v, a| (v - a).abs());
            let other = blend.zip(b, |v, b| (v - b).abs());
            return one("output", away.zip(&other, |a, b| ramp(0., 0.01, a.min(b))));
        }
        _ => {}
    }
    let h = node.height("input")?;
    let (lo, hi) = h.range();
    let span = (hi - lo).max(1e-6);
    let level = |t: f32| lo + t * span;
    let output = node.spec.outputs[0].1;
    let field = match name {
        "Curvatures" => {
            node.on("Approx. Algo.");
            let kind = node.pick("Curvature Type");
            let radius = node.f("Radius");
            let map = if node.on("Approx. Algo.") && matches!(kind, 0 | 2 | 3) {
                // The mean curvature is about how far the ground stands over its blur.
                h.bulge(radius)
            } else {
                curvature(&h.blurred(radius), kind)
            };
            kept(map, node.pick("Values Kept"), node.f("Saturation Ratio"))
        }
        "LocalMetrics" => {
            let radius = node.f("Radius").max(1.5 / n as f32);
            let share = node.f("Saturation Ratio") * 0.2;
            local(h, node.pick("Local Metric"), radius).saturated(share)
        }
        "MorphologicalOperators" => {
            let radius = node.f("radius");
            let up = |f: &Field| f.extreme(radius, true, false);
            let down = |f: &Field| f.extreme(radius, false, false);
            let sub = |a: &Field, b: &Field| a.zip(b, |a, b| a - b);
            let out = match node.pick("Operator") {
                1 => down(h),
                2 => up(&down(h)),
                3 => down(&up(h)),
                4 => sub(&up(h), &down(h)),
                5 => sub(h, &up(&down(h))),
                6 => sub(&down(&up(h)), h),
                7 => sub(h, &down(h)),
                _ => up(h),
            };
            let share = node.f("Saturation Ratio");
            if share > 0. {
                out.saturated(share * 0.2)
            } else {
                out
            }
        }
        "Rugosity" => {
            let out = local(h, 0, node.f("radius").max(1.5 / n as f32));
            if node.on("clamp_max") {
                let top = node.f("vc_max") * out.range().1;
                out.map(|v| v.min(top))
            } else {
                out
            }
        }
        "SelectSoilFlow" => {
            let power = node.f("Flow Distrib. Exponent").max(0.1);
            let (flow, steep) = (node.f("Flow Weight"), node.f("Gradient Weight"));
            let water = rivers(h, power, node.f("Clipping Ratio"));
            let slope = h.blurred(node.f("Gradient Radius")).slope();
            let talus = node.f("Ref. Talus").max(1e-3);
            let total = (flow + steep).max(1e-6);
            water.zip(&slope, |w, s| {
                (w * flow + (s / talus).min(1.) * steep) / total
            })
        }
        "SelectSoilRocks" => {
            let count = node.i("Sampling Steps").clamp(1, 24);
            let (small, large) = (node.f("Min Radius").max(1e-3), node.f("Max Radius"));
            let large = large.max(small);
            let (mode, limit) = (node.pick("Clamp Mode"), node.f("Clamp Limit").max(1e-3));
            let influence = node.f("Smaller-Scale Influence");
            let mut sum = Field::constant(n, 0.);
            let mut total = 0.;
            for i in 0..count {
                let t = i as f32 / (count - 1).max(1) as f32;
                let map = h.bulge(small * (large / small).powf(t));
                let size = map.data.iter().map(|v| v.abs()).sum::<f32>() / (n * n) as f32;
                let w = influence.powf(t * 3.);
                let map = map.map(|v| one_side(v / size.max(1e-9) * 0.25, mode, limit) * w);
                sum = sum.zip(&map, |a, b| a + b);
                total += w;
            }
            let (top, soft) = (
                node.f("Saturation Limit").max(1e-3),
                node.f("Saturation Smoothing"),
            );
            sum.map(|v| {
                let v = v / total / top;
                let bent = v.tanh();
                v.clamp(0., 1.) + (bent - v.clamp(0., 1.)) * soft
            })
        }
        "SelectSoilWeathered" => {
            let limit = node.f("Curvature Clamp Limit").max(1e-3);
            let bend = h.bulge(node.f("Curvature Radius"));
            let size = bend.data.iter().map(|v| v.abs()).sum::<f32>() / (n * n) as f32;
            let mode = node.pick("Curvature Clamp Mode");
            let slope = h.blurred(node.f("Gradient Radius")).slope().normalized();
            let (a, b) = (node.f("Curvature Weight"), node.f("Gradient Weight"));
            let gain = node.f("Gradient Gain").max(0.01);
            bend.zip(&slope, |c, s| {
                let c = one_side(c / size.max(1e-9) * 0.25, mode, limit) / limit;
                c * a + (1. - contrast(s, gain)) * b
            })
            .normalized()
        }
        "ValleyWidth" => {
            let bend = h.bulge(node.f("radius").max(1.5 / n as f32));
            let sign = if node.on("ridge_select") { 1. } else { -1. };
            // Distance from the slopes, spread over the whole width of each valley.
            let inside = bend.map(|v| if v * sign > 0. { 1. } else { 0. });
            let wide = inside.distance(0, |v| v < 0.5);
            wide.extreme(wide.range().1.min(0.1), true, false)
                .zip(&inside, |a, b| a * b)
                .normalized()
        }
        "ScanMask" => {
            let (light, gain) = (node.f("brightness"), node.f("contrast"));
            let out = h.map(|v| ((v - 0.5) * (1. + gain * 9.) + light).clamp(0., 1.));
            if node.on("remap") {
                out.normalized()
            } else {
                out
            }
        }
        "AreaRemove" => {
            let least = PI * (node.f("Minimum Radius") * n as f32).powi(2);
            let empty = node.f("Background Value");
            let (group, sizes) = h.groups(|v| v > level(0.5));
            Field {
                n,
                data: (0..n * n)
                    .map(|k| {
                        let g = group[k] as usize;
                        if g > 0 && sizes[g] as f32 >= least {
                            h.data[k]
                        } else {
                            empty
                        }
                    })
                    .collect(),
            }
        }
        "DistanceTransform" => {
            let limit = level(node.f("threshold"));
            let inverse = node.on("reverse_input");
            h.distance(node.pick("transform_type"), |v| (v > limit) != inverse)
        }
        "MakeBinary" => {
            let limit = level(node.f("threshold"));
            h.map(|v| if v > limit { 1. } else { 0. })
        }
        "Skeleton" => skeleton(h, level(node.f("threshold"))),
        "RelativeDistanceFromSkeleton" => {
            let limit = level(node.f("threshold"));
            let bones = skeleton(h, limit).distance(0, |v| v > 0.5);
            let edge = h.distance(0, |v| v <= limit);
            let far = node.f("search_radius").max(1e-3);
            // 1 on the middle line, 0 at the edge of the shape.
            bones.zip(&edge, |b, e| {
                if e <= 0. {
                    0.
                } else {
                    e.min(far) / (e.min(far) + b.min(far))
                }
            })
        }
        "SelectAngle" => {
            let [dx, dy] = h.blurred(node.f("radius")).gradient();
            let (angle, sigma) = (node.f("angle").to_radians(), node.f("sigma").max(1e-3) * PI);
            dx.zip(&dy, |x, y| {
                let d = (y.atan2(-x) - angle).rem_euclid(TAU);
                let d = d.min(TAU - d);
                (-0.5 * (d / sigma).powi(2)).exp()
            })
        }
        "SelectBlobLog" => {
            let radius = node.f("radius").max(1.5 / n as f32);
            // Two blurs apart make the Mexican hat that answers to round spots.
            h.blurred(radius)
                .zip(&h.blurred(radius * 1.6), |a, b| (a - b).abs())
                .normalized()
        }
        "SelectCavities" => {
            let radius = node.f("Selection Scale").max(1.5 / n as f32);
            let from = if node.on("Enable Smoothing") {
                h.blurred(radius * 0.5)
            } else {
                h.clone()
            };
            from.zip(&h.blurred(radius), |a, b| (b - a).max(0.))
                .saturated(0.01)
        }
        "SelectGt" => {
            let limit = node.f("value");
            h.map(|v| if v > limit { 1. } else { 0. })
        }
        "SelectInterval" => {
            let (a, b) = (node.f("value1"), node.f("value2"));
            h.map(|v| {
                if v >= a.min(b) && v <= a.max(b) {
                    1.
                } else {
                    0.
                }
            })
        }
        "SelectInwardOutward" => {
            let centre = node.place("center");
            let [dx, dy] = h.gradient();
            h.each(|_, x, y| {
                let (u, v) = (x - centre[0], y - centre[1]);
                let (a, b) = (dx.at(x, y), dy.at(x, y));
                let length = u.hypot(v) * a.hypot(b);
                0.5 + 0.5 * (u * a + v * b) / length.max(1e-9)
            })
        }
        "SelectMidrange" => {
            let gain = node.f("gain").max(0.01);
            h.map(|v| contrast(1. - ((v - lo) / span * 2. - 1.).abs(), gain))
        }
        "SelectMultiband3" => {
            let (a, b) = (level(node.f("ratio1")), level(node.f("ratio2")));
            let soft = node.f("overlap") * span * 0.5;
            return Some(vec![
                ("low", h.map(|v| 1. - ramp(a - soft, a + soft, v)).into()),
                (
                    "mid",
                    h.map(|v| ramp(a - soft, a + soft, v) * (1. - ramp(b - soft, b + soft, v)))
                        .into(),
                ),
                ("high", h.map(|v| ramp(b - soft, b + soft, v)).into()),
            ]);
        }
        "SelectPulse" => {
            let (value, sigma) = (node.f("value"), node.f("sigma").max(1e-3));
            h.map(|v| (-0.5 * ((v - value) / sigma).powi(2)).exp())
        }
        "SelectRivers" => {
            let talus = node.f("talus_ref").max(1e-3);
            let water = rivers(h, 1.5, node.f("clipping_ratio"));
            let slope = h.slope();
            // Water on flat ground spreads and shows less.
            water.zip(&slope, |w, s| w * (s / talus).min(1.).sqrt())
        }
        "SelectSlope" => h.blurred(node.f("radius")).slope().normalized(),
        "SelectValley" => {
            let sign = if node.on("ridge_select") { 1. } else { -1. };
            h.bulge(node.f("radius").max(1.5 / n as f32))
                .map(|v| (v * sign).max(0.))
                .saturated(0.005)
        }
        _ => return None,
    };
    one(output, field)
}

fn one_side(v: f32, mode: usize, limit: f32) -> f32 {
    match mode {
        1 => (-v).clamp(0., limit),
        2 => v.clamp(0., limit),
        _ => v.abs().min(limit),
    }
}

/// All values, or those of one sign, with the extremes cut off.
fn kept(map: Field, mode: usize, share: f32) -> Field {
    match mode {
        1 => map.map(|v| (-v).max(0.)),
        2 => map.map(|v| v.max(0.)),
        _ => map,
    }
    .saturated(share * 0.2)
}

/// From the first and second derivatives of the ground.
fn curvature(h: &Field, kind: usize) -> Field {
    let [p, q] = h.gradient();
    let ([r, s], [_, t]) = (p.gradient(), q.gradient());
    let data = (0..h.data.len())
        .map(|i| {
            let (p, q, r, s, t) = (p.data[i], q.data[i], r.data[i], s.data[i], t.data[i]);
            let g = p * p + q * q;
            let w = 1. + g;
            // Positive where the ground bulges upwards.
            let mean = -((1. + q * q) * r - 2. * p * q * s + (1. + p * p) * t) / (2. * w.powf(1.5));
            let gauss = (r * t - s * s) / (w * w);
            let spread = (mean * mean - gauss).max(0.).sqrt();
            match kind {
                1 => gauss,
                2 => mean + spread,
                3 => mean - spread,
                4 => -(p * p * r + 2. * p * q * s + q * q * t) / (g * w.powf(1.5)).max(1e-6),
                5 => -(q * q * r - 2. * p * q * s + p * p * t) / (g * w.sqrt()).max(1e-6),
                6 => {
                    let v = (p * p - q * q) * s - p * q * (r - t);
                    (v / (g * w).max(1e-6)).powi(2)
                }
                7 => (mean / spread.max(1e-6)).atan() * 2. / PI,
                8 => spread,
                _ => mean,
            }
        })
        .collect();
    Field { n: h.n, data }
}

/// Measures of the ground within a radius.
fn local(h: &Field, kind: usize, radius: f32) -> Field {
    let mean = h.blurred(radius);
    let spread = || {
        let square = h.zip(&mean, |a, b| (a - b).powi(2)).blurred(radius);
        square.map(|v| v.max(0.).sqrt())
    };
    match kind {
        0 => {
            // How lopsided heights lie around their mean.
            let cube = h.zip(&mean, |a, b| (a - b).powi(3)).blurred(radius);
            cube.zip(&spread(), |c, s| (c / s.powi(3).max(1e-9)).abs().min(10.))
        }
        1 => h
            .slope()
            .map(|v| v * v)
            .blurred(radius)
            .map(|v| v.max(0.).sqrt() * radius),
        2 => h.zip(&mean, |a, b| a - b),
        3 => {
            let (low, high) = (
                h.extreme(radius, false, false),
                h.extreme(radius, true, false),
            );
            let data = (0..h.data.len())
                .map(|i| (h.data[i] - low.data[i]) / (high.data[i] - low.data[i]).max(1e-6))
                .collect();
            Field { n: h.n, data }
        }
        4 => h
            .extreme(radius, true, false)
            .zip(&h.extreme(radius, false, false), |a, b| a - b),
        5 => spread(),
        _ => h.slope().map(|v| (1. + v * v).sqrt()).blurred(radius),
    }
}

/// Where much water passes, from 0 below the clipped share to 1.
fn rivers(h: &Field, spread: f32, clip: f32) -> Field {
    let size = h.n.min(1024);
    let area = drained(&h.resized(size), spread * 2.);
    let log = Field {
        n: size,
        data: area.iter().map(|a| a.ln()).collect(),
    };
    let top = log.range().1;
    let low = top * clip.clamp(0., 0.99);
    let out = log.map(|v| ((v - low) / (top - low).max(1e-6)).clamp(0., 1.));
    if size == h.n { out } else { out.resized(h.n) }
}

/// Peels a shape from outside until only its middle lines are left.
fn skeleton(h: &Field, limit: f32) -> Field {
    let n = h.n;
    let mut on: Vec<bool> = h.data.iter().map(|&v| v > limit).collect();
    let around = |on: &[bool], k: usize| -> [bool; 8] {
        let (x, y) = ((k % n) as i64, (k / n) as i64);
        // Clockwise from the north.
        [
            (0, -1),
            (1, -1),
            (1, 0),
            (1, 1),
            (0, 1),
            (-1, 1),
            (-1, 0),
            (-1, -1),
        ]
        .map(|(dx, dy)| {
            let (i, j) = (x + dx, y + dy);
            i >= 0 && j >= 0 && i < n as i64 && j < n as i64 && on[j as usize * n + i as usize]
        })
    };
    let mut border: Vec<usize> = (0..n * n).filter(|&k| on[k]).collect();
    loop {
        let mut changed = false;
        for half in 0..2 {
            let gone: Vec<usize> = border
                .iter()
                .copied()
                .filter(|&k| on[k])
                .filter(|&k| {
                    let p = around(&on, k);
                    let count = p.iter().filter(|&&v| v).count();
                    let turns = (0..8).filter(|&i| !p[i] && p[(i + 1) % 8]).count();
                    let sides = if half == 0 {
                        !(p[0] && p[2] && p[4]) && !(p[2] && p[4] && p[6])
                    } else {
                        !(p[0] && p[2] && p[6]) && !(p[0] && p[4] && p[6])
                    };
                    (2..=6).contains(&count) && turns == 1 && sides
                })
                .collect();
            changed |= !gone.is_empty();
            for k in gone {
                on[k] = false;
            }
        }
        border.retain(|&k| on[k]);
        if !changed {
            break;
        }
    }
    Field {
        n,
        data: on.into_iter().map(|v| if v { 1. } else { 0. }).collect(),
    }
}

/// Groups places whose features are alike.
fn clusters(node: &Node<'_>) -> Option<Out> {
    let n = node.n;
    let mut features = Vec::new();
    for (input, weight) in [
        ("feature 1", "weights.x"),
        ("feature 2", "weights.y"),
        ("feature 3", "weights.z"),
    ] {
        if !node.spec.inputs.iter().any(|i| i.1 == input) {
            continue;
        }
        let field = node.height(input)?.resized(n);
        let field = if node.on("normalize_inputs") {
            field.normalized()
        } else {
            field
        };
        let w = node.f(weight);
        features.push(field.map(|v| v * w));
    }
    let place = |k: usize| -> [f32; 3] {
        std::array::from_fn(|i| features.get(i).map_or(0., |f| f.data[k]))
    };
    let apart = |a: [f32; 3], b: [f32; 3]| (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f32>();
    let (count, seed) = (node.i("nclusters").clamp(1, 32), node.seed());
    let some: Vec<[f32; 3]> = (0..4096)
        .map(|i| place(hash(i, 3, seed) as usize % (n * n)))
        .collect();
    // Start far apart: each next centre is likely where the others are not.
    let mut centres = vec![some[0]];
    while centres.len() < count {
        let far: Vec<f32> = some
            .iter()
            .map(|&p| {
                centres
                    .iter()
                    .map(|&c| apart(p, c))
                    .fold(f32::MAX, f32::min)
            })
            .collect();
        let mut pick = unit(hash(centres.len() as i32, 8, seed)) * far.iter().sum::<f32>();
        let next = far.iter().position(|d| {
            pick -= d;
            pick <= 0.
        });
        centres.push(some[next.unwrap_or(0)]);
    }
    let nearest = |p: [f32; 3], centres: &[[f32; 3]]| {
        (0..centres.len())
            .min_by(|&a, &b| apart(p, centres[a]).total_cmp(&apart(p, centres[b])))
            .unwrap_or(0)
    };
    for _ in 0..30 {
        let mut sums = vec![([0f32; 3], 0f32); count];
        for &p in &some {
            let (sum, number) = &mut sums[nearest(p, &centres)];
            for i in 0..3 {
                sum[i] += p[i];
            }
            *number += 1.;
        }
        for (centre, (sum, number)) in centres.iter_mut().zip(sums) {
            if number > 0. {
                *centre = sum.map(|v| v / number);
            }
        }
    }
    // Numbered by their place, so that small changes keep the order.
    centres.sort_by(|a, b| a.iter().sum::<f32>().total_cmp(&b.iter().sum::<f32>()));
    let last = (count - 1).max(1) as f32;
    let data = (0..n * n)
        .map(|k| nearest(place(k), &centres) as f32 / last)
        .collect();
    one("output", Field { n, data })
}

#[cfg(test)]
mod tests {
    use super::super::super::field::neighbours;
    use super::super::direction;
    use super::*;

    #[test]
    fn neighbours_stay_inside() {
        assert_eq!(neighbours(4, 0).count(), 3);
        assert_eq!(neighbours(4, 5).count(), 8);
        let [c, s] = direction(90.);
        assert!(c.abs() < 1e-6 && s < -0.99, "north is up");
    }

    #[test]
    fn a_skeleton_is_thin_and_whole() {
        let bar = Field::generate(33, |x, y| {
            if (0.2..0.8).contains(&x) && (0.4..0.6).contains(&y) {
                1.
            } else {
                0.
            }
        });
        let bones = skeleton(&bar, 0.5);
        let (_, sizes) = bones.groups(|v| v > 0.5);
        assert_eq!(sizes.len(), 2, "one piece");
        assert!((10..24).contains(&sizes[1]), "{}", sizes[1]);
    }
}
