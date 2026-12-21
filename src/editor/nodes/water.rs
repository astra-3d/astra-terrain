//! Lakes, rivers, snow, lava and the coast.
use super::super::field::{Field, neighbours, parallel, ramp, smooth_max};
use super::{Node, Out, direction, one, profile};
use std::collections::BinaryHeap;

pub fn compute(node: &Node<'_>) -> Option<Out> {
    let n = node.n;
    let name = node.spec.name;
    let ground = node
        .height("elevation")
        .or_else(|| node.height("input"))
        .or_else(|| node.height("elevation_in"));
    let depth = match name {
        "CoastalErosionDiffusion" => return diffusion(node),
        "CoastalErosionProfile" => return coast(node),
        "FlatbedCarve" => return carve(node),
        "FlowSimulationViscous" => return lava(node),
        "SnowSimulation" => return snow(node),
        "FlowSimulation" => rain(node, ground?),
        "MergeWaterDepths" => {
            let (a, b) = (node.height("depth1"), node.height("depth2"));
            let k = node.f("k_smooth");
            match (a, b) {
                // Rounding must not wet dry ground.
                (Some(a), Some(b)) => a.zip(b, |a, b| {
                    if a.max(b) > 0. {
                        smooth_max(a, b, k)
                    } else {
                        0.
                    }
                }),
                (a, b) => a.or(b)?.clone(),
            }
        }
        "SnowMeltingMap" => return one("melting_map", melting(node, ground?)),
        "WaterDepthDryOut" => {
            let ratio = node.f("dry_out_ratio");
            let share = node.sampler("mask", 1.);
            node.height("depth")?
                .each(|d, x, y| d * (1. - ratio * share(x, y)).max(0.))
        }
        "WaterElevationFromDepth" => {
            let (h, d) = (ground?, node.height("water_depth")?);
            return one("water_elevation", h.zip(d, |h, d| h + d));
        }
        "WaterMask" => {
            let (h, d) = (ground?, node.height("water_depth")?);
            let more = node.f("Additional Water Depth").max(1e-4);
            // How deep a place would be if the water stood a little higher.
            let level = spread_level(h, d);
            let mask = h.zip(&level, |h, l| ramp(-more, 0., l - h));
            return one("mask", mask);
        }
        "FloodingUniformLevel" => {
            let level = node.f("Elevation");
            ground?.map(|v| (level - v).max(0.))
        }
        "FloodingFromBoundaries" => {
            let h = ground?;
            let mut starts = Vec::new();
            for k in 0..n {
                for (on, at) in [
                    ("from_north", k),
                    ("from_south", (n - 1) * n + k),
                    ("from_west", k * n),
                    ("from_east", k * n + n - 1),
                ] {
                    if node.on(on) {
                        starts.push(at);
                    }
                }
            }
            let level = node.f("elevation");
            flood(h, &starts, |_| level)
        }
        "FloodingFromPoint" => {
            let h = ground?;
            let least = node.f("depth_min");
            let mut out = Field::constant(n, 0.);
            for p in node.cloud("cloud")? {
                let [i, j] = [p[0], p[1]].map(|v| (v.clamp(0., 1.) * (n - 1) as f32) as usize);
                let start = j * n + i;
                let level = h.data[start] + least;
                out = out.zip(&flood(h, &[start], |_| level), f32::max);
            }
            out
        }
        "FloodingLakeSystem" => {
            let h = ground?;
            let lakes = h.filled(0.).zip(h, |a, b| a - b);
            without_small(&lakes, node.f("mininal_radius"))
        }
        "WaterDepthFromMask" => {
            let (h, mask) = (ground?, node.height("water_mask")?);
            let level = node.f("Mask Activation Threshold");
            let wet: Vec<bool> = mask.resized(n).data.iter().map(|&v| v > level).collect();
            // The surface between the shores, as smooth as a stretched skin.
            let mut surface = h.data.clone();
            let over = node.f("Relaxation Factor").clamp(0.1, 1.95);
            let limit = node.f("Convergence Tolerance") * 0.01;
            for _ in 0..node.i("Max Iterations") {
                let mut change = 0f32;
                for k in 0..n * n {
                    if !wet[k] {
                        continue;
                    }
                    let (mut sum, mut count) = (0., 0.);
                    for m in neighbours(n, k) {
                        sum += surface[m];
                        count += 1.;
                    }
                    let step = (sum / count - surface[k]) * over;
                    surface[k] += step;
                    change = change.max(step.abs());
                }
                if change < limit {
                    break;
                }
            }
            Field {
                n,
                data: (0..n * n)
                    .map(|k| {
                        if wet[k] {
                            (surface[k] - h.data[k]).max(0.)
                        } else {
                            0.
                        }
                    })
                    .collect(),
            }
        }
        _ => return None,
    };
    one("water_depth", depth)
}

