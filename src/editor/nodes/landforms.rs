//! Single shapes: simple functions of the place, and whole landforms.
use super::super::field::{Field, ramp, smooth_max, smooth_min};
use super::super::noise::{BASES, Fractal, Layering, cells, hash, noise, unit, waves};
use super::patterns::stripes;
use super::{Node, Out, direction, one, profile, relaxed, turned, wander};
use std::f32::consts::{PI, TAU};

pub fn compute(node: &Node<'_>) -> Option<Out> {
    let field = match node.spec.name {
        "Crater" => return crater(node),
        "Island" => return island(node),
        "Rift" => return rift(node),
        name if name.starts_with("Wave") => stripes(node),
        "IslandLandMask" => land(node),
        "Multisteps" => steps(node),
        "Plates" => plates(node),
        "Badlands" => badlands(node),
        "BasaltField" => basalt(node),
        "MountainCone" | "MountainInselberg" | "MountainStump" | "MountainTibesti"
        | "ShatteredPeak" => mountain(node),
        "ConeComplex" => cone(node),
        _ => simple(node),
    };
    one(node.spec.outputs[0].1, field)
}

fn simple(node: &Node<'_>) -> Field {
    let name = node.spec.name;
    if name == "Constant" {
        return Field::constant(node.n, node.f("value"));
    }
    let centre = node.place("center");
    let control = node.sampler("control", 1.);
    let radial = |f: &(dyn Fn(f32) -> f32 + Sync)| {
        node.make(|x, y| {
            let r = (x - centre[0]).hypot(y - centre[1]);
            f(r / control(x, y).max(1e-3))
        })
    };
    match name {
        "Bump" => {
            let gain = node.f("gain");
            radial(&|r| (1. - (2. * r).powi(2)).max(0.).powi(2).powf(gain))
        }
        "BumpLorentzian" => {
            let (radius, width) = (node.f("radius").max(1e-3), node.f("width_factor").max(1e-3));
            radial(&|r| {
                let t = r / radius;
                // A bell brought to zero at the radius.
                let bell = |t: f32| 1. / (1. + (t / width).powi(2));
                ((bell(t) - bell(1.)) / (1. - bell(1.))).max(0.)
            })
        }
        "Cone" => {
            let (top, slope) = (node.f("apex_elevation"), node.f("slope"));
            let soft = node.on("smooth_profile");
            radial(&|r| {
                let v = (top - r * slope).max(0.);
                if soft && top > 0. {
                    top * ramp(0., 1., v / top)
                } else {
                    v
                }
            })
        }
        "ConeSigmoid" => {
            let (alpha, radius) = (node.f("alpha"), node.f("radius").max(1e-3));
            radial(&|r| 1. / (1. + ((r / radius - 1.) * alpha * 4.).exp()))
        }
        "GaussianPulse" => {
            let radius = node.f("radius").max(1e-3);
            radial(&|r| (-(r / radius).powi(2) * 0.5).exp())
        }
        "Paraboloid" => {
            let (a, b, base) = (node.f("a").max(1e-2), node.f("b").max(1e-2), node.f("v0"));
            let angle = node.f("angle");
            let sign = |name| if node.on(name) { -1. } else { 1. };
            let (sx, sy) = (sign("reverse_x"), sign("reverse_y"));
            node.make(|x, y| {
                let [u, v] = turned(x, y, centre, angle);
                base + sx * (u / a).powi(2) + sy * (v / b).powi(2)
            })
        }
        "Slope" => {
            let (angle, slope) = (node.f("angle"), node.f("talus_global"));
            node.make(|x, y| turned(x, y, centre, angle)[0] * slope * control(x, y) + 0.5)
        }
        // "Step": from low to high ground in a width the slope decides.
        _ => {
            let (angle, slope) = (node.f("angle"), node.f("slope").max(1e-2));
            node.make(|x, y| {
                let u = turned(x, y, centre, angle)[0] * slope * control(x, y);
                ramp(-0.5, 0.5, u)
            })
        }
    }
}

