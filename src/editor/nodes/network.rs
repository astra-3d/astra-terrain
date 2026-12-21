//! What connects a large map: rivers, places to live and the roads between them.
//!
//! The layout is found on a grid of a fixed size, so drafts and every resolution have the same
//! rivers and roads. Only their beds are cut at full size.
use super::super::field::{
    EIGHT, Field, Line, Picture, Points, neighbours, parallel, ramp, smooth,
};
use super::super::noise::Fractal;
use super::{Node, Out};
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap};

/// Side of the grid that rivers and roads are found on.
const GRID: usize = 256;
const CELL: f32 = 1. / (GRID - 1) as f32;
/// Less water than this is dry.
const DRY: f32 = 1e-5;
/// The most sites that roads connect.
const SITES: usize = 64;
const EARTH: [f32; 3] = [0.60, 0.50, 0.37];

pub fn compute(node: &Node<'_>) -> Option<Out> {
    match node.spec.name {
        "RiverNetwork" => rivers(node),
        "PlaceSites" => sites(node),
        "FlattenSite" => flatten(node),
        "RoadNetwork" => roads(node),
        _ => None,
    }
}

fn coarse(field: &Field) -> Field {
    field.blurred(0.5 * CELL).resized(GRID)
}
/// Where water is on the grid. No river is too narrow for it.
fn wet_cells(water: Option<&Field>) -> Vec<bool> {
    water.map_or_else(
        || vec![false; GRID * GRID],
        |w| {
            let near = w.extreme(0.5 * CELL, true, true).resized(GRID);
            near.data.iter().map(|&v| v > DRY).collect()
        },
    )
}
fn place(k: usize) -> [f32; 2] {
    [(k % GRID) as f32 * CELL, (k / GRID) as f32 * CELL]
}
fn cell(x: f32, y: f32) -> usize {
    let [i, j] = [x, y].map(|v| (v.clamp(0., 1.) / CELL).round() as usize);
    j * GRID + i
}
fn between(a: [f32; 2], b: [f32; 2]) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// Lines that share their corners, by the cells they were found on.
struct Web {
    /// Where each corner is, and what it is connected to.
    corners: BTreeMap<usize, ([f32; 2], Vec<usize>)>,
}
impl Web {
    fn new(edges: &BTreeSet<(usize, usize)>) -> Self {
        let mut corners = BTreeMap::new();
        for &(a, b) in edges {
            for (from, to) in [(a, b), (b, a)] {
                let corner = corners
                    .entry(from)
                    .or_insert_with(|| (place(from), Vec::new()));
                corner.1.push(to);
            }
        }
        Self { corners }
    }
    fn at(&self, k: usize) -> [f32; 2] {
        self.corners.get(&k).map_or_else(|| place(k), |c| c.0)
    }
    /// Rounds the lines. Ends and forks stay, so that nothing comes apart.
    fn relax(&mut self, times: usize, fixed: impl Fn(usize) -> bool) {
        for _ in 0..times {
            let moved: Vec<_> = (self.corners.iter())
                .filter(|(k, c)| c.1.len() == 2 && !fixed(**k))
                .map(|(&k, c)| {
                    let (a, b) = (self.at(c.1[0]), self.at(c.1[1]));
                    let to = [0, 1].map(|i| c.0[i] * 0.5 + (a[i] + b[i]) * 0.25);
                    (k, to)
                })
                .collect();
            for (k, to) in moved {
                self.corners.get_mut(&k).expect("just seen").0 = to;
            }
        }
    }
}

