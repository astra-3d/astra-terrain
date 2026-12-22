//! Where people live: a square, streets that lead to it, and plots for houses along them.
use super::super::field::{Field, Picture, Points, ramp, smooth};
use super::super::noise::{Fractal, hash, unit};
use super::network::{DRY, EARTH, Nearby, Piece, SITES, along, between, fields};
use super::{Node, Out};
use std::f32::consts::TAU;

/// Worn stones between the houses.
const STONE: [[f32; 3]; 2] = [[0.55, 0.51, 0.44], [0.38, 0.34, 0.29]];
/// The room behind a house and beside it, as a share of its size.
const YARD: f32 = 0.3;

/// A house: both ends of its ridge and the middle of the side that faces the street.
struct House {
    ends: [[f32; 2]; 2],
    door: [f32; 2],
    middle: [f32; 2],
    /// Half of its depth.
    half: f32,
    floor: f32,
}
impl House {
    fn corners(&self) -> [[f32; 2]; 4] {
        let to = [0, 1].map(|i| self.door[i] - self.middle[i]);
        let [a, b] = self.ends;
        [(a, 1.), (b, 1.), (b, -1.), (a, -1.)]
            .map(|(p, side)| [p[0] + side * to[0], p[1] + side * to[1]])
    }
    /// Whether both leave each other some room. Seen along each side of either, there has to
    /// be a gap between them.
    fn clear_of(&self, other: &Self, gap: f32) -> bool {
        let (mine, others) = (self.corners(), other.corners());
        [&mine, &others].iter().any(|c| {
            [(0, 1), (1, 2)].iter().any(|&(i, k)| {
                let far = between(c[i], c[k]).max(1e-9);
                let way = [0, 1].map(|m| (c[k][m] - c[i][m]) / far);
                let span = |c: &[[f32; 2]; 4]| {
                    c.iter()
                        .map(|p| p[0] * way[0] + p[1] * way[1])
                        .fold((f32::MAX, f32::MIN), |(lo, hi), v| (lo.min(v), hi.max(v)))
                };
                let ((a, b), (c, d)) = (span(&mine), span(&others));
                c - b > gap || a - d > gap
            })
        })
    }
}

/// What a town may be built on.
struct Site<'a> {
    ground: &'a Field,
    water: Option<&'a Field>,
    roads: Option<&'a Field>,
    steepest: f32,
}
impl Site<'_> {
    fn dry(&self, [x, y]: [f32; 2]) -> bool {
        let inside = (0. ..=1.).contains(&x) && (0. ..=1.).contains(&y);
        inside && self.water.is_none_or(|w| w.at(x, y) <= DRY)
    }
    fn road(&self, [x, y]: [f32; 2]) -> bool {
        self.roads.is_some_and(|r| r.at(x, y) > 0.3)
    }
    /// Whether a street can go straight from one place to the other.
    fn passable(&self, a: [f32; 2], b: [f32; 2]) -> bool {
        let [from, to] = [a, b].map(|p| self.ground.at(p[0], p[1]));
        (from - to).abs() <= self.steepest * between(a, b)
            && (0..=4).all(|i| self.dry(along(a, b, i as f32 / 4.)))
    }
}

/// The directions of the streets that lead out of the square, in order. Those of the roads
/// that come in are among them.
fn directions(site: &Site, at: [f32; 2], reach: f32, chance: &mut dyn FnMut() -> f32) -> Vec<f32> {
    const STEPS: usize = 120;
    let angle = |i: usize| i as f32 / STEPS as f32 * TAU;
    let on: Vec<bool> = (0..STEPS)
        .map(|i| {
            let (s, c) = angle(i).sin_cos();
            site.road([at[0] + c * reach, at[1] + s * reach])
        })
        .collect();
    let mut found = Vec::new();
    for i in (0..STEPS).filter(|&i| on[i] && !on[(i + STEPS - 1) % STEPS]) {
        let wide = (0..STEPS).take_while(|k| on[(i + k) % STEPS]).count();
        // Along a road, not across it.
        if wide < STEPS / 5 {
            found.push((angle(i) + angle(wide - 1) / 2.).rem_euclid(TAU));
        }
    }
    if found.is_empty() {
        found.push(chance() * TAU);
    }
    let most = TAU / (4.5 + 2.5 * chance());
    loop {
        found.sort_by(f32::total_cmp);
        let gap = |i: usize| {
            let next = found.get(i + 1).copied().unwrap_or(found[0] + TAU);
            next - found[i]
        };
        let widest = (0..found.len()).max_by(|&a, &b| gap(a).total_cmp(&gap(b)));
        let Some(i) = widest.filter(|&i| gap(i) > most * 1.3) else {
            return found;
        };
        let new = found[i] + gap(i) * (0.42 + 0.16 * chance());
        found.push(new.rem_euclid(TAU));
    }
}