fn cone(node: &Node<'_>) -> Field {
    let centre = node.place("center");
    let (alpha, radius) = (node.f("alpha"), node.f("radius").max(1e-3));
    let (lean, lean_angle) = (node.f("bias_amp"), node.f("bias_angle").to_radians());
    let lean_power = node.f("bias_exponent");
    let (depth, shape) = (node.f("erosion_delta"), node.pick("erosion_profile"));
    let (wobble, wobble_count) = (
        node.f("radial_waviness_amp"),
        node.f("radial_waviness_kw").round(),
    );
    let soft = node.on("smooth_profile");
    let (cut, cut_angle) = (node.f("valley_amp"), node.f("valley_angle0").to_radians());
    let (decay, count) = (node.f("valley_decay_ratio"), node.f("valley_nb").max(1.));
    let control = node.sampler("control", 1.);
    node.make(|x, y| {
        let (u, v) = (x - centre[0], centre[1] - y);
        let angle = v.atan2(u);
        // Longer on one side, and wavy around the foot.
        let toward = ((angle - lean_angle).cos() * 0.5 + 0.5).powf(lean_power.max(0.01));
        let reach = radius
            * control(x, y).max(1e-3)
            * (1. + lean * toward)
            * (1. + wobble * (angle * wobble_count).sin());
        let t = (u.hypot(v) / reach).min(1.);
        let mut h = (1. - t).powf(alpha.max(0.05));
        if soft {
            h = ramp(0., 1., h);
        }
        // Valleys between ribs, deepest at half height and fading outwards.
        let rib = (angle - cut_angle).rem_euclid(TAU / count) * count / PI - 1.;
        let valley = profile(shape, rib.abs(), 1.);
        let where_ = (t * (1. - t) * 4.).max(0.) * (-t * decay).exp();
        h * (1. - cut * valley * where_) - depth * valley * where_ * 0.2
    })
    .map(|v| v.max(0.))
}

fn crater(node: &Node<'_>) -> Option<Out> {
    let centre = node.place("Center");
    let radius = node.f("Crater Radius").max(1e-3);
    let (rim, rim_height) = (node.f("Rim Width").max(1e-3), node.f("Rim Height"));
    let rim_fall = node.f("Rim Falloff").max(0.05);
    let (basin, basin_fall) = (node.f("Inner Basin Depth"), node.f("Inner Basin Falloff"));
    let (peak, peak_height) = (
        node.f("Central Peak Extent").max(1e-3),
        node.f("Central Peak Height"),
    );
    let (angle, stretch) = (
        node.f("Rotation Angle"),
        node.f("Asymmetry Ratio").max(0.05),
    );
    let (count, sharp) = (node.f("Terrace Count"), node.f("Terrace Sharpness"));
    let (extent, keep) = (node.f("Terrace Extent"), node.f("Terrace Persistence"));
    let base = node.f("Elevation Offset");
    let own = node.own_noise();
    let noise = node.height("noise");
    let distance = |x: f32, y: f32| {
        let [u, v] = turned(x, y, centre, angle);
        let shift =
            own.as_ref().map_or(0., |f| f.at(x, y)) + noise.map_or(0., |f| f.at(x, y) * 0.2);
        u.hypot(v / stretch) / radius + shift
    };
    let field = node.make(|x, y| {
        let r = distance(x, y);
        if r >= 1. {
            // The blanket outside thins out with distance.
            let t = (r - 1.) / rim;
            return base + rim_height * (1. + t).powf(-3. * rim_fall).min(1.) * (-t * 0.3).exp();
        }
        let mut t = r.max(0.);
        // Slumped steps on the inside of the wall, fainter towards the middle.
        let inside = (1. - t) / extent.max(1e-3);
        if count >= 1. && inside < 1. {
            let s = inside * count;
            let step = (s.floor() + s.fract().powf(1. + sharp * 8.)) / count;
            let strength = keep.powf(s.floor());
            t = 1. - (inside + (step - inside) * strength) * extent;
        }
        let bowl = t.powf(1. + basin_fall * 4.);
        let wall = -basin + (basin + rim_height) * bowl;
        let middle = peak_height * (-(r / peak).powi(2) * 2.).exp();
        base + wall + middle
    });
    let mask = node.make(|x, y| 1. - ramp(1., 1. + rim, distance(x, y)));
    Some(vec![("output", field.into()), ("crater_mask", mask.into())])
}