/// Water at a level, wherever it can get to from the starts.
fn flood(h: &Field, starts: &[usize], level: impl Fn(usize) -> f32) -> Field {
    let n = h.n;
    let mut out = Field::constant(n, 0.);
    let mut stack: Vec<usize> = Vec::new();
    let mut seen = vec![false; n * n];
    for &k in starts {
        if !seen[k] && h.data[k] < level(k) {
            seen[k] = true;
            stack.push(k);
        }
    }
    while let Some(k) = stack.pop() {
        out.data[k] = level(k) - h.data[k];
        for m in neighbours(n, k) {
            if !seen[m] && h.data[m] < level(m) {
                seen[m] = true;
                stack.push(m);
            }
        }
    }
    out
}

/// Keeps bodies of water at least as large as a disc of this radius.
fn without_small(depth: &Field, radius: f32) -> Field {
    let n = depth.n;
    let least = std::f32::consts::PI * (radius * n as f32).powi(2);
    let (group, sizes) = depth.groups(|v| v > 1e-5);
    Field {
        n,
        data: (0..n * n)
            .map(|k| {
                if sizes[group[k] as usize] as f32 >= least && group[k] > 0 {
                    depth.data[k]
                } else {
                    0.
                }
            })
            .collect(),
    }
}

/// The level of the nearest water at every place.
fn spread_level(h: &Field, depth: &Field) -> Field {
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
    let n = h.n;
    let mut level = vec![f32::MIN; n * n];
    let mut queue = BinaryHeap::new();
    let mut best = vec![f32::MAX; n * n];
    let water = depth.resized(n);
    for k in 0..n * n {
        if water.data[k] > 1e-5 {
            level[k] = h.data[k] + water.data[k];
            best[k] = 0.;
            queue.push(Next(0., k as u32));
        }
    }
    while let Some(Next(d, k)) = queue.pop() {
        let k = k as usize;
        if d > best[k] {
            continue;
        }
        for m in neighbours(n, k) {
            let straight = m.abs_diff(k) == 1 || m.abs_diff(k) == n;
            let far = d + if straight { 1. } else { 1.414 };
            if far < best[m] {
                best[m] = far;
                level[m] = level[k];
                queue.push(Next(far, m as u32));
            }
        }
    }
    Field { n, data: level }
}

/// Where the water, snow or lava of a simulation starts.
fn supply(node: &Node<'_>, h: &Field) -> Field {
    if let Some(map) = node.height("depth_map") {
        return map.resized(h.n);
    }
    let (lo, hi) = h.range();
    let span = (hi - lo).max(1e-6);
    match node.pick("Predefined Depth Map") {
        1 => h.map(|v| ramp(0.6, 0.9, (v - lo) / span)),
        2 => h.map(|v| 1. - ramp(0.1, 0.4, (v - lo) / span)),
        3 => h.slope().normalized(),
        4 => h.each(|_, x, y| (-((x - 0.5).powi(2) + (y - 0.5).powi(2)) * 60.).exp()),
        _ => Field::constant(h.n, 1.),
    }
}