pub fn compute(node: &Node<'_>) -> Option<Out> {
    let (h, cloud) = (node.height("elevation")?, node.cloud("sites")?);
    let fit = |name: &str| node.height(name).map(|f| f.resized(h.n));
    let (water, roads) = (fit("water_depth"), fit("road_mask"));
    let calm = h.blurred(0.001);
    let site = Site {
        ground: &calm,
        water: water.as_ref(),
        roads: roads.as_ref(),
        steepest: node.f("Steepest Slope"),
    };
    let (radius, vary) = (node.f("Town Radius"), node.f("Size Variation"));
    let (street, size) = (node.f("Street Width"), node.f("House Size").max(2e-4));
    let (wide, density) = (node.f("Square Size"), node.f("Density"));
    // Drawn at least this wide, so that it does not break into samples.
    let half = (street / 2.).max(0.6 / h.n as f32);

    let mut ways: Vec<Piece> = Vec::new();
    let mut squares: Vec<([f32; 2], f32)> = Vec::new();
    let mut houses: Vec<House> = Vec::new();
    for (town, &[x, y, rank]) in cloud.iter().take(SITES).enumerate() {
        let at = [x, y];
        if !site.dry(at) {
            continue;
        }
        let mut count = 0;
        let mut chance = || {
            count += 1;
            unit(hash(town as i32, count, node.seed()))
        };
        let reach = radius * (1. - vary * (1. - rank.clamp(0., 1.)));
        let open = (wide / 2.).min(reach * 0.4);
        let angles = directions(&site, at, (reach * 0.6).max(open), &mut chance);
        // Two rows of houses fit between one ring of streets and the next.
        let apart = street + size * 3.4;
        let rings = 1 + ((reach - open) / apart).floor().max(0.) as usize;
        let bends: Vec<f32> = angles.iter().map(|_| (chance() - 0.5) * 0.35).collect();
        // Where the streets out of the square cross the rings around it.
        let polar = |k: usize, ring: usize, off: f32| {
            let t = ring as f32 / rings as f32;
            let away = if ring == 0 { 1. } else { 1. + off };
            (
                angles[k] + bends[k] * t * t,
                (open + apart * ring as f32) * away,
            )
        };
        let place = |(angle, far): (f32, f32)| {
            let (s, c) = angle.sin_cos();
            [at[0] + c * far, at[1] + s * far]
        };
        let grid: Vec<Vec<(f32, f32)>> = (0..rings)
            .map(|ring| {
                (0..angles.len())
                    .map(|k| polar(k, ring, (chance() - 0.5) * 0.18))
                    .collect()
            })
            .collect();
        // Streets go on until something is in their way.
        let mut lines: Vec<Vec<[f32; 2]>> = Vec::new();
        let ends: Vec<usize> = (0..angles.len())
            .map(|k| {
                let line: Vec<_> = grid.iter().map(|ring| place(ring[k])).collect();
                let free = line.windows(2).take_while(|p| site.passable(p[0], p[1]));
                let end = free.count();
                lines.push([&[at], &line[..=end]].concat());
                end
            })
            .collect();
        for (ring, spots) in grid.iter().enumerate() {
            for k in 0..spots.len() {
                let next = (k + 1) % spots.len();
                let (from, mut to) = (spots[k], spots[next]);
                if to.0 <= from.0 {
                    to.0 += TAU;
                }
                // Not every way around is a street, and fewer are far out.
                let missing = ring > 0 && chance() < 0.12 + 0.3 * ring as f32 / rings as f32;
                if ends[k] < ring || ends[next] < ring || missing {
                    continue;
                }
                let arc: Vec<_> = (0..=6)
                    .map(|i| {
                        let t = i as f32 / 6.;
                        let mix = |a: f32, b: f32| a + (b - a) * t;
                        place((mix(from.0, to.0), mix(from.1, to.1)))
                    })
                    .collect();
                if arc.windows(2).all(|p| site.passable(p[0], p[1])) {
                    lines.push(arc);
                }
            }
        }
        let first = ways.len();
        for line in &lines {
            ways.extend(line.windows(2).map(|p| Piece {
                a: p[0],
                b: p[1],
                level: [0.; 2],
                half: [half; 2],
                depth: [0.; 2],
                reach: half * 2.,
            }));
        }
        let own = houses.len();
        for line in &lines {
            for side in [-1., 1.] {
                let mut walked = 0.;
                let mut next = size * 0.6;
                for p in line.windows(2) {
                    let long = between(p[0], p[1]);
                    while next < walked + long {
                        let spot = along(p[0], p[1], (next - walked) / long);
                        let (length, deep) = (0.8 + 0.5 * chance(), 0.6 + 0.2 * chance());
                        next += size * (length + 0.25 + 0.5 * chance());
                        let away = between(spot, at) / reach.max(1e-6);
                        if chance() > density * (1.25 - 0.6 * away * away) {
                            continue;
                        }
                        let way = [0, 1].map(|i| (p[1][i] - p[0][i]) / long);
                        let out = [-way[1] * side, way[0] * side];
                        let deep = size * deep / 2.;
                        let back = street / 2. + size * 0.15 + deep;
                        let middle = [0, 1].map(|i| spot[i] + out[i] * back);
                        let end =
                            |s: f32| [0, 1].map(|i| middle[i] + way[i] * s * size * length / 2.);
                        let house = House {
                            ends: [end(-1.), end(1.)],
                            door: [0, 1].map(|i| middle[i] - out[i] * deep),
                            middle,
                            half: deep,
                            floor: calm.at(middle[0], middle[1]),
                        };
                        let corners = house.corners();
                        let probe = corners.iter().chain([&house.middle, &house.door]);
                        let (mut low, mut high) = (f32::MAX, f32::MIN);
                        let mut free = true;
                        for &c in probe {
                            let up = calm.at(c[0], c[1]);
                            (low, high) = (low.min(up), high.max(up));
                            // Some way from the shore as well.
                            let beyond = along(middle, c, 1.8);
                            free &= site.dry(c)
                                && site.dry(beyond)
                                && !site.road(c)
                                && between(c, at) > open
                                && ways[first..]
                                    .iter()
                                    .all(|w| w.near(c[0], c[1]).far > street / 2.);
                        }
                        let level = high - low <= site.steepest * size * length;
                        // Towns close to each other share their ground.
                        let apart = |o: &House| {
                            between(o.middle, middle) > 3. * size || house.clear_of(o, size * 0.12)
                        };
                        if free && level && houses.iter().all(apart) {
                            houses.push(house);
                        }
                    }
                    walked += long;
                }
            }
        }
        // Without a house it is no town.
        if houses.len() == own {
            ways.truncate(first);
        } else {
            squares.push((at, open));
        }
    }

    let plots = Nearby::new(
        (houses.iter())
            .map(|house| Piece {
                a: house.ends[0],
                b: house.ends[1],
                level: [house.floor; 2],
                half: [house.half; 2],
                depth: [0.; 2],
                reach: house.half * 1.5 + size * YARD * 2.,
            })
            .collect(),
    );
    let ways = Nearby::new(ways);
    let ragged = Fractal::new(0.35 / half.max(1e-4), 3, node.seed().wrapping_add(81));
    let soft = (0.9 / (h.n as f32 * half)).max(0.3);
    let [out, built, paved, trodden] = fields(h.n, |x, y, k| {
        let was = h.data[k];
        let given = roads.as_ref().map_or(0., |r| r.data[k]);
        if !site.dry([x, y]) {
            return [was, given, 0., 0.];
        }
        let mut nearest = f32::MAX;
        for p in ways.at(x, y) {
            nearest = nearest.min(p.far / half);
        }
        for &(at, open) in &squares {
            nearest = nearest.min(1. + (between(at, [x, y]) - open) / half);
        }
        let (mut most, mut sum, mut total, mut yard) = (0f32, 0., 0., 0f32);
        for p in plots.at(x, y) {
            // Level below the house, and back to the slope behind the yard.
            let beside = (p.far - p.half * 1.1) / (p.half * 0.4 + size * YARD * 2.);
            let share = 1. - smooth(beside);
            most = most.max(share);
            sum += share * share * p.level;
            total += share * share;
            yard = yard.max(1. - ramp(p.half, p.half + size * YARD, p.far));
        }
        let level = if total > 0. { sum / total } else { was };
        if nearest == f32::MAX && yard <= 0. {
            return [was + (level - was) * most, given, 0., 0.];
        }
        let off = (ragged.sample(x, y) - 0.5) * 0.7;
        let paved = 1. - ramp(1. - soft, 1. + soft, nearest + off);
        let built = given.max(1. - ramp(1., 1.4, nearest)).max(yard);
        [was + (level - was) * most, built, paved, yard]
    });
    let (patches, grain) = (Fractal::new(90., 3, 84), Fractal::new(480., 2, 85));
    let paint = Picture::generate(h.n, |x, y| {
        let (stone, earth) = (paved.at(x, y), trodden.at(x, y));
        // Yards are half overgrown.
        let on = stone.max(earth * 0.55);
        if on <= 0. {
            return [STONE[0][0], STONE[0][1], STONE[0][2], 0.];
        }
        let tone = 0.5 + (patches.sample(x, y) - 0.5) * 1.2 + (grain.sample(x, y) - 0.5) * 0.9;
        let tone = tone.clamp(0., 1.);
        let share = stone / (stone + earth * 0.55);
        let [r, g, b] = [0, 1, 2].map(|i| {
            let of = |c: &[[f32; 3]; 2]| c[0][i] + (c[1][i] - c[0][i]) * tone;
            of(&EARTH) + (of(&STONE) - of(&EARTH)) * share
        });
        [r, g, b, on * 0.95]
    });
    let plans: Points = (houses.iter())
        .flat_map(|house| {
            [house.ends[0], house.ends[1], house.door].map(|p| [p[0], p[1], house.floor])
        })
        .collect();
    Some(vec![
        ("elevation", out.into()),
        ("built_mask", built.into()),
        ("texture", paint.into()),
        ("houses", plans.into()),
    ])
}