/// A straight piece of a river or road, with values at both ends.
#[derive(Clone, Copy)]
struct Piece {
    a: [f32; 2],
    b: [f32; 2],
    level: [f32; 2],
    /// Half of the width.
    half: [f32; 2],
    depth: [f32; 2],
    /// How far from the middle it changes the ground.
    reach: f32,
}
/// What a [`Piece`] is at the place on it that is nearest.
struct Near {
    far: f32,
    level: f32,
    half: f32,
    depth: f32,
}
impl Piece {
    fn near(&self, x: f32, y: f32) -> Near {
        let along = [self.b[0] - self.a[0], self.b[1] - self.a[1]];
        let long = (along[0].powi(2) + along[1].powi(2)).max(1e-12);
        let t = ((x - self.a[0]) * along[0] + (y - self.a[1]) * along[1]) / long;
        let t = t.clamp(0., 1.);
        let mix = |v: [f32; 2]| v[0] + (v[1] - v[0]) * t;
        Near {
            far: between([x, y], [self.a[0] + along[0] * t, self.a[1] + along[1] * t]),
            level: mix(self.level),
            half: mix(self.half),
            depth: mix(self.depth),
        }
    }
}
/// The pieces by the squares of the map they reach into.
struct Nearby {
    pieces: Vec<Piece>,
    squares: Vec<Vec<u32>>,
}
impl Nearby {
    const SIDE: usize = 64;
    fn new(pieces: Vec<Piece>) -> Self {
        let mut squares = vec![Vec::new(); Self::SIDE * Self::SIDE];
        for (i, p) in pieces.iter().enumerate() {
            let [across, down] = [0, 1].map(|k| {
                let low = Self::square(p.a[k].min(p.b[k]) - p.reach);
                low..=Self::square(p.a[k].max(p.b[k]) + p.reach)
            });
            for y in down {
                for x in across.clone() {
                    squares[y * Self::SIDE + x].push(i as u32);
                }
            }
        }
        Self { pieces, squares }
    }
    fn square(v: f32) -> usize {
        ((v * Self::SIDE as f32).max(0.) as usize).min(Self::SIDE - 1)
    }
    fn at(&self, x: f32, y: f32) -> impl Iterator<Item = Near> + '_ {
        let square = &self.squares[Self::square(y) * Self::SIDE + Self::square(x)];
        (square.iter().map(|&i| &self.pieces[i as usize])).filter_map(move |p| {
            let near = p.near(x, y);
            (near.far < p.reach).then_some(near)
        })
    }
}
/// Three fields at once, computed from the place and the number of a cell.
fn three(n: usize, f: impl Fn(f32, f32, usize) -> [f32; 3] + Sync) -> [Field; 3] {
    let last = (n - 1) as f32;
    let all = parallel(n, |i, j| f(i as f32 / last, j as f32 / last, j * n + i));
    std::array::from_fn(|k| Field {
        n,
        data: all.iter().map(|v| v[k]).collect(),
    })
}