fn rift(node: &Node<'_>) -> Option<Out> {
    let (angle, centre) = (node.f("Angle"), node.place("Center"));
    let (radius, depth) = (node.f("Radius").max(1e-3), node.f("Depth"));
    let (bottom, bottom_depth) = (node.f("Bottom Extent"), node.f("Bottom Depth"));
    let shapes = [node.pick("Profile"), node.pick("Bottom Profile")];
    let sharp = [
        node.f("Profile Sharpness"),
        node.f("Bottom Profile Sharpness"),
    ];
    let (along, outer) = (node.f("Axial Slope"), node.f("Outer Slope"));
    let widen = node.on("Scale Radius with Depth");
    let own = node.own_noise();
    let (dr, offset) = (node.sampler("dr", 0.), node.sampler("offset", 0.));
    let place = |x: f32, y: f32| {
        let [u, v] = turned(x, y, centre, angle);
        let v = v + own.as_ref().map_or(0., |f| f.at(x, y) * 0.5) + offset(x, y);
        // Deeper further down its axis, and wider with it if asked.
        let deep = depth + along * u;
        let wide = if widen {
            radius * (deep / depth.max(1e-3)).clamp(0.05, 4.)
        } else {
            radius
        };
        (v.abs() / (wide + dr(x, y)).max(1e-3), deep)
    };
    let field = node.make(|x, y| {
        let (t, deep) = place(x, y);
        let cut = profile(shapes[0], t, sharp[0]) * deep;
        let floor = profile(shapes[1], t / bottom.max(1e-3), sharp[1]) * bottom_depth;
        1. - cut - floor - outer * (t - 1.).max(0.) * radius
    });
    let mask = node.make(|x, y| 1. - ramp(0.8, 1.2, place(x, y).0));
    Some(vec![("output", field.into()), ("rift_mask", mask.into())])
}

/// 1 on land, 0 at sea.
fn land(node: &Node<'_>) -> Field {
    let (centre, radius) = (node.place("center"), node.f("radius"));
    let shape = Fractal {
        frequency: node.f("kw"),
        base: node.pick("Type").min(BASES.len() - 1),
        ..node.fractal(Layering::Plain)
    };
    let amount = node.f("displacement");
    node.make(|x, y| {
        let r = (x - centre[0]).hypot(y - centre[1]);
        let edge = radius + (shape.sample(x, y) - 0.5) * 2. * amount;
        if r < edge { 1. } else { 0. }
    })
}