#[cfg(test)]
mod tests {
    use super::super::super::defaults;
    use super::super::super::field::Value;
    use super::super::super::library::{find, specs};
    use super::super::{Node, Setting};
    use super::*;

    const N: usize = 256;
    /// The middles of the houses, and what the node made besides them.
    fn town(
        ground: Field,
        water: Option<Field>,
        set: &[(&str, f64)],
    ) -> (Points, Vec<Option<Value>>) {
        let spec = &specs()[find("TownLayout").unwrap()];
        let settings: Vec<_> = (spec.settings.iter())
            .map(|&(kind, name)| {
                let own = set.iter().find(|s| s.0 == name);
                let own = own.map(|s| Setting::Number(s.1));
                (
                    name,
                    own.unwrap_or_else(|| defaults::setting(spec.name, kind, name)),
                )
            })
            .collect();
        // One road from the west to the town.
        let road = Field::generate(N, |x, y| {
            f32::from(u8::from(x < 0.5 && (y - 0.5).abs() < 0.004))
        });
        let sites: Points = vec![[0.5, 0.5, 1.]];
        let inputs = [
            Some(ground.into()),
            Some(sites.into()),
            water.map(Value::from),
            Some(road.into()),
        ];
        let made = super::super::compute(&Node::new(spec, &settings, &inputs, N));
        let Some(Value::Cloud(plans)) = &made[3] else {
            panic!("no houses")
        };
        ((**plans).clone(), made)
    }
    const LARGE: [(&str, f64); 3] = [
        ("Town Radius", 0.1),
        ("House Size", 0.01),
        ("Street Width", 0.008),
    ];

