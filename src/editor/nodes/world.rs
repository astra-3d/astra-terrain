//! The layout of a large map: where land is, which regions it has, and how they meet.
use super::super::field::{Field, Picture, ramp, smooth};
use super::super::noise::Fractal;
use super::{Node, Out, one};

/// The most regions a map has.
pub const REGIONS: usize = 6;
/// Painted heights above this are land.
const SHORE: f32 = 0.15;
/// Colours that tell regions apart on their map.
const COLORS: [[f32; 3]; REGIONS] = [
    [0.36, 0.62, 0.42],
    [0.84, 0.66, 0.36],
    [0.50, 0.66, 0.86],
    [0.78, 0.42, 0.36],
    [0.62, 0.50, 0.78],
    [0.44, 0.70, 0.68],
];

pub fn compute(node: &Node<'_>) -> Option<Out> {
    match node.spec.name {
        "WorldSketch" => Some(sketch(node)),
        "RegionMap" => regions(node),
        "RegionBlend" => one("output", blend(node)?),
        "RegionMask" => {
            let wanted = node.i("Region");
            let softness = node.f("Edge Softness");
            let mask = (node.height("regions")?).map(|v| f32::from(number(v) == wanted));
            one("mask", mask.blurred(softness).map(smooth))
        }
        _ => None,
    }
}

/// A region's number as a height, so that maps of regions stay between 0 and 1.
fn height_of(region: usize) -> f32 {
    region as f32 / REGIONS as f32
}
/// Which region a height stands for, from 1. 0 is none.
fn number(height: f32) -> usize {
    (height * REGIONS as f32).round().max(0.) as usize
}

/// A painting without its squares: a smooth surface through its neighbourhoods.
fn soft(painting: &Field, x: f32, y: f32) -> f32 {
    let n = painting.n as isize;
    let weights = |t: f32| {
        let u = 1. - t;
        [
            u * u * u / 6.,
            (3. * t * t * t - 6. * t * t + 4.) / 6.,
            (3. * u * u * u - 6. * u * u + 4.) / 6.,
            t * t * t / 6.,
        ]
    };
    let place = |v: f32| {
        let v = v.clamp(0., 1.) * (n - 1) as f32;
        (v.floor() as isize, weights(v.fract()))
    };
    let ((i, wx), (j, wy)) = (place(x), place(y));
    let at = |i: isize, j: isize| {
        let (i, j) = (i.clamp(0, n - 1), j.clamp(0, n - 1));
        painting.data[(j * n + i) as usize]
    };
    let row = |b: usize| -> f32 {
        let j = j + b as isize - 1;
        (0..4).map(|a| wx[a] * at(i + a as isize - 1, j)).sum()
    };
    (0..4).map(|b| wy[b] * row(b)).sum()
}

fn sketch(node: &Node<'_>) -> Out {
    let super::Setting::Canvas(painting) = node.get("Sketch") else {
        return Vec::new();
    };
    let n = node.n;
    let (sea, detail) = (node.f("Sea Level"), node.f("Coast Detail"));
    let (tall, rolling) = (node.f("Mountain Height"), node.f("Hill Height"));
    let seed = node.seed();
    let (frequency, octaves) = (node.f("Spatial Frequency"), node.i("Octaves").max(1) as u32);
    let coast = |k: u32| Fractal::new(6., 7, seed.wrapping_add(k));
    let (east, south, edge) = (coast(101), coast(202), coast(303));
    let ridges = Fractal::new(frequency, octaves, seed).ridged();
    let hills = Fractal::new(frequency * 1.5, octaves, seed.wrapping_add(404));
    // How high the painting is, where the coast and the ranges wander off its lines.
    let painted = Field::generate(n, |x, y| {
        let off = |f: &Fractal| (f.sample(x, y) - 0.5) * detail * 0.16;
        let v = soft(painting, x + off(&east), y + off(&south));
        // Bays and islets near the shore; none in the open sea or on the heights.
        let near = (1. - (v - SHORE).abs() / SHORE).max(0.);
        v + (edge.sample(x, y) - 0.5) * detail * 0.35 * near
    });
    let mountains = painted.map(|v| ramp(0.45, 0.9, v));
    let elevation = Field::generate(n, |x, y| {
        let v = painted.at(x, y);
        if v <= SHORE {
            // The floor drops away from the coast.
            return sea * smooth(v.max(0.) / SHORE);
        }
        let inland = ((v - SHORE) / (1. - SHORE)).min(1.);
        let hill = hills.sample(x, y) * rolling * 0.35 * ramp(0., 0.25, inland);
        let range = mountains.at(x, y) * tall * (0.3 + 0.7 * ridges.sample(x, y));
        sea + (1. - sea) * (0.16 * inland + hill + range * 0.7)
    });
    let water = elevation.map(|v| (sea - v).max(0.));
    // Grows from the beach inland, so that what it scales has no cliff at the sea.
    let land = painted.map(|v| ramp(SHORE, SHORE + 0.25, v));
    vec![
        ("elevation", elevation.into()),
        ("water_depth", water.into()),
        ("land_mask", land.into()),
        ("mountain_mask", mountains.into()),
    ]
}