fn rivers(node: &Node<'_>) -> Option<Out> {
    let h = node.height("elevation")?;
    let water = node.height("water_depth").map(|w| w.resized(h.n));
    let (count, seed) = (node.i("River Count"), node.seed());
    let (width, deep) = (node.f("River Width"), node.f("River Depth"));
    let (valley, meander) = (node.f("Valley Ratio").max(0.), node.f("Meander"));
    // Springs need this share of the map above them.
    let spring = 0.02 * 0.03f32.powf(node.f("Tributaries")) * (GRID * GRID) as f32;

    let surface = match &water {
        Some(w) => h.zip(w, |h, w| h + w.max(0.)),
        None => h.clone(),
    };
    let ground = coarse(&surface);
    let wet = wet_cells(water.as_ref());
    // On an even slope small bumps decide where the water goes.
    let bumps = Fractal::new(24., 3, seed.wrapping_add(5));
    let rough = Field::generate(GRID, |x, y| (bumps.sample(x, y) - 0.5) * 0.012 * meander);
    let mut slopes = ground.clone();
    for k in (0..GRID * GRID).filter(|&k| !wet[k]) {
        slopes.data[k] += rough.data[k];
    }
    // Without hollows, every cell leads to the edge of the map.
    let slopes = slopes.filled(1e-6).data;
    let down: Vec<usize> = (0..GRID * GRID)
        .map(|k| {
            let fall = |m: usize| {
                let straight = m.abs_diff(k) == 1 || m.abs_diff(k) == GRID;
                (slopes[k] - slopes[m]) * if straight { 1. } else { 0.707 }
            };
            let steepest = neighbours(GRID, k).max_by(|&a, &b| fall(a).total_cmp(&fall(b)));
            steepest.filter(|&m| fall(m) > 0.).unwrap_or(k)
        })
        .collect();
    let mut order: Vec<usize> = (0..GRID * GRID).collect();
    order.sort_by(|&a, &b| slopes[b].total_cmp(&slopes[a]).then(a.cmp(&b)));
    let mut area = match node.height("moisture") {
        Some(rain) => rain.resized(GRID).data.iter().map(|v| v.max(0.)).collect(),
        None => vec![1f32; GRID * GRID],
    };
    for &k in &order {
        if down[k] != k {
            area[down[k]] += area[k];
        }
    }
    // The largest rivers, from where they end.
    let river = |k: usize| !wet[k] && area[k] >= spring;
    let mut mouths: Vec<usize> = (0..GRID * GRID)
        .filter(|&k| river(k) && (down[k] == k || wet[down[k]]))
        .collect();
    mouths.sort_by(|&a, &b| area[b].total_cmp(&area[a]).then(a.cmp(&b)));
    mouths.truncate(count);
    let mut kept = vec![false; GRID * GRID];
    for &k in &mouths {
        kept[k] = true;
    }
    for &k in order.iter().rev() {
        kept[k] |= river(k) && !wet[down[k]] && kept[down[k]];
    }
    // Water never rises on its way, and enters a lake at its surface.
    let mut level = ground.data.clone();
    for &k in order.iter().filter(|&&k| kept[k] && !wet[down[k]]) {
        level[down[k]] = level[down[k]].min(level[k]);
    }
    for &k in order.iter().rev().filter(|&&k| kept[k]) {
        level[k] = level[k].max(level[down[k]]);
    }
    let edges: BTreeSet<_> = (0..GRID * GRID)
        .filter(|&k| kept[k] && down[k] != k)
        .map(|k| (k, down[k]))
        .collect();
    let mut web = Web::new(&edges);
    web.relax(8, |_| false);
    // Everything bends with the same waves, so forks stay together.
    let waves = |k: u32| Fractal::new(9., 3, seed.wrapping_add(k));
    let (east, south) = (waves(31), waves(62));
    for (at, _) in web.corners.values_mut() {
        let [x, y] = *at;
        let bend = |f: &Fractal| (f.sample(x, y) - 0.5) * 0.06 * meander;
        *at = [x + bend(&east), y + bend(&south)];
    }
    let most = mouths.first().map_or(1., |&k| area[k]).max(1e-6);
    // From nothing at a spring to the full size at the largest mouth.
    let size = |k: usize| ((area[k] - spring) / (most - spring).max(1e-6)).clamp(0., 1.);
    let half = |k: usize| (width / 2. * size(k).powf(0.45)).max(0.6 / h.n as f32);
    let pieces = (edges.iter())
        .map(|&(a, b)| {
            // The water it flows into is no part of the river.
            let last = if wet[b] { a } else { b };
            let half = [half(a), half(last)];
            Piece {
                a: web.at(a),
                b: web.at(b),
                level: [level[a], level[b]],
                half,
                depth: [a, last].map(|k| deep * size(k).powf(0.35)),
                reach: half[0].max(half[1]) * (1. + valley),
            }
        })
        .collect();
    let near = Nearby::new(pieces);
    let [out, depth, mask] = three(h.n, |x, y, k| {
        let was = h.data[k];
        let (mut bed, mut top, mut mask) = (was, f32::MIN, 0f32);
        let mut deepest = 0f32;
        for p in near.at(x, y) {
            let (l, d) = (p.level, p.far / p.half);
            if d < 1. {
                bed = bed.min(l - p.depth * (1. - d * d));
                top = top.max(l - 0.25 * p.depth);
                deepest = deepest.max(p.depth);
                mask = mask.max(1. - ramp(0.75, 1., d));
            } else if valley > 0. && d < 1. + valley {
                bed = bed.min(l + (was - l).max(0.) * smooth((d - 1.) / valley));
            }
        }
        // Where the ground falls away beside a river, its water does not fill the valley.
        let mut depth = (top - bed).clamp(0., deepest);
        if let Some(w) = water.as_ref().map(|w| w.data[k]).filter(|&w| w > 0.) {
            depth = depth.max(was + w - bed);
        }
        [bed, depth, mask]
    });
    // The largest one, from its spring. Without rivers it is empty.
    let mut stem: Vec<usize> = Vec::new();
    if let Some(&mouth) = mouths.first() {
        stem.extend([down[mouth], mouth]);
        stem.dedup();
        let mut k = mouth;
        while let Some(up) = neighbours(GRID, k)
            .filter(|&m| kept[m] && down[m] == k && m != k)
            .max_by(|&a, &b| area[a].total_cmp(&area[b]))
        {
            stem.push(up);
            k = up;
        }
    }
    let points = (stem.iter().rev())
        .map(|&k| {
            let [x, y] = web.at(k);
            [x, y, out.at(x, y)]
        })
        .collect();
    let path = Line {
        points,
        closed: false,
    };
    Some(vec![
        ("elevation", out.into()),
        ("water_depth", depth.into()),
        ("river_mask", mask.into()),
        ("path", path.into()),
    ])
}