    #[test]
    fn houses_stand_apart_and_beside_the_streets() {
        let (plans, made) = town(Field::constant(N, 0.3), None, &LARGE);
        let houses: Vec<House> = (plans.as_chunks::<3>().0.iter())
            .map(|&[a, b, door]| {
                let [a, b, door] = [a, b, door].map(|p| [p[0], p[1]]);
                let middle = along(a, b, 0.5);
                House {
                    ends: [a, b],
                    door,
                    middle,
                    half: between(middle, door),
                    floor: 0.3,
                }
            })
            .collect();
        assert!((40..400).contains(&houses.len()), "{}", houses.len());
        for (i, a) in houses.iter().enumerate() {
            assert!(houses[..i].iter().all(|b| a.clear_of(b, 0.)));
            // The road stays open, and so does the square.
            assert!(
                a.corners()
                    .iter()
                    .all(|c| c[0] > 0.5 || (c[1] - 0.5).abs() > 0.004)
            );
            assert!(between(a.middle, [0.5, 0.5]) > between(a.middle, a.door));
        }
        let built = made[1].as_ref().unwrap().height().unwrap();
        assert!(built.at(0.5, 0.5) > 0.9 && built.at(0.1, 0.5) > 0.9 && built.at(0.9, 0.9) == 0.);
    }

    #[test]
    fn nobody_builds_in_water_or_on_cliffs() {
        let lake = Field::generate(N, |x, _| if x > 0.53 { 0.1 } else { 0. });
        let (plans, _) = town(Field::constant(N, 0.3), Some(lake), &LARGE);
        assert!(plans.len() > 30 && plans.iter().all(|p| p[0] <= 0.53));
        let cliff = Field::generate(N, |x, _| 0.3 + (x - 0.53).max(0.) * 9.);
        let (plans, _) = town(cliff, None, &LARGE);
        assert!(plans.len() > 30 && plans.iter().all(|p| p[0] < 0.545));
        // The floor is level, and the ground below it too.
        let slope = Field::generate(N, |x, _| 0.3 + 0.8 * x);
        let (plans, made) = town(slope, None, &LARGE);
        let ground = made[0].as_ref().unwrap().height().unwrap();
        assert!(plans.len() > 30);
        for house in plans.as_chunks::<3>().0 {
            assert!(house.iter().all(|p| p[2] == house[0][2]));
            assert!((ground.at(house[2][0], house[2][1]) - house[0][2]).abs() < 4e-3);
        }
    }
}