fn regions(node: &Node<'_>) -> Option<Out> {
    let centres: Vec<[f32; 2]> = match (node.cloud("centers"), node.get("Region Centers")) {
        (Some(cloud), _) => cloud,
        (None, super::Setting::Points(points)) => points,
        _ => return None,
    }
    .iter()
    .take(REGIONS)
    .map(|p| [p[0], p[1]])
    .collect();
    if centres.is_empty() {
        return None;
    }
    let (wander, width) = (node.f("Border Wander") * 0.3, node.f("Border Width"));
    let warp = |k: u32| Fractal::new(node.f("Spatial Frequency"), 6, node.seed().wrapping_add(k));
    let (east, south) = (warp(11), warp(22));
    // The nearest centre, and how far the line to the second nearest is.
    let nearest = |x: f32, y: f32| {
        let p = [
            x + (east.sample(x, y) - 0.5) * wander,
            y + (south.sample(x, y) - 0.5) * wander,
        ];
        let far = |c: &[f32; 2]| (p[0] - c[0]).hypot(p[1] - c[1]);
        let mut best = (0, f32::MAX);
        for (i, c) in centres.iter().enumerate() {
            if far(c) < best.1 {
                best = (i, far(c));
            }
        }
        let own = centres[best.0];
        let line = (centres.iter().enumerate())
            .filter(|(i, _)| *i != best.0)
            .map(|(_, c)| {
                let apart = (c[0] - own[0]).hypot(c[1] - own[1]).max(1e-6);
                (far(c).powi(2) - best.1 * best.1) / (2. * apart)
            })
            .fold(f32::MAX, f32::min);
        (best.0, line)
    };
    let map = Field::generate(node.n, |x, y| height_of(nearest(x, y).0 + 1));
    let borders = Field::generate(node.n, |x, y| {
        1. - ramp(0., width.max(1e-4), nearest(x, y).1)
    });
    let texture = Picture::generate(node.n, |x, y| {
        let (region, line) = nearest(x, y);
        let shade = 0.55 + 0.45 * ramp(0., 0.012, line);
        let [r, g, b] = COLORS[region].map(|c| c * shade);
        [r, g, b, 1.]
    });
    Some(vec![
        ("regions", map.into()),
        ("borders", borders.into()),
        ("texture", texture.into()),
    ])
}

fn blend(node: &Node<'_>) -> Option<Field> {
    let map = node.height("regions")?;
    let (width, strength) = (node.f("Blend Width"), node.f("Strength"));
    let bias = node.f("Height Influence") * 12.;
    let adds = node.pick("Combine") == 0;
    let n = node.n;
    let empty = || Field::constant(n, 0.);
    // Weighted heights, the weights, and how much of a place belongs to connected regions.
    let (mut sum, mut total, mut covered) = (empty(), empty(), empty());
    for i in 1..=REGIONS {
        let Some(land) = node.height(&format!("region {i}")) else {
            continue;
        };
        let here = map.map(|v| f32::from(number(v) == i)).blurred(width);
        covered = covered.zip(&here, |a, b| a + b);
        // High ground reaches further into its neighbour, so that borders follow ridges.
        let weight = here.zip(land, |w, h| smooth(w) * (h.clamp(0., 1.) * bias).exp());
        sum = sum.zip(&weight.zip(land, |w, h| w * h), |a, b| a + b);
        total = total.zip(&weight, |a, b| a + b);
    }
    let mixed = sum.zip(&total, |s, w| if w > 1e-6 { s / w * strength } else { 0. });
    let covered = covered.map(smooth);
    let ground = node.height("background").cloned().unwrap_or_else(empty);
    Some(if adds {
        ground.zip(&mixed.zip(&covered, |m, c| m * c), |a, b| a + b)
    } else {
        let change = mixed.zip(&ground, |m, g| m - g);
        ground.zip(&change.zip(&covered, |d, c| d * c), |a, b| a + b)
    })
}