fn sites(node: &Node<'_>) -> Option<Out> {
    let h = node.height("elevation")?;
    let ground = coarse(h);
    let slope = ground.slope();
    let steepest = node.f("Steepest Slope").max(1e-3);
    let (low, high) = node.range("Elevation Range");
    let (margin, draw) = (node.f("Edge Margin"), node.f("Water Attraction"));
    let mask = node.sampler("mask", 1.);
    let shore = node.height("water_depth").map(|w| {
        let wet = wet_cells(Some(w));
        let wet = Field {
            n: GRID,
            data: wet.into_iter().map(|w| f32::from(u8::from(w))).collect(),
        };
        wet.distance(0, |v| v > 0.5)
    });
    let score = Field::generate(GRID, |x, y| {
        let k = cell(x, y);
        let flat = 1. - ramp(steepest * 0.4, steepest, slope.data[k]);
        let v = ground.data[k];
        let height = ramp(low - 0.02, low + 0.01, v) * (1. - ramp(high - 0.01, high + 0.02, v));
        let edge = x.min(y).min(1. - x).min(1. - y);
        let inside = if edge < margin { 0. } else { 1. };
        let water = shore.as_ref().map_or(1., |far| {
            let d = far.data[k];
            // Not in the water, nor where a flood would reach.
            let near = (-d / 0.05).exp();
            ramp(0.004, 0.014, d) * (1. + (near - 1.) * draw)
        });
        flat * height * inside * water * mask(x, y).clamp(0., 1.)
    });
    let taste = Fractal::new(7., 3, node.seed());
    let mut order: Vec<(f32, usize)> = (0..GRID * GRID)
        .filter(|&k| score.data[k] > 0.02)
        .map(|k| {
            let [x, y] = place(k);
            (score.data[k] * (0.4 + 1.2 * taste.sample(x, y)), k)
        })
        .collect();
    order.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    let (count, apart) = (node.i("Site Count"), node.f("Minimum Distance"));
    let mut found: Vec<[f32; 2]> = Vec::new();
    for (_, k) in order {
        if found.len() >= count {
            break;
        }
        let at = place(k);
        if found.iter().all(|&other| between(at, other) >= apart) {
            found.push(at);
        }
    }
    // The best place gets the largest town.
    let last = (found.len().max(2) - 1) as f32;
    let points: Points = (found.iter().enumerate())
        .map(|(i, p)| [p[0], p[1], 1. - 0.7 * i as f32 / last])
        .collect();
    Some(vec![
        ("sites", points.into()),
        ("suitability", score.resized(h.n).into()),
    ])
}

fn flatten(node: &Node<'_>) -> Option<Out> {
    let (h, sites) = (node.height("input")?, node.cloud("sites")?);
    let water = node.sampler("water_depth", 0.);
    let (radius, falloff) = (node.f("Site Radius"), node.f("Falloff Width").max(1e-4));
    let (vary, amount) = (node.f("Size Variation"), node.f("Flatness"));
    let (pick, rough) = (node.pick("Level"), node.f("Edge Roughness"));
    let calm = h.blurred(0.002);
    // Where it is, how large it is, and how high its ground becomes.
    let places: Vec<([f32; 2], f32, f32)> = (sites.iter())
        .map(|&[x, y, size]| {
            let r = radius * (1. - vary * (1. - size.clamp(0., 1.)));
            let heights: Vec<f32> = (0..48)
                .map(|i| {
                    // Evenly over a disc.
                    let (turn, far) = (i as f32 * 2.399_963, ((i as f32 + 0.5) / 48.).sqrt());
                    let (s, c) = turn.sin_cos();
                    (x + c * far * r, y + s * far * r)
                })
                .filter(|&(x, y)| water(x, y) <= DRY)
                .map(|(x, y)| calm.at(x, y))
                .collect();
            let level = match pick {
                _ if heights.is_empty() => calm.at(x, y),
                0 => heights.iter().sum::<f32>() / heights.len() as f32,
                1 => heights.iter().copied().fold(f32::MAX, f32::min),
                _ => heights.iter().copied().fold(f32::MIN, f32::max),
            };
            ([x, y], r, level)
        })
        .collect();
    let ragged = Fractal::new(14., 4, node.seed());
    let [out, mask, _] = three(h.n, |x, y, k| {
        let was = h.data[k];
        if water(x, y) > DRY {
            return [was, 0., 0.];
        }
        let (mut most, mut sum, mut total) = (0f32, 0., 0.);
        let mut off = None;
        for &(at, r, level) in &places {
            let d = between([x, y], at);
            if d > (r + falloff) * 2. {
                continue;
            }
            let off = off.get_or_insert_with(|| (ragged.sample(x, y) - 0.5) * rough);
            let share = 1. - smooth(((d + *off * r - r) / falloff).clamp(0., 1.));
            most = most.max(share);
            sum += share * share * level;
            total += share * share;
        }
        if total <= 0. {
            return [was, 0., 0.];
        }
        [was + (sum / total - was) * most * amount, most, 0.]
    });
    Some(vec![("output", out.into()), ("mask", mask.into())])
}

