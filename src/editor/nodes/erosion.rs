//! Water, gravity and layered rock.
use super::super::field::{
    Erosion, Field, drained, neighbours, parallel, ramp, smooth_max, smooth_min,
};
use super::super::noise::{Fractal, Layering, cells, hash, noise, random, unit, waves};
use super::{Node, Out, direction, one, profile, relaxed, turned, wander};
use std::f32::consts::{PI, TAU};

pub fn compute(node: &Node<'_>) -> Option<Out> {
    let h = node.height("input")?;
    match node.spec.name {
        "HydraulicParticle" => particles(node, h),
        "HydraulicProcedural" => procedural(node, h),
        "HydraulicSaleve" => one("output", uplift(node, h)),
        "HydraulicStreamLog" => streams(node, h),
        "Rifts" => one("output", rifts(node, h)),
        "Strata" => one("output", strata(node, h)),
        "StrataCells" => one("output", strata_cells(node, h)),
        "StrataPlates" => one("output", strata_plates(node, h)),
        "StrataTerrace" => one("output", terraces(node, h)),
        _ => deposition(node, h),
    }
}

/// The result and how much was laid down.
fn laid(h: &Field, out: Field) -> Option<Out> {
    let deposit = out.zip(h, |a, b| (a - b).max(0.));
    Some(vec![("output", out.into()), ("deposition", deposit.into())])
}

fn deposition(node: &Node<'_>, h: &Field) -> Option<Out> {
    let (lo, hi) = h.range();
    let span = (hi - lo).max(1e-6);
    match node.spec.name {
        "DepositionFillHoles" => {
            let (radius, strength) = (node.f("Radius"), node.f("Strength"));
            let mut out = h.clone();
            for _ in 0..node.i("Iterations").min(64) {
                out = out.zip(&out.blurred(radius), |a, b| a + (b - a).max(0.) * strength);
            }
            laid(h, out)
        }
        "DepressionFilling" => {
            let out = h.filled(1e-6);
            let mut map = out.zip(h, |a, b| a - b);
            if node.on("remap fill map") {
                map = map.normalized();
            }
            Some(vec![("output", out.into()), ("fill map", map.into())])
        }
        "Thermal" => {
            let scaled = node.on("Scale with Elevation");
            laid(h, relaxed(h, node.f("Slope"), scaled, node.f("Duration")))
        }
        "ThermalFlatten" => {
            let scaled = node.on("scale_talus_with_elevation");
            let out = relaxed(h, node.f("talus_global"), scaled, node.f("Duration"));
            // How much of the slides to keep where ground was lost and where it was won.
            let (won, lost) = (node.f("sigma_inf"), node.f("sigma_sup"));
            one(
                "output",
                h.zip(&out, |a, b| a + (b - a) * if b > a { won } else { lost }),
            )
        }
        "ThermalScree" => {
            let scaled = node.on("Scale with Elevation");
            let slid = relaxed(h, node.f("Slope"), scaled, node.f("Duration"));
            let top = node.f("Scree Max Elevation");
            let limit = node.sampler("zmax", top);
            let gained = slid.zip(h, |a, b| (a - b).max(0.));
            // Scree builds up only as high as the limit.
            let fill = gained.each(|v, x, y| v.min((limit(x, y) - h.at(x, y)).max(0.)));
            laid(h, h.zip(&fill, |a, b| a + b))
        }
        "ValleyFill" => {
            let own = node.own_noise();
            let extra = node.height("noise");
            let scaled = node.on("Scale with Elevation");
            let slid = relaxed(h, node.f("Slope"), scaled, node.f("Duration"));
            let top = lo + node.f("Scree Max Elevation") * span;
            let (ratio, gamma) = (node.f("Deposition Ratio"), node.f("Deposition Gamma"));
            let out = h.each(|v, x, y| {
                let gain = (slid.at(x, y) - v).max(0.) + (top - v).max(0.) * 0.25;
                let low = ((top - v) / span).clamp(0., 1.).powf(gamma.max(0.01));
                let rough = own.as_ref().map_or(0., |f| f.at(x, y))
                    + extra.map_or(0., |f| f.at(x, y) * 0.1);
                v + gain * ratio * low * (1. + rough)
            });
            let out = if node.on("Preserve Input Range") {
                out.normalized().map(|v| lo + v * span)
            } else {
                out
            };
            laid(h, out)
        }
        _ => None,
    }
}