/// A continent to start from: a range along it, lowlands around it and an island.
pub fn first_sketch(n: usize) -> Field {
    let hill = |x: f32, y: f32, at: [f32; 2], r: [f32; 2]| {
        (-((x - at[0]) / r[0]).powi(2) - ((y - at[1]) / r[1]).powi(2)).exp()
    };
    Field::generate(n, |x, y| {
        let main = 0.55 * hill(x, y, [0.44, 0.46], [0.30, 0.27])
            + 0.30 * hill(x, y, [0.66, 0.62], [0.17, 0.20]);
        // The range runs from the upper left to the lower right.
        let along = (x - 0.45) * 0.8 + (y - 0.44) * 0.6;
        let across = (x - 0.45) * 0.6 - (y - 0.44) * 0.8;
        let range = 0.62 * (-(along / 0.20).powi(2) - (across / 0.055).powi(2)).exp();
        let island = 0.5 * hill(x, y, [0.17, 0.82], [0.09, 0.07]);
        let bay = 0.4 * hill(x, y, [0.40, 0.78], [0.10, 0.10]);
        let v = (main + range - bay).max(island);
        if v < 0.06 { 0. } else { v.clamp(0., 1.) }
    })
}

#[cfg(test)]
mod tests {
    use super::super::super::library::{find, specs};
    use super::super::super::{defaults, field::Value};
    use super::super::{Node, Setting};
    use super::*;

    fn run(name: &str, inputs: &[(&str, Value)], set: &[(&'static str, Setting)]) -> Vec<Field> {
        let spec = &specs()[find(name).unwrap()];
        let settings: Vec<_> = (spec.settings.iter())
            .map(|&(kind, name)| {
                let own = set.iter().find(|s| s.0 == name).map(|s| s.1.clone());
                (
                    name,
                    own.unwrap_or_else(|| defaults::setting(spec.name, kind, name)),
                )
            })
            .collect();
        let inputs: Vec<_> = (spec.inputs.iter())
            .map(|p| inputs.iter().find(|i| i.0 == p.1).map(|i| i.1.clone()))
            .collect();
        (super::super::compute(&Node::new(spec, &settings, &inputs, 64)).iter())
            .filter_map(|v| v.as_ref()?.height().map(|f| (**f).clone()))
            .collect()
    }

    #[test]
    fn a_sketch_has_land_in_a_sea() {
        let [elevation, water, land, _] = &run("WorldSketch", &[], &[])[..] else {
            panic!("four maps");
        };
        // The corners are deep, and the middle is dry.
        assert!(water.at(0., 0.) > 0.1 && land.at(0., 0.) == 0.);
        assert!(water.at(0.45, 0.44) == 0. && land.at(0.45, 0.44) == 1.);
        assert!(elevation.range().1 <= 1. && elevation.range().0 >= 0.);
        let share = land.mean();
        assert!((0.2..0.7).contains(&share), "{share}");
    }

    /// Far from a border each region has its own ground, and the way between has no step.
    #[test]
    fn regions_meet_without_a_step() {
        let map = Field::generate(64, |x, _| height_of(if x < 0.5 { 1 } else { 2 }));
        let flat = |v: f32| Value::from(Field::constant(64, v));
        let inputs = [
            ("regions", map.into()),
            ("region 1", flat(0.2)),
            ("region 2", flat(0.8)),
        ];
        let set = [
            ("Strength", Setting::Number(1.)),
            ("Combine", Setting::Choice(1)),
            ("Blend Width", Setting::Number(0.1)),
        ];
        let out = run("RegionBlend", &inputs, &set).remove(0);
        assert!((out.at(0.05, 0.5) - 0.2).abs() < 1e-3);
        assert!((out.at(0.95, 0.5) - 0.8).abs() < 1e-3);
        let row: Vec<f32> = (0..64).map(|i| out.at(i as f32 / 63., 0.5)).collect();
        assert!(
            row.windows(2)
                .all(|p| p[1] - p[0] > -1e-4 && p[1] - p[0] < 0.12)
        );
    }

    #[test]
    fn a_region_without_ground_keeps_the_background() {
        let map = Field::generate(64, |x, _| height_of(if x < 0.5 { 1 } else { 2 }));
        let inputs = [
            ("regions", map.into()),
            ("background", Field::constant(64, 0.3).into()),
            ("region 1", Field::constant(64, 0.9).into()),
        ];
        let out = run("RegionBlend", &inputs, &[]).remove(0);
        assert!((out.at(0.95, 0.5) - 0.3).abs() < 1e-3);
        assert!(out.at(0.05, 0.5) > 0.35);
    }

    #[test]
    fn masks_of_all_regions_cover_the_map() {
        let map = run("RegionMap", &[], &[]).remove(0);
        let mut sum = Field::constant(64, 0.);
        for i in 1..=REGIONS {
            let set = [
                ("Region", Setting::Number(i as f64)),
                ("Edge Softness", Setting::Number(0.)),
            ];
            let mask = run("RegionMask", &[("regions", map.clone().into())], &set).remove(0);
            sum = sum.zip(&mask, |a, b| a + b);
        }
        assert_eq!(sum.range(), (1., 1.));
    }
}
