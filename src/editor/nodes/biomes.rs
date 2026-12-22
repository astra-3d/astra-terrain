//! What covers a large map: climate, ground materials, and the things that stand on it.
use super::super::field::{Field, Picture, Points, parallel, ramp, smooth};
use super::super::noise::{Fractal, random};
use super::{Node, Out, one};

/// What a [`BiomeMap`](compute) tells apart. The number is the place in this list, and the
/// height on the map is the number as a share of the last one.
pub const BIOMES: [&str; 9] = [
    "water",
    "beach",
    "desert",
    "grassland",
    "forest",
    "rainforest",
    "taiga",
    "tundra",
    "snow",
];
const WATER: usize = 0;
const BEACH: usize = 1;
const DESERT: usize = 2;
const GRASSLAND: usize = 3;
const FOREST: usize = 4;
const RAINFOREST: usize = 5;
const TAIGA: usize = 6;
const TUNDRA: usize = 7;
const SNOW: usize = 8;
const COLORS: [[f32; 3]; 9] = [
    [0.13, 0.33, 0.45],
    [0.80, 0.72, 0.52],
    [0.80, 0.62, 0.38],
    [0.55, 0.60, 0.30],
    [0.26, 0.42, 0.20],
    [0.14, 0.36, 0.20],
    [0.25, 0.38, 0.31],
    [0.55, 0.54, 0.44],
    [0.93, 0.95, 0.97],
];
/// Side of the grid for distances, which need no detail.
const GRID: usize = 256;

pub fn compute(node: &Node<'_>) -> Option<Out> {
    match node.spec.name {
        "BiomeMap" => biomes(node),
        "BiomeMask" => {
            let wanted = node.pick("Biome");
            let map = node.height("biomes")?;
            one("mask", only(map, |b| b == wanted, node.f("Edge Softness")))
        }
        "LayerWeights" => layers(node),
        "ScatterObjects" => scatter(node),
        _ => None,
    }
}

fn height_of(biome: usize) -> f32 {
    biome as f32 / SNOW as f32
}
fn number(height: f32) -> usize {
    ((height * SNOW as f32).round().max(0.) as usize).min(SNOW)
}
/// Where the biomes are that `wanted` asks for.
fn only(map: &Field, wanted: impl Fn(usize) -> bool, softness: f32) -> Field {
    let mask = map.map(|v| f32::from(u8::from(wanted(number(v)))));
    mask.blurred(softness).map(smooth)
}

/// How far a place is from any water, and from water too wide for a river.
struct Shores {
    any: Field,
    open: Field,
}
impl Shores {
    fn new(water: &Field) -> Self {
        // A river may be narrower than a cell.
        let near = water.extreme(0.5 / GRID as f32, true, true).resized(GRID);
        let inland = near.distance(0, |v| v <= 0.);
        // The middle of wide water, and the way from there to its shore.
        const HALF: f32 = 0.02;
        let middle = inland.distance(0, |v| v > HALF);
        Self {
            any: near.distance(0, |v| v > 0.),
            open: middle.map(|v| (v - HALF).max(0.)),
        }
    }
}