fn island(node: &Node<'_>) -> Option<Out> {
    let n = node.n;
    let mut shape = node.fractal(Layering::Plain);
    shape.persistence = node.f("Rugosity");
    let coast = Fractal::new(3., 6, shape.seed ^ 9);
    // Without a land mask, a round island with a rough coast.
    let mask = match node.height("land_mask") {
        Some(mask) => mask.clone(),
        None => Field::generate(n, |x, y| {
            let r = (x - 0.5).hypot(y - 0.5);
            if r < 0.3 + (coast.sample(x, y) - 0.5) * 0.35 {
                1.
            } else {
                0.
            }
        }),
    };
    let inland = mask.distance(0, |v| v < 0.5);
    // Its ridges are sharp in the middle of the land. Rounded, they look like land.
    let round = inland.blurred(0.012);
    let inland = inland.zip(&round, |d, r| if d > 0. { r } else { 0. });
    let offshore = mask.distance(0, |v| v >= 0.5);
    let reach = inland.range().1.max(1e-3);
    let (apex, upper, lower) = (
        node.f("Apex Slope"),
        node.f("Upper Slope Limit"),
        node.f("Lower Slope Limit"),
    );
    let (rough, gain) = (
        node.f("Radial Noise Intensity"),
        node.f("Radial Profile Gain"),
    );
    let slope_noise = node.f("Slope Noise Intensity");
    let shore = node.f("Shoreline Slope");
    let (uplift, scale) = (
        node.f("Uplift Amplitude"),
        node.f("Elevation Scaling Factor"),
    );
    let [wx, wy] = direction(node.f("Lee-Side Angle"));
    let lee = node.f("Lee-Side Amplitude");
    let (amount, wave_angle) = (node.f("Amplitude"), node.f("Direction Angle"));
    let soft = node.f("Noise Smoothing");
    let dr = node.sampler("dr", 0.);
    let fine = |x: f32, y: f32| {
        let v = shape.sample(x, y) * 2. - 1.;
        // Smoothing rounds the noise where it crosses its middle.
        smooth_max(v, -v, soft) * v.signum()
    };
    let mut height = Field::generate(n, |x, y| {
        let d = inland.at(x, y);
        if d <= 0. {
            return 0.;
        }
        let t = (d / reach + dr(x, y) + fine(x, y) * rough * 0.3).clamp(0., 1.);
        // Steep at the shore, then the lower, upper and last slope, each in its third.
        let profile =
            lower * t.min(0.33) + upper * (t.clamp(0.33, 0.8) - 0.33) + apex * (t.max(0.8) - 0.8);
        let profile = profile.powf(gain.max(0.05));
        let side = 1. - lee * 0.5 * (((x - 0.5) * wx + (y - 0.5) * wy) * 3. + 1.).clamp(0., 1.);
        let [u, _] = turned(x, y, [0.5, 0.5], wave_angle);
        let folds = amount * ((u * shape.frequency + fine(x, y) * 0.3) * TAU).sin() * 0.15;
        let rough = 1. + slope_noise * fine(y, x) * 0.6 + folds;
        let beach = (d * shore * 4.).min(0.02);
        (beach + profile * rough * side + uplift * 0.3 * t * t) * scale
    })
    .map(|v| v.max(0.));
    let radius = node.f("Shore Smoothing Radius");
    if radius > 0. {
        let k = node.f("Shore Smoothing").max(1e-3) * 0.2;
        let blurred = height.blurred(radius);
        // Only low ground is rounded off.
        height = height.zip(&blurred, |a, b| {
            let w = 1. - ramp(0., k, a);
            a + (b - a) * w
        });
    }
    let (level, decay) = (node.f("Water Depth Level"), node.f("Water Decay Rate"));
    let depth = offshore.map(|d| level * (1. - (-d * decay * 20.).exp()));
    // The sea floor falls away under the water, so the coast stays at zero.
    let out = height.zip(&depth, |h, d| h - d);
    let land = mask.blurred(1.5 / n as f32);
    Some(vec![
        ("out", out.into()),
        ("water_depth", depth.into()),
        ("inland_mask", land.into()),
    ])
}

/// Five ways a summit can stand over its surroundings.
fn mountain(node: &Node<'_>) -> Field {
    let name = node.spec.name;
    let centre = node.place("center");
    let scale = node.f("scale").max(0.02);
    let (seed, octaves) = (node.seed(), node.i("Octaves").clamp(1, 12) as u32);
    let [ax, ay] = direction(node.f("angle"));
    let rough = Fractal {
        persistence: 0.3 + 0.35 * node.f("rugosity").clamp(0., 1.),
        ..Fractal::new(3. / scale, octaves, seed)
    };
    let creases = Fractal {
        layering: Layering::Ridged(node.f_or("k_smoothing", 0.05)),
        frequency: node.f_or("peak_kw", 4.) / scale * 0.5,
        ..rough
    };
    let ground = Fractal::new(4., 6, seed ^ 41);
    let ground_height = node.f("base_noise_amp");
    let (bulk, crest) = (node.f_or("bulk_amp", 0.5), node.f_or("ridge_amp", 0.6));
    let round = node.has("round_shape") && node.on("round_shape");
    let alpha = node.f_or("cone_alpha", 1.);
    let spread = node.f_or("angle_spread_ratio", 0.);
    let soft = node.f_or("k_smoothing", 0.05);
    let field = node.make(|x, y| {
        let (u, v) = ((x - centre[0]) / scale, (y - centre[1]) / scale);
        // The angle stretches the mountain and leans its ribs.
        let (along, across) = (u * ax + v * ay, v * ax - u * ay);
        let [wx, wy] = wander(along * 3., across * 3., seed);
        let r = (along * 0.85 + wx * 0.12).hypot(across + wy * 0.12) * 2.;
        let ribs = creases.sample(x + wx * 0.02, y + wy * 0.02);
        let fine = rough.sample(x, y) - 0.5;
        let dome = (1. - r * r).max(0.);
        let shape = match name {
            "MountainCone" => {
                let cone = (1. - r).max(0.).powf(alpha.max(0.05));
                cone * (1. + crest * (ribs - 0.6) + fine * 0.5)
            }
            "MountainInselberg" => {
                // Bare walls over flat land: a dome, or a block with worn corners.
                let edge = if round {
                    r
                } else {
                    (along.abs().powi(3) + across.abs().powi(3)).cbrt() * 2.2
                };
                let wall = 1. - ramp(0.55, 1., edge + fine * 0.35);
                wall * (0.55 + bulk * 0.6 * dome + ribs * 0.2 + fine * 0.4)
            }
            "MountainStump" => {
                let slope = (1. - r).max(0.) * (1. + crest * (ribs - 0.5) + fine * 0.6) * 2.2;
                smooth_min(slope, 0.95 + fine * 0.25, soft + 0.05)
            }
            "MountainTibesti" => {
                // Long parallel ribs over a broad swell.
                let f = creases.frequency;
                let angle = ay.atan2(ax) + PI / 2.;
                let (c, _) = waves(x * f, y * f, 1., seed, |t| {
                    angle + (t[0] - 0.5) * TAU * spread
                });
                let rib = (c * 0.5 + 0.5).powf(1.5);
                dome * (bulk * 0.8 + rib * (0.4 + fine * 0.5) + ribs * 0.15)
            }
            _ => {
                // Broken into blocks that each stand at their own height.
                let f = creases.frequency * 1.5;
                let (a, b, cell) = cells(x * f + wx, y * f + wy, seed, (1., 1.));
                let block = cell * 0.5 + ramp(0., 0.25, b - a) * 0.3;
                let slope = (1. - r).max(0.);
                slope * (0.5 + bulk * 0.5) + block * slope.sqrt() * 0.5 + fine * slope * 0.6
            }
        };
        let land = (ground.sample(x, y) - 0.4) * ground_height;
        smooth_max(shape.max(0.), land, soft)
    });
    let (elevation, gamma) = (node.f("elevation"), node.f("gamma").max(0.01));
    let mut field = field.normalized().map(|v| v.powf(gamma) * elevation);
    if node.has("add_deposition") && node.on("add_deposition") {
        // Scree gathers at the foot of the walls.
        let filled = relaxed(&field, 1.2 * elevation, false, 0.5);
        field = field.zip(&filled, f32::max);
    }
    field
}