/// The cheapest way that goes on, first out of a heap.
#[derive(PartialEq)]
struct Next(f32, usize);
impl Eq for Next {}
impl PartialOrd for Next {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Next {
    fn cmp(&self, other: &Self) -> Ordering {
        other.0.total_cmp(&self.0).then(other.1.cmp(&self.1))
    }
}
/// The eight directions and those between them, so that roads can take more than eight.
fn steps(k: usize) -> impl Iterator<Item = (usize, f32)> {
    const KNIGHT: [(i64, i64); 8] = [
        (1, 2),
        (2, 1),
        (2, -1),
        (1, -2),
        (-1, -2),
        (-2, -1),
        (-2, 1),
        (-1, 2),
    ];
    let (x, y) = ((k % GRID) as i64, (k / GRID) as i64);
    (EIGHT.iter().chain(&KNIGHT)).filter_map(move |&(dx, dy)| {
        let inside = 0..GRID as i64;
        let (i, j) = (x + dx, y + dy);
        let far = ((dx * dx + dy * dy) as f32).sqrt() * CELL;
        (inside.contains(&i) && inside.contains(&j)).then(|| (j as usize * GRID + i as usize, far))
    })
}

/// A road between two sites: its cells, from one to the other, and what it costs.
struct Road {
    ends: (usize, usize),
    cost: f32,
    cells: Vec<usize>,
}
/// The cheapest roads between sites next to each other, the cheapest first. All sites grow at
/// once until they meet, so the time does not depend on their number.
fn meetings(
    starts: &[usize],
    ground: &Field,
    wet: &[bool],
    closed: &[bool],
    avoid: f32,
    bridge: f32,
) -> Vec<Road> {
    const NOBODY: usize = usize::MAX;
    let all = GRID * GRID;
    let (mut cost, mut owner) = (vec![f32::MAX; all], vec![NOBODY; all]);
    // Where the way came from, and how long it has been over water.
    let (mut back, mut over) = ((0..all).collect::<Vec<_>>(), vec![0f32; all]);
    let price = |k: usize, m: usize, far: f32| {
        let grade = (ground.data[m] - ground.data[k]).abs() / far;
        let water = if wet[k] || wet[m] { 5. } else { 1. };
        far * (1. + (grade * avoid * 6.).powi(2)) * water
    };
    let mut queue = BinaryHeap::new();
    for (i, &k) in starts.iter().enumerate() {
        if owner[k] == NOBODY {
            (cost[k], owner[k]) = (0., i);
            queue.push(Next(0., k));
        }
    }
    while let Some(Next(c, k)) = queue.pop() {
        if c > cost[k] {
            continue;
        }
        for (m, far) in steps(k) {
            let span = if wet[m] { over[k] + far } else { 0. };
            let next = c + price(k, m, far);
            if !closed[m] && span <= bridge && next < cost[m] {
                (cost[m], owner[m], back[m], over[m]) = (next, owner[k], k, span);
                queue.push(Next(next, m));
            }
        }
    }
    let mut best: BTreeMap<(usize, usize), (f32, usize, usize)> = BTreeMap::new();
    for k in (0..all).filter(|&k| owner[k] != NOBODY) {
        for (m, far) in steps(k) {
            if owner[m] == NOBODY || owner[m] <= owner[k] || over[k] + over[m] + far > bridge {
                // A bridge may not be too long because it was begun from both sides.
                if owner[m] == NOBODY || owner[m] <= owner[k] || wet[k] || wet[m] {
                    continue;
                }
            }
            let total = cost[k] + cost[m] + price(k, m, far);
            let entry = best.entry((owner[k], owner[m])).or_insert((f32::MAX, k, m));
            if total < entry.0 {
                *entry = (total, k, m);
            }
        }
    }
    let home = |mut k: usize| {
        let mut way = vec![k];
        while back[k] != k {
            k = back[k];
            way.push(k);
        }
        way
    };
    let mut roads: Vec<Road> = (best.into_iter())
        .map(|(ends, (cost, k, m))| {
            let mut cells = home(k);
            cells.reverse();
            cells.extend(home(m));
            Road { ends, cost, cells }
        })
        .collect();
    roads.sort_by(|a, b| a.cost.total_cmp(&b.cost).then(a.ends.cmp(&b.ends)));
    roads
}
/// Every site gets connected with as little road as possible. `extra` adds roads that save a
/// long way round.
fn chosen(roads: Vec<Road>, sites: usize, extra: f32) -> Vec<Road> {
    let mut far = vec![vec![f32::INFINITY; sites]; sites];
    for (i, row) in far.iter_mut().enumerate() {
        row[i] = 0.;
    }
    let mut kept = Vec::new();
    let mut add = |road: Road, far: &mut Vec<Vec<f32>>| {
        let (a, b) = road.ends;
        let old = far.clone();
        for (i, row) in far.iter_mut().enumerate() {
            for (j, v) in row.iter_mut().enumerate() {
                let through = (old[i][a] + old[b][j]).min(old[i][b] + old[a][j]);
                *v = v.min(through + road.cost);
            }
        }
        kept.push(road);
    };
    let mut others = Vec::new();
    for road in roads {
        if far[road.ends.0][road.ends.1].is_infinite() {
            add(road, &mut far);
        } else {
            others.push(road);
        }
    }
    if extra > 0. {
        let detour = 1. + 3. * (1. - extra);
        for road in others {
            if far[road.ends.0][road.ends.1] > road.cost * detour {
                add(road, &mut far);
            }
        }
    }
    kept
}

fn roads(node: &Node<'_>) -> Option<Out> {
    let (h, cloud) = (node.height("elevation")?, node.cloud("sites")?);
    let water = node.height("water_depth").map(|w| w.resized(h.n));
    let wet = wet_cells(water.as_ref());
    let surface = match &water {
        Some(w) => h.zip(w, |h, w| h + w.max(0.)),
        None => h.clone(),
    };
    let ground = coarse(&surface);
    let closed: Vec<bool> = node.height("mask nogo").map_or_else(
        || vec![false; GRID * GRID],
        |m| m.resized(GRID).data.iter().map(|&v| v > 0.5).collect(),
    );
    let places: Vec<[f32; 2]> = (cloud.iter().take(SITES))
        .map(|p| [p[0].clamp(0., 1.), p[1].clamp(0., 1.)])
        .collect();
    let starts: Vec<usize> = places.iter().map(|p| cell(p[0], p[1])).collect();
    let (avoid, bridge) = (node.f("Slope Avoidance"), node.f("Longest Bridge"));
    let found = meetings(&starts, &ground, &wet, &closed, avoid, bridge);
    let found = chosen(found, places.len(), node.f("Extra Connections"));

    let mut edges = BTreeSet::new();
    for road in &found {
        for pair in road.cells.windows(2) {
            edges.insert((pair[0].min(pair[1]), pair[0].max(pair[1])));
        }
    }
    let mut web = Web::new(&edges);
    for (k, at) in starts.iter().zip(&places) {
        if let Some(corner) = web.corners.get_mut(k) {
            corner.0 = *at;
        }
    }
    let ends: BTreeSet<usize> = starts.iter().copied().collect();
    web.relax(10, |k| ends.contains(&k));
    // The way goes evenly up and down, and over water it stays above it.
    let mut level: BTreeMap<usize, f32> = (web.corners.iter())
        .map(|(&k, (at, _))| (k, ground.at(at[0], at[1])))
        .collect();
    for _ in 0..(node.f("Grading") * 60.).round() as usize {
        level = (web.corners.iter())
            .map(|(&k, (at, next))| {
                let now = level[&k];
                if ends.contains(&k) {
                    return (k, now);
                }
                let mean = next.iter().map(|m| level[m]).sum::<f32>() / next.len() as f32;
                let even = (now + mean) / 2.;
                let least = if wet[k] {
                    ground.at(at[0], at[1])
                } else {
                    f32::MIN
                };
                (k, even.max(least))
            })
            .collect();
    }
    let half = (node.f("Road Width") / 2.).max(0.6 / h.n as f32);
    let shoulder = node.f("Shoulder Width").max(1e-4);
    let pieces = (edges.iter())
        .map(|&(a, b)| Piece {
            a: web.at(a),
            b: web.at(b),
            level: [level[&a], level[&b]],
            half: [half; 2],
            depth: [0.; 2],
            reach: half + shoulder,
        })
        .collect();
    let near = Nearby::new(pieces);
    let [out, mask, bridges] = three(h.n, |x, y, k| {
        let was = h.data[k];
        let (mut most, mut sum, mut total, mut on) = (0f32, 0., 0., 0f32);
        for p in near.at(x, y) {
            let share = 1. - smooth(((p.far - half) / shoulder).clamp(0., 1.));
            most = most.max(share);
            // The nearest piece decides, without a step to the next one.
            let weight = share / (p.far + half * 0.2).powi(2);
            sum += weight * p.level;
            total += weight;
            on = on.max(1. - ramp(half * 0.8, half * 1.1, p.far));
        }
        // Water passes below bridges.
        if water.as_ref().is_some_and(|w| w.data[k] > DRY) {
            return [was, on, on];
        }
        let level = if total > 0. { sum / total } else { was };
        [was + (level - was) * most, on, 0.]
    });
    let paint = Picture {
        n: h.n,
        data: (mask.data.iter())
            .map(|&on| [EARTH[0], EARTH[1], EARTH[2], on])
            .collect(),
    };
    // Without roads it is empty.
    let longest = found.iter().max_by_key(|r| r.cells.len());
    let points = (longest.iter().flat_map(|r| &r.cells))
        .map(|k| {
            let [x, y] = web.at(*k);
            [x, y, level[k]]
        })
        .collect();
    let path = Line {
        points,
        closed: false,
    };
    Some(vec![
        ("elevation", out.into()),
        ("road_mask", mask.into()),
        ("bridge_mask", bridges.into()),
        ("texture", paint.into()),
        ("path", path.into()),
    ])
}

#[cfg(test)]
mod tests {
    use super::super::super::field::Value;
    use super::super::super::library::{find, specs};
    use super::super::{Node, Setting};
    use super::*;
    use crate::editor::defaults;