fn biomes(node: &Node<'_>) -> Option<Out> {
    let h = node.height("elevation")?;
    let n = h.n;
    let wet = node.sampler("water_depth", 0.);
    let shores = node.height("water_depth").map(Shores::new);
    let rain = node.height("moisture");
    let (warm, cooling) = (node.f("Temperature"), node.f("Height Cooling"));
    let (north, damp) = (node.f("Colder North"), node.f("Moisture"));
    let (beach, wander) = (node.f("Beach Width"), node.f("Border Wander"));
    let noise = |k: u32| Fractal::new(5., 6, node.seed().wrapping_add(k));
    let (heat, clouds) = (noise(7), noise(19));
    let temperature = Field::generate(n, |x, y| {
        let off = (heat.sample(x, y) - 0.5) * wander * 0.4;
        (warm - cooling * h.at(x, y) + north * (y - 0.5) + off).clamp(0., 1.)
    });
    let moisture = Field::generate(n, |x, y| {
        let off = (clouds.sample(x, y) - 0.5) * wander;
        let near = shores
            .as_ref()
            .map_or(0., |s| (-s.any.at(x, y) / 0.06).exp());
        // Around the setting, whether the rain is given or guessed.
        let rain = rain.map_or(0.22 * near + off, |r| r.at(x, y) - 0.5 + off * 0.3);
        (damp + rain).clamp(0., 1.)
    });
    let map = Field::generate(n, |x, y| {
        if wet(x, y) > 1e-5 {
            return height_of(WATER);
        }
        let (t, m) = (temperature.at(x, y), moisture.at(x, y));
        let shore = shores.as_ref().map_or(1., |s| s.open.at(x, y));
        height_of(match t {
            _ if t > 0.3 && shore < beach => BEACH,
            _ if t < 0.16 => SNOW,
            _ if t < 0.3 => TUNDRA,
            _ if t < 0.46 && m > 0.35 => TAIGA,
            _ if t > 0.72 && m < 0.36 => DESERT,
            _ if t > 0.6 && m > 0.72 => RAINFOREST,
            _ if m > 0.5 => FOREST,
            _ => GRASSLAND,
        })
    });
    let paint = Picture {
        n,
        data: (map.data.iter())
            .map(|&v| {
                let [r, g, b] = COLORS[number(v)];
                [r, g, b, 1.]
            })
            .collect(),
    };
    Some(vec![
        ("biomes", map.into()),
        ("temperature", temperature.into()),
        ("moisture", moisture.into()),
        ("texture", paint.into()),
    ])
}

fn layers(node: &Node<'_>) -> Option<Out> {
    let h = node.height("elevation")?;
    let n = h.n;
    let last = (n - 1) as f32;
    let wet = node.sampler("water_depth", 0.);
    let shores = node.height("water_depth").map(Shores::new);
    let (steep, line) = (node.f("Rock Slope").max(1e-3), node.f("Snow Line"));
    let (beach, soft) = (node.f("Sand Width").max(1e-5), node.f("Transition"));
    let rough = node.f("Detail");
    let detail = Fractal::new(40., 5, node.seed());
    // Slopes at a scale that every resolution has.
    let slope = h.blurred(0.002).slope();
    let map = node.height("biomes").map(|m| m.resized(n));
    let of = |wanted: &[usize]| {
        (map.as_ref()).map(|m| only(m, |b| wanted.contains(&b), 0.004 + 0.02 * soft))
    };
    let (dry, cold) = (of(&[DESERT, BEACH]), of(&[SNOW]));
    // [grass, rock, sand, snow]
    let weights = parallel(n, |i, j| {
        let (x, y, k) = (i as f32 / last, j as f32 / last, j * n + i);
        let off = (detail.sample(x, y) - 0.5) * rough;
        let band = |at: f32, wide: f32, v: f32| ramp(at - wide, at + wide, v);
        let given = |mask: &Option<Field>| mask.as_ref().map_or(0., |m| m.data[k]);
        let rock = band(
            steep,
            steep * (0.03 + 0.6 * soft),
            slope.data[k] + off * steep,
        );
        let snow = band(line, 0.005 + 0.15 * soft, h.data[k] + off * 0.2).max(given(&cold));
        // It slides off where it is steep.
        let snow = snow * (1. - rock * 0.7);
        let shore = shores.as_ref().map_or(0., |s| {
            let d = s.open.at(x, y) + off * beach;
            1. - band(beach, beach * (0.05 + 0.6 * soft), d)
        });
        // Grass goes down to the water, so a shore between two samples has no seam of sand.
        let bed = ramp(5e-4, 5e-3, wet(x, y));
        let sand = shore.max(bed).max(given(&dry));
        let rock = rock * (1. - snow);
        let sand = sand * (1. - snow - rock).max(0.);
        [(1. - snow - rock - sand).max(0.), rock, sand, snow]
    });
    // Grass has the colour of what grows there.
    let green = |k: usize| match map.as_ref().map(|m| number(m.data[k])) {
        Some(b @ GRASSLAND..=TUNDRA) => COLORS[b],
        _ => [0.38, 0.47, 0.24],
    };
    let green = Picture {
        n,
        data: (0..n * n)
            .map(|k| {
                let [r, g, b] = green(k);
                [r, g, b, 1.]
            })
            .collect(),
    };
    let green = [0, 1, 2].map(|c| green.channel(c).blurred(0.002 + 0.01 * soft));
    let paint = parallel(n, |i, j| {
        let k = j * n + i;
        let [_, rock, sand, snow] = weights[k];
        let grass = weights[k][0];
        let c: [f32; 3] = std::array::from_fn(|c| {
            grass * green[c].data[k]
                + rock * [0.45, 0.41, 0.37][c]
                + sand * COLORS[BEACH][c]
                + snow * COLORS[SNOW][c]
        });
        [c[0], c[1], c[2], 1.]
    });
    let layer = |c: usize| Field {
        n,
        data: weights.iter().map(|w| w[c]).collect(),
    };
    Some(vec![
        ("texture", Picture { n, data: paint }.into()),
        ("grass", layer(0).into()),
        ("rock", layer(1).into()),
        ("sand", layer(2).into()),
        ("snow", layer(3).into()),
        ("splatmap", Picture { n, data: weights }.into()),
    ])
}