/// Moves a layer over the ground: each round, every place gives to its lower neighbours
/// what `speed` allows. A layer keeps still below the slope `rest`.
fn settle(
    ground: &Field,
    layer: Field,
    rounds: usize,
    rest: impl Fn(f32) -> f32 + Sync,
    speed: impl Fn(f32) -> f32 + Sync,
) -> Field {
    let n = ground.n;
    let mut now = layer;
    for _ in 0..rounds {
        let old = now;
        // What place `k` gives to `m`. Both ask the same question, so nothing is lost.
        let gives = |k: usize, m: usize| {
            let d = old.data[k];
            if d <= 0. {
                return 0.;
            }
            let fall = ground.data[k] + d - ground.data[m] - old.data[m];
            let over = fall - rest(d) / n as f32;
            (over.max(0.) * 0.2 * speed(d)).min(d * 0.25)
        };
        let data = parallel(n, |x, y| {
            let k = y * n + x;
            let mut d = old.data[k];
            for (inside, m) in [
                (x > 0, k.wrapping_sub(1)),
                (x + 1 < n, k + 1),
                (y > 0, k.wrapping_sub(n)),
                (y + 1 < n, k + n),
            ] {
                if inside {
                    d += gives(m, k) - gives(k, m);
                }
            }
            d.max(0.)
        });
        now = Field { n, data };
    }
    now
}
/// [`settle`] on small grids first, so that it reaches as far at every resolution. The
/// stride is how many rounds the finest grid leaves out.
fn settle_all(
    ground: &Field,
    layer: &Field,
    duration: f32,
    stride: usize,
    rest: impl Fn(f32) -> f32 + Sync,
    speed: impl Fn(f32) -> f32 + Sync,
) -> Field {
    let n = ground.n;
    let rounds = (duration * 400.).round().max(1.) as usize;
    let mut out: Option<Field> = None;
    for size in [128, 256, 512, n] {
        if size > n || (size == n && out.as_ref().is_some_and(|o| o.n == n)) {
            continue;
        }
        let base = ground.resized(size);
        let start = match &out {
            Some(out) => {
                // Carry over the surface, not the depth: the finer ground has new hollows.
                let coarse = ground
                    .resized(out.n)
                    .zip(out, |g, d| if d > 1e-5 { g + d } else { g });
                let water = out.resized(size);
                base.zip(&coarse.resized(size), |g, s| (s - g).max(0.))
                    .zip(&water, |a, b| if b > 1e-5 { a } else { 0. })
            }
            None => layer.resized(size),
        };
        let rounds = match size {
            128 => rounds,
            256 => rounds / 2,
            _ => rounds / 4 / stride.max(1),
        };
        out = Some(settle(&base, start, rounds.max(1), &rest, &speed));
    }
    out.expect("at least one size").resized(n)
}

fn rain(node: &Node<'_>, h: &Field) -> Field {
    let first = node.f("Initial Water Depth");
    let start = match node.height("water_depth_in") {
        Some(depth) => depth.resized(h.n),
        None => supply(node, h).map(|v| v * first),
    };
    let duration = node.f("Simulation Duration");
    let stride = node.i("Solver Iteration Stride");
    let mut out = settle_all(h, &start, duration, stride, |_| 0., |_| 1.);
    if node.on("Enable Flux Diffusion") {
        // Evens the surface out where there is water.
        let k = node.f("Flux Diffusion Strength").clamp(0., 1.);
        let level = spread_level(h, &out);
        let even = level.blurred(finest(h.n, 0.01));
        out = Field {
            n: h.n,
            data: (0..out.data.len())
                .map(|i| {
                    let d = out.data[i];
                    if d > 1e-5 {
                        (d + (even.data[i] - level.data[i]) * k).max(0.)
                    } else {
                        0.
                    }
                })
                .collect(),
        };
    }
    let dry = node.f("Dry-Out Threshold Ratio") * first;
    out = out.map(|d| if d > dry { d } else { 0. });
    if node.on("Remove Small Flow Regions") {
        out = without_small(&out, node.f("Minimum Lake Radius"));
    }
    if node.on("Enable Filtering") {
        let blurred = out.blurred(node.f("Filter Radius"));
        out = out.zip(&blurred, |a, b| if a > 0. { b } else { 0. });
    }
    out
}

fn lava(node: &Node<'_>) -> Option<Out> {
    let h = node.height("elevation_in")?;
    let first = node.f("Initial Material Depth").max(1e-4);
    let start = match node.height("depth_in") {
        Some(depth) => depth.resized(h.n),
        None => supply(node, h).map(|v| v * first),
    };
    // Thick material stops on slopes that water would run down, and thin layers stick.
    let power = node.f("Flow Power").max(0.05);
    let mut depth = settle_all(
        h,
        &start,
        node.f("Simulation Duration"),
        node.i("Solver Iteration Stride"),
        |d| 0.4 * (1. - (d / first).min(1.)),
        |d| (d / first).min(1.).powf(power),
    );
    if node.on("Enable Post Filtering") {
        depth = depth.blurred(node.f("Filter Radius"));
    }
    if node.on("Rebase Depth to Zero") {
        let low = depth.range().0;
        depth = depth.map(|d| d - low);
    }
    Some(vec![
        ("elevation", h.zip(&depth, |h, d| h + d).into()),
        ("depth", depth.into()),
    ])
}