fn badlands(node: &Node<'_>) -> Field {
    let f = node.fractal(Layering::Plain);
    let folds = Fractal {
        layering: Layering::Ridged(node.f("k_smoothing")),
        persistence: 0.3 + 0.35 * node.f("rugosity"),
        ..f
    };
    let [ax, ay] = direction(node.f("angle"));
    let ground = node.f("base_noise_amp");
    let hills = Fractal { octaves: 4, ..f };
    let height = node.f("elevation");
    node.make(|x, y| {
        let [wx, wy] = wander(x * f.frequency, y * f.frequency, f.seed);
        // Sharp crests stretched along the angle, over soft hills.
        let (u, v) = (x * ax + y * ay, y * ax - x * ay);
        let crest = folds.sample(u * 0.6 + wx * 0.08, v * 1.4 + wy * 0.08);
        crest * (0.4 + hills.sample(x, y)) + ground * hills.sample(y, x)
    })
    .normalized()
    .map(|v| v * height)
}

fn basalt(node: &Node<'_>) -> Field {
    let f = node.f("Spatial Frequency").max(0.1);
    let seed = node.seed();
    let warp_scale = node.f("warp_kw");
    let bend = |x: f32, y: f32, amount: f32| {
        let [u, v] = wander(x * warp_scale, y * warp_scale, seed ^ 3);
        [x + u * amount / f, y + v * amount / f]
    };
    let curve = |v: f32, gain: f32| super::contrast(v.clamp(0., 1.), gain.max(0.01));
    let large = (
        node.f("large_scale_amp"),
        node.f("large_scale_gain"),
        node.f("large_scale_warp_amp"),
    );
    let medium = (
        node.f("medium_scale_amp"),
        node.f("medium_scale_gain"),
        node.f("medium_scale_warp_amp"),
        f * node.f("medium_scale_kw_ratio"),
    );
    let small = (
        node.f("small_scale_amp"),
        f * node.f("small_scale_kw_ratio"),
        node.f("small_scale_overlay_amp"),
    );
    let rough = Fractal::new(f * node.f("rugosity_kw_ratio"), 4, seed ^ 8);
    let rough_amount = node.f("rugosity_amp");
    let flat = node.on("flatten_activate");
    let (flat_amount, flat_scale) = (node.f("flatten_amp"), f * node.f("flatten_kw_ratio"));
    node.make(|x, y| {
        // Columns: plates of one height with a crack around each, at three scales.
        let plates = |x: f32, y: f32, k: f32, s: u32| {
            let (a, b, cell) = cells(x * k, y * k, seed ^ s, (0.9, 0.9));
            (cell, ramp(0., 0.12, b - a))
        };
        let [u, v] = bend(x, y, large.2);
        let (cell, crack) = plates(u, v, f, 0);
        let mut h = large.0 * curve(cell * 0.7 + crack * 0.3, large.1);
        let [u, v] = bend(x, y, medium.2);
        let (cell, crack) = plates(u, v, medium.3, 21);
        h += medium.0 * curve(cell * 0.6 + crack * 0.4, medium.1);
        let (cell, crack) = plates(x, y, small.1, 22);
        let overlay = 1. + small.2 * (h - 0.5);
        h += small.0 * (cell * 0.5 + crack * 0.5) * overlay;
        h += rough_amount * (rough.sample(x, y) - 0.5);
        if flat {
            let level = noise(x * flat_scale, y * flat_scale, seed ^ 5) * 0.5 + 0.5;
            h = h + (h.min(level) - h) * flat_amount.clamp(0., 1.);
        }
        h
    })
    .normalized()
}