/// What scattered objects look like in the viewport, which knows them by number.
pub const OBJECTS: [&str; 4] = ["broadleaf trees", "conifers", "bushes", "rocks"];

fn scatter(node: &Node<'_>) -> Option<Out> {
    let n = node.n;
    let ground = node.height("elevation").map(|h| h.blurred(0.002));
    let slope = ground.as_ref().map(Field::slope);
    let density = node.sampler("density", 1.);
    let steepest = node.f("Steepest Slope").max(1e-3);
    let (low, high) = node.range("Elevation Range");
    let clear = node.f("Clearance");
    // Water, and whatever else must stay free.
    let away = [("water_depth", 1e-5), ("mask avoid", 0.3)].map(|(name, least)| {
        node.height(name).map(|taken| {
            let near = taken.extreme(0.5 / GRID as f32, true, true).resized(GRID);
            (near.distance(0, |v| v > least), taken, least)
        })
    });
    let clumps = Fractal::new(18., 3, node.seed().wrapping_add(3));
    let clumping = node.f("Clumping");
    let chance = Field::generate(n, |x, y| {
        let mut p = density(x, y).clamp(0., 1.);
        for (far, taken, least) in away.iter().flatten() {
            if taken.at(x, y) > *least || far.at(x, y) < clear {
                return 0.;
            }
        }
        if let (Some(h), Some(slope)) = (&ground, &slope) {
            let v = h.at(x, y);
            let inside = ramp(low - 0.01, low + 0.01, v) * (1. - ramp(high - 0.01, high + 0.01, v));
            p *= inside * (1. - ramp(steepest * 0.7, steepest, slope.at(x, y)));
        }
        let clump = ramp(0.42, 0.58, clumps.sample(x, y));
        p * (1. + (clump - 1.) * clumping)
    });
    let spacing = node.f("Spacing").max(5e-4);
    let (small, large) = node.range("Size Range");
    let mut points: Points = super::geometry::darts(node.seed(), spacing, |_, _, _| spacing);
    let mut i = 0;
    points.retain_mut(|p| {
        i += 1;
        let [keep]: [f32; 1] = random(i, 77, node.seed());
        let here = chance.at(p[0], p[1]);
        // The last ones before open ground stay small.
        p[2] = small + (large - small) * p[2] * (0.5 + 0.5 * here);
        keep < here
    });
    // They are in no order, so what is left is still spread evenly.
    points.truncate(node.i("Most Objects"));
    Some(vec![("cloud", points.into()), ("coverage", chance.into())])
}

#[cfg(test)]
mod tests {
    use super::super::super::field::Value;
    use super::super::super::library::{find, specs};
    use super::super::Setting;
    use super::*;
    use crate::editor::defaults;