/// Where the sun and the height melt snow.
fn melting(node: &Node<'_>, h: &Field) -> Field {
    let [gx, gy] = h.gradient();
    let [sx, sy] = direction(node.f("Sun Azimuth"));
    let (across, up) = node.f("Sun Zenith").to_radians().sin_cos();
    let (aspect, height, steep) = (
        node.f("Aspect Strength"),
        node.f("Elevation Strength"),
        node.f("Slope Strength"),
    );
    let (height_power, steep_power) = (node.f("Elevation Exponent"), node.f("Slope Exponent"));
    let (a, b) = node.range("Melt Elevation Range");
    let (lo, hi) = h.range();
    let total = (aspect + height + steep).max(1e-6);
    h.each(|v, x, y| {
        let (u, w) = (gx.at(x, y), gy.at(x, y));
        let length = (1. + u * u + w * w).sqrt();
        let sun = ((up - (u * sx + w * sy) * across) / length).clamp(0., 1.);
        let t = (v - lo) / (hi - lo).max(1e-6);
        // Everything melts below the range and nothing above it.
        let low = 1. - ((t - a) / (b - a).max(1e-6)).clamp(0., 1.);
        let slope = (u.hypot(w) / 3.).min(1.);
        (aspect * sun
            + height * low.powf(height_power.max(0.01))
            + steep * slope.powf(steep_power.max(0.01)))
            / total
    })
}

fn snow(node: &Node<'_>) -> Option<Out> {
    let h = node.height("elevation_in")?;
    let amount = node.f("Snow Amount");
    let fallen = supply(node, h).map(|v| v * amount);
    let before = node.height("snow_depth_in");
    let mut start = match before {
        Some(old) => fallen.zip(old, |a, b| a + b),
        None => fallen,
    };
    let melt = node.f("Melting Strength");
    if let Some(map) = node.height("melting_map") {
        start = start.zip(map, |d, m| (d - m * melt * amount * 2.).max(0.));
    }
    let (rest, boost) = (node.f("Base Repose Slope"), node.f("Depth Repose Boost"));
    let (slide, stiff) = (node.f("Avalanche Strength"), node.f("Depth Stiffening"));
    let deep = amount.max(1e-4);
    let (duration, stride) = (node.f("Simulation Duration"), node.i("Solver Stride"));
    let mut depth = settle_all(
        h,
        &start,
        duration,
        stride,
        |d| rest * (1. + boost * (d / deep).min(4.)),
        |d| slide / (1. + stiff * (d / deep).min(4.)),
    );
    if node.on("Enable Thermal Relaxation") {
        // A slow creep on gentler slopes.
        let gentle = rest * node.f("Thermal Repose Ratio");
        let creep = node.f("Thermal Creep Strength");
        depth = settle_all(h, &depth, duration * 0.5, stride, |_| gentle, |_| creep);
    }
    if node.on("Rebase Snow to Zero") {
        let low = depth.range().0;
        depth = depth.map(|d| d - low);
    }
    Some(vec![
        ("elevation", h.zip(&depth, |h, d| h + d).into()),
        ("snow_depth", depth.into()),
    ])
}

/// A radius that still does something on a small grid.
fn finest(n: usize, radius: f32) -> f32 {
    radius.max(1. / n as f32)
}

fn diffusion(node: &Node<'_>) -> Option<Out> {
    let h = node.height("elevation_in")?;
    let water = node.height("water_depth_in")?;
    let more = node.f("Additional Depth").max(1e-4);
    let level = spread_level(h, water);
    // Only the strip the waves can reach is worn smooth.
    let strip = h.zip(&level, |h, l| 1. - ramp(more * 0.5, more, (h - l).abs()));
    let strip = node
        .height("mask")
        .map_or(strip.clone(), |m| strip.zip(m, |a, b| a * b));
    let mut out = h.clone();
    for _ in 0..node.i("Iterations").clamp(1, 200) {
        let blurred = out.blurred(finest(h.n, 0.004));
        let change = blurred.zip(&out, |b, a| b - a);
        out = out.zip(&change.zip(&strip, |c, s| c * s), |a, c| a + c);
    }
    let depth = level.zip(&out, |l, h| (l - h).max(0.));
    let depth = depth.zip(water, |d, w| if w > 0. || d < more { d } else { 0. });
    let mask = depth.map(|d| if d > 1e-5 { 1. } else { 0. });
    Some(vec![
        ("elevation", out.into()),
        ("water_depth", depth.into()),
        ("water_mask", mask.into()),
    ])
}