fn particles(node: &Node<'_>, h: &Field) -> Option<Out> {
    let n = node.n;
    let start = if node.on("Enable Ridge Forcing") {
        let (k, amount) = (node.f("Ridge Spatial Frequency"), node.f("Ridge Height"));
        let shape = Fractal {
            octaves: 2,
            ..Fractal::new(k / 4., 2, 5).ridged()
        };
        h.each(|v, x, y| v + shape.sample(x, y) * amount * 0.12 * v)
    } else {
        h.clone()
    };
    let erosion = Erosion {
        density: node.f("Particle Density").min(4.),
        seed: node.seed(),
        capacity: node.f("Sediment Capacity"),
        erosion: node.f("Erosion Rate"),
        deposition: node.f("Deposition Rate"),
        inertia: node.f("Particle Inertia Factor").clamp(0., 0.98),
        drag: node.f("Velocity Drag Rate"),
        evaporation: node.f("Evaporation Rate"),
        bias: node
            .on("Enable Directional Bias")
            .then(|| node.f("Directional Bias Angle").to_radians()),
    };
    let moisture = node.height("moisture");
    // Past this size only the change is computed coarsely; the detail stays.
    const LARGEST: usize = 1024;
    let [mut out, mut removed, laid] = if n > LARGEST {
        let coarse = start.resized(LARGEST);
        let [end, removed, laid] = erosion.run(&coarse, moisture);
        let change = end.zip(&coarse, |a, b| a - b);
        [
            start.zip(&change, |h, c| h + c),
            removed.resized(n),
            laid.resized(n),
        ]
    } else {
        erosion.run(&start, moisture)
    };
    if node.on("Deposition Only Mode") {
        out = start.zip(&laid, |h, l| h + l);
        removed = Field::constant(n, 0.);
    }
    if node.on("Enable Bedrock Resistance") {
        // Rock lies this far below the ground, deeper where it is high, and nearer the
        // surface where slopes pass the limit.
        let gap = 0.02 + node.f("Bedrock Elevation Gap") * 1.6;
        let (more, limit) = (node.f("Bedrock Slope Gap"), node.f("Bedrock Slope Limit"));
        let slope = h.blurred(2. / n as f32).slope();
        let rock = h.zip(&slope, |v, s| {
            let steep = ramp(limit, limit * 1.5 + 1e-3, s);
            v - gap * (0.35 + v) * (1. - 0.6 * steep) - more * (1. - steep) * 0.2
        });
        out = out.zip(&rock, f32::max);
    }
    if let Some(bedrock) = node.height("bedrock") {
        out = out.zip(bedrock, f32::max);
    }
    Some(vec![
        ("output", out.into()),
        ("erosion", removed.into()),
        ("deposition", laid.into()),
    ])
}