    const N: usize = 128;
    fn run(name: &str, inputs: &[(&str, Value)], set: &[(&str, Setting)]) -> Vec<(String, Value)> {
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
        let made = super::super::compute(&Node::new(spec, &settings, &inputs, N));
        (spec.outputs.iter().zip(made))
            .filter_map(|(p, v)| Some((p.1.to_owned(), v?)))
            .collect()
    }
    fn field(out: &[(String, Value)], name: &str) -> Field {
        let (_, value) = out.iter().find(|o| o.0 == name).unwrap();
        (**value.height().unwrap()).clone()
    }
    /// A sea on the left, then ground that rises to a peak on the right.
    fn coast() -> [(&'static str, Value); 2] {
        let ground = Field::generate(N, |x, _| x);
        let water = ground.map(|v| (0.2 - v).max(0.));
        [("elevation", ground.into()), ("water_depth", water.into())]
    }

    #[test]
    fn climate_follows_the_height() {
        let calm = [
            ("Border Wander", Setting::Number(0.)),
            ("Colder North", Setting::Number(0.)),
        ];
        let map = field(&run("BiomeMap", &coast(), &calm), "biomes");
        let at = |x: f32| BIOMES[number(map.at(x, 0.5))];
        assert_eq!(at(0.05), "water");
        assert_eq!(at(0.205), "beach");
        assert_eq!(at(0.97), "snow");
        let temperature = |x: f32| match number(map.at(x, 0.5)) {
            SNOW => 0,
            TUNDRA => 1,
            TAIGA => 2,
            _ => 3,
        };
        let row: Vec<_> = (30..100).map(|i| temperature(i as f32 / 100.)).collect();
        assert!(row.windows(2).all(|w| w[1] <= w[0]), "{row:?}");
    }

    #[test]
    fn masks_of_all_biomes_cover_the_map() {
        let map = field(&run("BiomeMap", &coast(), &[]), "biomes");
        let mut sum = Field::constant(N, 0.);
        for i in 0..BIOMES.len() {
            let set = [
                ("Biome", Setting::Choice(i)),
                ("Edge Softness", Setting::Number(0.)),
            ];
            let mask = run("BiomeMask", &[("biomes", map.clone().into())], &set);
            sum = sum.zip(&field(&mask, "mask"), |a, b| a + b);
        }
        assert_eq!(sum.range(), (1., 1.));
    }

    /// An engine mixes materials by these numbers, so they must add up to one.
    #[test]
    fn weights_of_materials_add_up() {
        let out = run("LayerWeights", &coast(), &[]);
        let parts = ["grass", "rock", "sand", "snow"].map(|name| field(&out, name));
        for k in 0..N * N {
            let sum: f32 = parts.iter().map(|p| p.data[k]).sum();
            assert!((sum - 1.).abs() < 1e-4, "{sum}");
        }
        assert!(parts[2].at(0.1, 0.5) > 0.99, "the sea bed is sand");
        assert!(parts[3].at(0.98, 0.5) > 0.9, "the peak is white");
        assert!(parts[0].at(0.45, 0.5) > 0.5, "between them it is green");
    }

    #[test]
    fn objects_keep_their_distance() {
        let road = Field::generate(N, |_, y| if (y - 0.5).abs() < 0.03 { 1. } else { 0. });
        let mut inputs = coast().to_vec();
        inputs.push(("mask avoid", road.into()));
        let set = [
            ("Spacing", Setting::Number(0.02)),
            ("Clearance", Setting::Number(0.01)),
            ("Size Range", Setting::Range(0.5, 0.8)),
        ];
        let out = run("ScatterObjects", &inputs, &set);
        let Value::Cloud(points) = &out[0].1 else {
            panic!("no points")
        };
        assert!(points.len() > 200, "{}", points.len());
        for (i, a) in points.iter().enumerate() {
            assert!(a[0] > 0.2 && (a[1] - 0.5).abs() > 0.03, "{a:?}");
            assert!((0.5..=0.8).contains(&a[2]));
            let near = |b: &[f32; 3]| (a[0] - b[0]).hypot(a[1] - b[1]) < 0.0199;
            assert!(!points[..i].iter().any(near));
        }
        let few = run(
            "ScatterObjects",
            &inputs,
            &[set[0].clone(), ("Most Objects", Setting::Number(50.))],
        );
        assert!(matches!(&few[0].1, Value::Cloud(p) if p.len() == 50));
    }
}