fn steps(node: &Node<'_>) -> Field {
    let (angle, centre) = (node.f("Rotation Angle"), node.place("Center"));
    let shape = Fractal {
        persistence: 0.5 * (1. - node.f("Smoothness")),
        ..Fractal::new(node.f("Spatial Frequency"), 6, node.seed())
    };
    let amount = node.f("Amplitude");
    let count = node.f("Number of Steps").max(1.);
    let (power, slope) = (node.f("Elevation Exponent"), node.f("Outer Slope"));
    let (ratio, gain) = (node.f("Step Width Ratio"), node.f("Transition Shape Gain"));
    let scale = node.f("Overall Scale").max(1e-3);
    let control = node.sampler("control", 0.);
    node.make(|x, y| {
        let u = turned(x, y, centre, angle)[0] / scale
            + (shape.sample(x, y) - 0.5) * 2. * amount
            + control(x, y);
        let t = u + 0.5;
        // Beyond the stairs the ground keeps rising and falling gently.
        let outside = (t - 1.).max(0.) + t.min(0.);
        let s = t.clamp(0., 1.) * count;
        let i = s.floor().min(count - 1.);
        let rise = ramp(1. - ratio.clamp(0.01, 1.), 1., s - i);
        let level = (i + super::contrast(rise, gain.max(0.01))) / count;
        level.powf(power.max(0.01)) + outside * slope
    })
}

/// Slabs that dip one way and break off at their front.
fn plates(node: &Node<'_>) -> Field {
    let f = node.fractal(Layering::Plain);
    let turn = node.f("Propagation Direction (D8)") * 45.;
    let [ax, ay] = direction(turn);
    let (amount, slope) = (node.f("Amplitude"), node.f("Slope"));
    let (finer, blend) = (node.f("Frequency Scale"), node.f("Mix"));
    let soft = node.f("Smoothness");
    let slabs = |x: f32, y: f32, k: f32, seed: u32| {
        let [wx, wy] = wander(x * k, y * k, seed);
        let (u, v) = (x + wx * 0.25 / k, y + wy * 0.25 / k);
        let (a, b, cell) = cells(u * k, v * k, seed, (1., 1.));
        let edge = ramp(0., 0.02 + soft * 0.5, b - a);
        let phase = unit(hash((cell * 1e6) as i32, 1, seed));
        let dip = ((u * ax + v * ay) * k * slope + phase).rem_euclid(1.);
        (cell * 0.5 + dip * 0.5) * edge
    };
    let hills = Fractal { ..f };
    node.make(|x, y| {
        let coarse = slabs(x, y, f.frequency, f.seed);
        let fine = slabs(x, y, f.frequency * finer.max(0.1), f.seed ^ 13);
        let rock = coarse + (fine - coarse) * blend;
        hills.sample(x, y) * (1. - amount) + rock * amount
    })
    .normalized()
}