/// Gullies drawn along the slope, without simulating water.
fn procedural(node: &Node<'_>, h: &Field) -> Option<Out> {
    let n = node.n;
    let layers = node.fractal(Layering::Plain);
    let ratio = node.f("Gradient Scaling Ratio");
    let radius = 0.25 / layers.frequency.max(1.) * ratio.max(0.02);
    let [gx, gy] = h.blurred(radius).gradient();
    let shift = node.f("Slope Angle Shift").to_radians();
    let turn = node.sampler("angle_shift", 0.);
    let wide = node.sampler("kp_multiplier", 1.);
    let (nx, ny) = (node.sampler("noise_x", 0.), node.sampler("noise_y", 0.));
    let rough = if node.on("Enable Base Noise") {
        node.f("Noise Amplitude")
    } else {
        0.
    };
    let (kind, sharp) = (
        node.pick("Erosion Profile Type"),
        node.f("Erosion Profile Sharpness"),
    );
    let (talus, power) = (
        node.f("Reference Talus").max(1e-3),
        node.f("Gradient Response Exponent"),
    );
    let soft = node.f("Phase Smoothing Factor");
    let (strength, keep) = (node.f("Erosion Strength"), node.on("Exclude Ridge Erosion"));
    let deposit = if node.on("Enable Sediment Deposition") {
        node.f("Deposition Strength")
    } else {
        0.
    };
    let sample = |x: f32, y: f32| {
        let [wx, wy] = wander(x * layers.frequency, y * layers.frequency, layers.seed ^ 17);
        let (px, py) = (
            x + nx(x, y) + wx * rough / layers.frequency,
            y + ny(x, y) + wy * rough / layers.frequency,
        );
        let (mut u, mut v) = (gx.at(x, y), gy.at(x, y));
        let slope = u.hypot(v);
        let steep = (slope / talus).min(1.).powf(power);
        let (mut f, mut amount) = (layers.frequency * wide(x, y).max(0.05), 1.);
        let (mut cut, mut ridge, mut total) = (0., 0., 0.);
        for octave in 0..layers.octaves {
            let across = v.atan2(u) + PI / 2. + shift + turn(x, y) * TAU;
            let seed = layers.seed.wrapping_add(octave * 131);
            let (c, s) = waves(px * f, py * f, 1., seed, |_| across);
            let phase = s.atan2(c) / PI;
            let steady = ramp(0., soft * 0.6, c.hypot(s));
            cut += profile(kind, phase.abs(), sharp) * steady * amount;
            ridge += phase.abs() * amount;
            total += amount;
            // The next gullies run into the sides of these.
            u += across.cos() * s * slope * 0.8 * amount;
            v += across.sin() * s * slope * 0.8 * amount;
            amount *= layers.persistence;
            f *= layers.lacunarity;
        }
        (cut / total, ridge / total, steep)
    };
    let step = 1. / (n - 1) as f32;
    let cells = parallel(n, |i, j| sample(i as f32 * step, j as f32 * step));
    let field = |f: &dyn Fn(usize) -> f32| Field {
        n,
        data: (0..n * n).map(f).collect(),
    };
    let ridge = field(&|k| cells[k].1 * cells[k].2);
    let mut out = field(&|k| {
        let (cut, ridge, steep) = cells[k];
        let cut = if keep {
            cut * (1. - ramp(0.6, 1., ridge))
        } else {
            cut
        };
        h.data[k] - strength * cut * steep
    });
    if deposit > 0. {
        // What was cut out gathers further down, where the ground is flatter.
        let soil = field(&|k| cells[k].0 * cells[k].2).blurred(radius * 2. + 0.01);
        out = Field {
            n,
            data: (0..n * n)
                .map(|k| out.data[k] + deposit * soil.data[k] * (1. - cells[k].2))
                .collect(),
        };
    }
    Some(vec![("output", out.into()), ("ridge_mask", ridge.into())])
}