    const N: usize = 128;
    fn run(name: &str, inputs: &[(&str, Value)], set: &[(&str, f64)]) -> BTreeMap<String, Value> {
        let spec = &specs()[find(name).unwrap()];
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
        let inputs: Vec<_> = (spec.inputs.iter())
            .map(|p| inputs.iter().find(|i| i.0 == p.1).map(|i| i.1.clone()))
            .collect();
        let made = super::super::compute(&Node::new(spec, &settings, &inputs, N));
        (spec.outputs.iter().zip(made))
            .filter_map(|(p, v)| Some((p.1.to_owned(), v?)))
            .collect()
    }
    fn field(out: &BTreeMap<String, Value>, name: &str) -> Field {
        (**out[name].height().unwrap()).clone()
    }
    fn line(out: &BTreeMap<String, Value>) -> Line {
        let Value::Path(line) = &out["path"] else {
            panic!("no path")
        };
        (**line).clone()
    }
    /// A valley that falls to the right, with a ridge across it.
    fn valley() -> Field {
        Field::generate(N, |x, y| {
            let ridge = 0.08 * (-((x - 0.6) / 0.05).powi(2)).exp();
            0.6 - 0.4 * x + 0.8 * (y - 0.5).powi(2) + ridge
        })
    }

    #[test]
    fn a_river_never_rises() {
        let out = run("RiverNetwork", &[("elevation", valley().into())], &[]);
        let (bed, depth) = (field(&out, "elevation"), field(&out, "water_depth"));
        let line = line(&out);
        assert!(line.points.len() > 80, "{}", line.points.len());
        // The surface, a little away from the ends, falls all the way through the ridge.
        let level: Vec<f32> = (line.points.iter().skip(4))
            .filter(|p| p[0] < 0.97)
            .map(|p| bed.at(p[0], p[1]) + depth.at(p[0], p[1]))
            .collect();
        assert!(level.windows(2).all(|w| w[1] <= w[0] + 4e-3), "{level:?}");
        assert!(level[0] - level[level.len() - 1] > 0.2);
        // It only digs, and there is water in it.
        assert!(bed.data.iter().zip(&valley().data).all(|(a, b)| a <= b));
        assert!(
            line.points
                .iter()
                .filter(|p| depth.at(p[0], p[1]) > 0.)
                .count()
                > 60
        );
    }