/// Cuts a beach and the cliff behind it into the shore.
fn coast(node: &Node<'_>) -> Option<Out> {
    let h = node.height("elevation_in")?;
    let water = node.height("water_depth_in")?.resized(h.n);
    let own = node.own_noise();
    let noise = node.sampler("noise", 0.);
    let level = spread_level(h, &water);
    let onshore = water.distance(0, |d| d > 1e-5);
    let offshore = water.distance(0, |d| d <= 1e-5);
    let width = node.f("Ground Shore Width").max(1e-3);
    let under = (width * node.f("Water Shore Width Ratio")).max(1e-3);
    let slope = node.f("Shore Slope");
    let scarp = node.f("Scarp Extent").max(1e-3);
    let ground = h.each(|v, x, y| {
        let shift = own.as_ref().map_or(0., |f| f.at(x, y)) + noise(x, y) * 0.1;
        let level = level.at(x, y);
        let wide = width * (1. + shift).max(0.1);
        let (d, e) = (onshore.at(x, y), offshore.at(x, y));
        if e > 0. {
            // The bed rises gently to the beach.
            let bed = level - e * slope;
            return v + (v.max(bed) - v) * (1. - ramp(0., under, e));
        }
        let beach = level + d * slope;
        // Past the beach a cliff leads back to the old ground.
        v.min(beach + (v - beach).max(0.) * ramp(wide, wide + scarp, d))
    });
    let mut out = node.masked(h, ground);
    let shore = onshore.zip(&offshore, |d, e| {
        if e > 0. {
            1. - ramp(0., under, e)
        } else {
            1. - ramp(width * 0.9, width * 1.1, d)
        }
    });
    if node.on("Enable Shore Smoothing") {
        for _ in 0..node.i("Iterations").min(100) {
            let change = out.blurred(finest(h.n, 0.003)).zip(&out, |b, a| b - a);
            out = out.zip(&change.zip(&shore, |c, s| c * s), |a, c| a + c);
        }
    }
    let soft = node.f("Scarp Mask Transition").max(1e-3) * scarp;
    let cliff = onshore.map(|d| {
        ramp(width - soft, width, d) * (1. - ramp(width + scarp, width + scarp + soft, d))
    });
    let shore = if node.on("Solid Shore Mask") {
        shore.map(|v| if v > 0. { 1. } else { 0. })
    } else {
        shore
    };
    let depth = level.zip(&out, |l, h| (l - h).max(0.));
    let depth = depth.zip(&onshore, |d, far| if far < width { d } else { 0. });
    Some(vec![
        ("elevation", out.into()),
        ("water_depth", depth.into()),
        ("scarp_mask", cliff.into()),
        ("shore_mask", shore.into()),
    ])
}

/// A road or river bed along a path.
fn carve(node: &Node<'_>) -> Option<Out> {
    let (h, path) = (node.height("input")?, node.path("path")?);
    let half = node.f("Bed Half-Width").max(1e-4);
    let (depth, base) = (node.f("Bed Depth"), node.f("Bed Base Height"));
    let reach = half * (1. + node.f("Falloff Width Ratio").max(0.));
    let outer = node.f("Outer Linear Slope");
    let keep = node.on("Preserve Bed Shape");
    let (kind, sharp) = (node.pick("Profile Type"), node.f("Profile Sharpness"));
    let dr = node.sampler("dr", 0.);
    // The bed follows the ground under the path, averaged along it.
    let calm = h.blurred(half);
    let near = super::geometry::Rails::new(path);
    let cells = parallel(h.n, |i, j| {
        let last = (h.n - 1) as f32;
        let (x, y) = (i as f32 / last, j as f32 / last);
        let v = h.data[j * h.n + i];
        let Some((d, _, at)) = near.nearest(x, y) else {
            return (v, 0.);
        };
        let d = (d + dr(x, y) * half).max(0.);
        let t = ((d - half) / (reach - half).max(1e-6)).clamp(0., 1.);
        let share = profile(kind, t, sharp);
        let mut bed = calm.at(at[0], at[1]) + base - depth;
        if !keep {
            // Rounded instead of flat.
            bed += depth * 0.5 * (d / half).min(1.).powi(2);
        }
        bed += (d - half).max(0.) * outer;
        (v + (bed - v) * share, share)
    });
    let field = |f: fn(&(f32, f32)) -> f32| Field {
        n: h.n,
        data: cells.iter().map(f).collect(),
    };
    // Each piece of the path has a height of its own, which must not show as steps.
    let change = field(|c| c.0).zip(h, |a, b| a - b).blurred(half * 0.5);
    Some(vec![
        ("output", h.zip(&change, |v, c| v + c).into()),
        ("mask", field(|c| c.1).into()),
    ])
}