/// Streams that cut deeper the more water they carry.
fn streams(node: &Node<'_>, h: &Field) -> Option<Out> {
    // Channels found on a grid of limited size stay as wide at every resolution.
    let size = h.n.min(1024);
    let base = h.resized(size).blurred(node.f("Prefilter Radius"));
    let area = drained(&base, 4.);
    let cells = (size * size) as f32;
    let full = node.f("Water Saturation Threshold").max(1e-4);
    let (scale, power) = (
        node.f("Influence Scale").max(1e-3),
        node.f("Influence Power"),
    );
    let flat = node.f("Slope Threshold").max(1e-3);
    let slope = base.slope();
    let flow = Field {
        n: size,
        data: area
            .iter()
            .map(|a| {
                let share = (a / cells / full).min(1.);
                ((1. + share * 1000. * scale).ln() / (1. + 1000. * scale).ln()).powf(power)
            })
            .collect(),
    };
    let strength = node.f("Erosion Strength");
    let cut = flow
        .zip(&slope, |f, s| f * (s / flat).min(1.) * strength)
        .blurred(1.5 / size as f32);
    let soil = cut.blurred(node.f("Deposition Radius"));
    let amount = node.f("Sediment Amount Scale");
    let laid = soil.zip(&slope, |s, g| s * amount * (1. - (g / (flat * 2.)).min(1.)));
    let laid = laid.blurred(node.f("Deposition Radius") * 0.5);
    let (cut, laid, flow) = (cut.resized(h.n), laid.resized(h.n), flow.resized(h.n));
    let out = h.zip(&cut, |h, c| h - c).zip(&laid, |h, l| h + l);
    Some(vec![
        ("output", out.into()),
        ("erosion", cut.into()),
        ("deposition", laid.into()),
        ("flow_map", flow.into()),
    ])
}

/// Land that rises while rivers cut it down, until neither wins.
fn uplift(node: &Node<'_>, h: &Field) -> Field {
    let size = ((node.f("Control Points Count")).sqrt() as usize)
        .clamp(24, 512)
        .min(h.n);
    let own = node.own_noise();
    let start = {
        let field = h.resized(size);
        match &own {
            Some(own) => field.zip(own, |a, b| a + b),
            None => field,
        }
    };
    let (lo, hi) = start.range();
    let span = (hi - lo).max(1e-6);
    let seed = node.seed();
    let (dx, dy) = (node.sampler("dx", 0.), node.sampler("dy", 0.));
    let rough = node.f("Drainage Noise Strength");
    let power = node.f("Drainage Exponent");
    let strength = node.f("Erosion Strength") * 4. / span;
    let rise = node.f("Uplift Rate") * span * 0.1;
    let influence = node.f("Influence Exponent");
    let (inner, border) = (
        node.f("Maximum Slope (Domain Center)") * span,
        node.f("Minimum Slope (Domain Border)") * span,
    );
    let even = node.on("Uniform Slope Limiter");
    let last = (size - 1) as f32;
    let limit = |k: usize| {
        if even {
            return inner;
        }
        let (x, y) = ((k % size) as f32 / last, (k / size) as f32 / last);
        let edge = (x.min(1. - x).min(y).min(1. - y) * 2.).clamp(0., 1.);
        border + (inner - border) * edge
    };
    let cells = (size * size) as f32;
    let mut now = start.clone();
    for round in 0..node.i("Max. Iterations").clamp(1, 60) {
        // Routes water over ground made slightly uneven, so rivers do not run straight.
        let mut ground = now.each(|v, x, y| {
            let (u, w) = (x + dx(x, y), y + dy(x, y));
            v + noise(u * 24., w * 24., seed) * rough * span * 0.05
        });
        ground = ground.filled(1e-6);
        let area = drained(&ground, 6.);
        let mut order: Vec<u32> = (0..(size * size) as u32).collect();
        order
            .sort_unstable_by(|&a, &b| ground.data[a as usize].total_cmp(&ground.data[b as usize]));
        let old = now.clone();
        // From the mouths of the rivers up, each place follows the one below it.
        for &k in &order {
            let k = k as usize;
            let low = neighbours(size, k)
                .filter(|&m| ground.data[m] < ground.data[k])
                .min_by(|&a, &b| ground.data[a].total_cmp(&ground.data[b]));
            let Some(low) = low else { continue };
            let water = (area[k] / cells).powf(power);
            let pull = strength * water.powf(influence.max(0.05)) * 4.;
            let v = (old.data[k] + rise * 0.1 + pull * now.data[low]) / (1. + pull);
            let straight = low.abs_diff(k) == 1 || low.abs_diff(k) == size;
            let d = if straight { 1. } else { 1.414 } / last;
            now.data[k] = v.min(now.data[low].max(old.data[low].min(v)) + limit(k) * d);
        }
        let change = now
            .data
            .iter()
            .zip(&old.data)
            .map(|(a, b)| (a - b).abs())
            .fold(0., f32::max);
        if round > 0 && change < node.f("Convergence Tolerance") * span {
            break;
        }
    }
    if node.on("Enable Smoothing") {
        now = now.blurred(1.5 / size as f32);
    }
    let lost = start.zip(&now, |a, b| (a - b).max(0.));
    let soil = lost.blurred(node.f("Deposition Radius"));
    let amount = node.f("Sediment Deposition Strength");
    let slope = now.slope();
    now = now.zip(&soil.zip(&slope, |s, g| s / (1. + g / span)), |a, s| {
        a + s * amount
    });
    if node.on("Terrain Shape Preservation") {
        // Bring back the large shape of the input.
        let keep = node.f("Shape Preservation Strength");
        let (a, b) = (start.blurred(0.08), now.blurred(0.08));
        now = now.zip(&a.zip(&b, |a, b| (a - b) * keep), |v, d| v + d);
    }
    let change = now.zip(&start, |a, b| a - b).blurred(1. / size as f32);
    let how = node.pick("Interpolation Method");
    let mut out = h.each(|v, x, y| {
        let d = match how {
            1 => {
                let place = |t: f32| (t * last).round() / last;
                change.at(place(x), place(y))
            }
            2 => {
                let place = |t: f32| {
                    let t = t * last;
                    (t.floor() + super::super::field::smooth(t.fract())) / last
                };
                change.at(place(x), place(y))
            }
            _ => change.at(x, y),
        };
        v + d
    });
    let fine = node.f("Fine Erosion Strength");
    if fine > 0. {
        // Small gullies between the control points.
        let flow = super::super::field::flow(&out.resized(h.n.min(1024)));
        out = out.zip(&flow.blurred(1. / 1024.), |v, f| {
            v - (f - 0.1).max(0.) * fine * span * 0.15
        });
    }
    out
}