    #[test]
    fn rivers_do_not_depend_on_the_resolution() {
        let spec = &specs()[find("RiverNetwork").unwrap()];
        let settings: Vec<_> = (spec.settings.iter())
            .map(|&(kind, name)| (name, defaults::setting(spec.name, kind, name)))
            .collect();
        let ground = |n| Field::generate(n, |x, y| 0.5 - 0.3 * x + 0.05 * (y * 20.).sin());
        let ends = [128, 512].map(|n| {
            let mut inputs = vec![None; spec.inputs.len()];
            inputs[0] = Some(ground(n).into());
            let made = super::super::compute(&Node::new(spec, &settings, &inputs, n));
            let place = spec.outputs.iter().position(|p| p.1 == "path").unwrap();
            let Some(Value::Path(line)) = &made[place] else {
                panic!("no path")
            };
            let last = line.points[line.points.len() - 1];
            [last[0], last[1]]
        });
        assert!(between(ends[0], ends[1]) < 0.02, "{ends:?}");
    }

    #[test]
    fn sites_are_dry_flat_and_apart() {
        // Water on the left, a steep wall on the right.
        let ground = Field::generate(N, |x, _| 0.2 + (x - 0.7).max(0.) * 6.);
        let water = Field::generate(N, |x, _| if x < 0.25 { 0.1 } else { 0. });
        let inputs = [("elevation", ground.into()), ("water_depth", water.into())];
        let set = [("Site Count", 6.), ("Minimum Distance", 0.15)];
        let out = run("PlaceSites", &inputs, &set);
        let Value::Cloud(sites) = &out["sites"] else {
            panic!("no sites")
        };
        assert_eq!(sites.len(), 6);
        for (i, a) in sites.iter().enumerate() {
            assert!((0.25..0.72).contains(&a[0]), "{a:?}");
            for b in &sites[..i] {
                assert!(between([a[0], a[1]], [b[0], b[1]]) >= 0.15);
            }
        }
    }