fn rifts(node: &Node<'_>, h: &Field) -> Field {
    let k = node.f("Spatial Frequency");
    let seed = node.seed();
    let (angle, centre) = (node.f("angle"), node.place("center"));
    let spread = node.f("radial_spread_amp");
    let own = node.own_noise();
    let (dx, dy) = (node.sampler("dx", 0.), node.sampler("dy", 0.));
    let (floor, low) = (node.f("clamp_vmin"), node.f("remap_vmin"));
    let (bottom, top) = (node.f("k_smooth_bottom"), node.f("k_smooth_top"));
    let (wobble, wobble_shift) = (
        node.f("elevation_noise_amp"),
        node.f("elevation_noise_shift"),
    );
    let amount = node.f("amplitude");
    let where_ = node.on("apply_mask").then(|| {
        let mask = h.clone().normalized();
        if node.on("reverse_mask") {
            mask.map(|v| 1. - v)
        } else {
            mask
        }
    });
    let (lo, hi) = h.range();
    let span = (hi - lo).max(1e-6);
    h.each(|v, x, y| {
        let (px, py) = (x + dx(x, y), y + dy(x, y));
        let [u, w] = turned(px, py, centre, angle);
        let shift = own.as_ref().map_or(0., |f| f.at(x, y));
        // The rifts fan out from the centre, and bend a little with the height.
        let height = (v - lo) / span;
        let bend = wobble * noise(height * 6. + wobble_shift * 10., 3.3, seed);
        let across = w * (1. - spread * u) + shift + bend * 0.2;
        let line = noise(across * k * 2., u * k * 0.15, seed).abs() * 2.;
        let line = smooth_min(smooth_max(line, floor, bottom), 1., top);
        let line = low + (1. - low) * line;
        let share = where_.as_ref().map_or(1., |m| m.at(x, y));
        v - amount * (1. - line) * share
    })
}