    #[test]
    fn a_site_becomes_level() {
        let slope = Field::generate(N, |x, _| x);
        let inputs = [
            ("input", slope.clone().into()),
            ("sites", vec![[0.5, 0.5, 1.]].into()),
        ];
        let set = [
            ("Site Radius", 0.1),
            ("Flatness", 1.),
            ("Edge Roughness", 0.),
        ];
        let out = field(&run("FlattenSite", &inputs, &set), "output");
        assert!((out.at(0.44, 0.5) - out.at(0.56, 0.5)).abs() < 1e-3);
        assert!((out.at(0.5, 0.5) - 0.5).abs() < 0.02);
        assert_eq!(out.at(0.1, 0.5), slope.at(0.1, 0.5));
    }

    /// Whether the road's mask connects two places.
    fn connected(mask: &Field, a: [f32; 2], b: [f32; 2]) -> bool {
        let (groups, _) = mask.groups(|v| v > 0.3);
        let at = |p: [f32; 2]| {
            let [i, j] = p.map(|v| (v * (N - 1) as f32).round() as usize);
            groups[j * N + i]
        };
        at(a) != 0 && at(a) == at(b)
    }

    #[test]
    fn roads_reach_every_site_and_need_a_bridge_over_water() {
        let places = [[0.2, 0.2], [0.2, 0.8], [0.8, 0.5]];
        let sites: Points = places.iter().map(|p| [p[0], p[1], 1.]).collect();
        let river = Field::generate(N, |x, _| if (x - 0.5).abs() < 0.03 { 0.05 } else { 0. });
        let inputs = [
            ("elevation", Field::constant(N, 0.3).into()),
            ("sites", sites.into()),
            ("water_depth", river.into()),
        ];
        let width = ("Road Width", 0.02);
        let out = run("RoadNetwork", &inputs, &[width, ("Longest Bridge", 0.1)]);
        let mask = field(&out, "road_mask");
        assert!(connected(&mask, places[0], places[1]));
        assert!(connected(&mask, places[0], places[2]));
        assert!(field(&out, "bridge_mask").range().1 > 0.9);
        // The river is wider than this, so the far side stays alone.
        let out = run("RoadNetwork", &inputs, &[width, ("Longest Bridge", 0.02)]);
        let mask = field(&out, "road_mask");
        assert!(connected(&mask, places[0], places[1]));
        assert_eq!(field(&out, "bridge_mask").range().1, 0.);
        assert!(!connected(&mask, places[0], places[2]));
    }

    #[test]
    fn roads_go_around_a_mountain() {
        let hill = Field::generate(N, |x, y| {
            0.6 * (-((x - 0.5).powi(2) + (y - 0.5).powi(2)) / 0.02).exp()
        });
        let sites: Points = vec![[0.1, 0.5, 1.], [0.9, 0.5, 1.]];
        let inputs = [("elevation", hill.clone().into()), ("sites", sites.into())];
        let highest = |avoid: f64| {
            let line = line(&run("RoadNetwork", &inputs, &[("Slope Avoidance", avoid)]));
            let climb = line.points.iter().map(|p| hill.at(p[0], p[1]));
            climb.fold(0., f32::max)
        };
        assert!(highest(0.) > 0.5);
        assert!(highest(0.8) < 0.3, "{}", highest(0.8));
    }
}