/// Steps in height, `t` counted in layers. A larger `gamma` makes flatter shelves.
fn stairs(t: f32, gamma: f32) -> f32 {
    t.floor() + (t - t.floor()).powf(gamma.max(0.01))
}

fn strata(node: &Node<'_>, h: &Field) -> Field {
    let (lo, hi) = h.range();
    let span = (hi - lo).max(1e-6);
    let shape = node.fractal(Layering::Plain);
    let (angle, slope) = (node.f("angle"), node.f("slope"));
    let (gamma, uneven) = (node.f("gamma"), node.f("gamma_noise_ratio"));
    let linear = node.on("linear_gamma");
    let (count, amount) = (node.f("kz").max(0.1), node.f("noise_amp"));
    let ridges = Fractal {
        octaves: 5,
        frequency: node.f("ridge_noise_kw"),
        ..Fractal::new(1., 5, shape.seed ^ 23).ridged()
    };
    let ridge_amount = if node.on("enable_ridge_noise") {
        node.f("ridge_noise_amp")
    } else {
        0.
    };
    let (ridge_floor, ridge_low) = (node.f("ridge_clamp_vmin"), node.f("ridge_remap_vmin"));
    let ridge_angle = angle + node.f("ridge_angle_shift");
    let (by_height, by_ridge) = (node.on("apply_elevation_mask"), node.on("apply_ridge_mask"));
    h.each(|v, x, y| {
        let t = (v - lo) / span;
        let [u, _] = turned(x, y, [0.5, 0.5], angle);
        let [a, b] = turned(x, y, [0.5, 0.5], ridge_angle);
        let ridge = ridges.sample(a * 0.4 + 7., b + 3.).max(ridge_floor);
        let ridge = ridge_low + (1. - ridge_low) * ridge;
        let rough = shape.sample(x, y) - 0.5;
        let tilt = u * slope + rough * amount + ridge * ridge_amount * 0.2;
        let layer = noise((t * count).floor() * 3.1, 0.5, shape.seed) * uneven;
        // Either the same steps everywhere or sharper ones higher up.
        let gamma = if linear { 1. + (gamma - 1.) * t } else { gamma } * (1. + layer);
        let stepped = stairs((t + tilt) * count, gamma) / count - tilt;
        let mut share = 1.;
        if by_height {
            share *= t;
        }
        if by_ridge {
            share *= ridge.clamp(0., 1.);
        }
        lo + (t + (stepped - t) * share) * span
    })
}

/// Blocks that stick out of the slope in rows.
fn strata_cells(node: &Node<'_>, h: &Field) -> Field {
    let (lo, hi) = h.range();
    let span = (hi - lo).max(1e-6);
    let layers = node.fractal(Layering::Plain);
    let (strength, angle) = (node.f("Strata Strength"), node.f("Orientation Angle"));
    let whole = node.on("Use Absolute Displacement");
    let rough = if node.on("Enable Base Noise") {
        node.f("Base Noise Amplitude")
    } else {
        0.
    };
    let sharp = [
        node.f("Longitudinal Sharpness"),
        node.f("Lateral Sharpness"),
    ];
    let share = node.f("Feature Occurrence Probability");
    let (nx, ny) = (node.sampler("noise_x", 0.), node.sampler("noise_y", 0.));
    h.each(|v, x, y| {
        let [wx, wy] = wander(x * layers.frequency, y * layers.frequency, layers.seed ^ 5);
        let px = x + nx(x, y) + wx * rough * 0.2;
        let py = y + ny(x, y) + wy * rough * 0.2;
        let [a, b] = turned(px, py, [0.5, 0.5], angle);
        let (mut f, mut amount, mut sum, mut total) = (layers.frequency, 1., 0., 0.);
        for octave in 0..layers.octaves {
            let row = (b * f * 2.).floor();
            let seed = layers.seed.wrapping_add(octave * 131);
            // Rows are shifted against each other like bricks.
            let along = a * f + unit(hash(row as i32, 2, seed));
            let r: [f32; 2] = random(along.floor() as i32, row as i32, seed);
            if r[0] < share {
                let edge = |t: f32, sharp: f32| {
                    let d = (t.rem_euclid(1.) * 2. - 1.).abs();
                    (1. - d.powf(1. + sharp * 12.)).max(0.)
                };
                sum += edge(along, sharp[0]) * edge(b * f * 2., sharp[1]) * (0.4 + r[1]) * amount;
            }
            total += amount;
            amount *= layers.persistence;
            f *= layers.lacunarity;
        }
        let out = sum / total * strength;
        let t = if whole { 1. } else { (v - lo) / span };
        v + out * t * span * 0.5
    })
}

/// Broken slabs that each lean one way.
fn strata_plates(node: &Node<'_>, h: &Field) -> Field {
    let n = h.n;
    let count = node.i("Direction Count").max(1) as i32;
    let first = node.f("Direction Offset");
    let loose = node.on("Random Directions");
    let seed = node.seed();
    let (skew, slope) = (node.f("Skew"), node.f("Slope"));
    let ratio = node.f("Mix Ratio");
    let own = node.own_noise();
    let (dx, dy) = (node.sampler("dx", 0.), node.sampler("dy", 0.));
    let k = 9.;
    let smooth = h.blurred(0.5 / k);
    let plates = Field::generate(n, |x, y| {
        let shift = own.as_ref().map_or(0., |f| f.at(x, y) * 0.3);
        let (px, py) = (x + dx(x, y) + shift, y + dy(x, y) - shift);
        let mut top = f32::MIN;
        for i in 0..count {
            let s = seed.wrapping_add(i as u32 * 97);
            let (_, _, cell) = cells(px * k, py * k, s, (1., 1.));
            let pick = (cell * 1e6) as i32;
            let turn = if loose {
                unit(hash(pick, 3, s)) * 360.
            } else {
                (i as f32 + first) * 360. / count as f32
            };
            let [c, d] = direction(turn);
            // A plane through the ground of the cell, tilted down along its direction.
            let along = ((px * c + py * d) * k + cell).rem_euclid(1.) - 0.5;
            let lean = along + skew * (along * along - 0.25);
            top = top.max(smooth.at(x, y) - lean * slope / k);
        }
        top
    });
    h.zip(&plates, |a, b| a + (b - a) * ratio)
}

fn terraces(node: &Node<'_>, h: &Field) -> Field {
    let (lo, hi) = h.range();
    let span = (hi - lo).max(1e-6);
    let count = node.f("Number of Strata").max(1.);
    let (gamma, uneven) = (node.f("Profile Gamma"), node.f("Gamma Noise Influence"));
    let (linear, seed) = (node.on("Use Linear Terrace Profile"), node.seed());
    let shift = node.sampler("noise", 0.);
    h.each(|v, x, y| {
        let t = (v - lo) / span;
        let s = (t + shift(x, y) * 0.2) * count;
        let layer = 1. + (unit(hash(s.floor() as i32, 4, seed)) - 0.5) * 2. * uneven;
        let gamma = (1. + gamma * 6.) * layer.max(0.05);
        let step = if linear {
            // A shelf and then a straight wall.
            s.floor() + ((s.fract() - 1.) * gamma + 1.).max(0.)
        } else {
            stairs(s, gamma)
        };
        lo + (step / count - shift(x, y) * 0.2) * span
    })
}
