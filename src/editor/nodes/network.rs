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
pub(super) const DRY: f32 = 1e-5;
/// The most sites that roads connect.
pub(super) const SITES: usize = 64;
/// How far the banks of a river go down beside it where the ground is lower, in half widths.
const BANK: f32 = 1.2;
/// How deep a river cuts to leave a hollow. What is deeper has filled up to a plain.
const GORGE: f32 = 0.02;
/// How much of its shape the bottom of a hollow keeps under that plain.
const RELIEF: f32 = 0.08;
/// Dry and trodden earth.
pub(super) const EARTH: [[f32; 3]; 2] = [[0.53, 0.47, 0.37], [0.34, 0.29, 0.22]];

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
pub(super) fn between(a: [f32; 2], b: [f32; 2]) -> f32 {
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

impl Web {
    /// Bends the lines evenly, also at places that stay where they are, so that a road
    /// passes a town in a curve and not around a corner.
    fn bend(&mut self, times: usize, fixed: impl Fn(usize) -> bool) {
        // The one after `k`, coming from `from`.
        let beyond = |web: &Self, k: usize, from: usize| {
            let next = &web.corners[&k].1;
            (next.len() == 2).then(|| if next[0] == from { next[1] } else { next[0] })
        };
        for _ in 0..times {
            let moved: Vec<_> = (self.corners.iter())
                .filter(|(k, c)| c.1.len() == 2 && !fixed(**k))
                .map(|(&k, c)| {
                    let (a, b) = (c.1[0], c.1[1]);
                    let (near, next) = (
                        [self.at(a), self.at(b)],
                        [beyond(self, a, k), beyond(self, b, k)],
                    );
                    let even = [0, 1].map(|i| (near[0][i] + near[1][i]) / 2.);
                    let to = match next {
                        [Some(p), Some(q)] => {
                            let (p, q) = (self.at(p), self.at(q));
                            [0, 1].map(|i| (4. * even[i] * 2. - p[i] - q[i]) / 6.)
                        }
                        _ => even,
                    };
                    (k, [0, 1].map(|i| c.0[i] * 0.4 + to[i] * 0.6))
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
pub(super) struct Piece {
    pub a: [f32; 2],
    pub b: [f32; 2],
    pub level: [f32; 2],
    /// Half of the width.
    pub half: [f32; 2],
    pub depth: [f32; 2],
    /// How far from the middle it changes the ground.
    pub reach: f32,
}
/// What a [`Piece`] is at the place on it that is nearest.
pub(super) struct Near {
    pub far: f32,
    pub level: f32,
    pub half: f32,
    pub depth: f32,
}
impl Piece {
    pub fn near(&self, x: f32, y: f32) -> Near {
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
pub(super) struct Nearby {
    pieces: Vec<Piece>,
    squares: Vec<Vec<u32>>,
}
impl Nearby {
    const SIDE: usize = 64;
    pub fn new(pieces: Vec<Piece>) -> Self {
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
    pub fn at(&self, x: f32, y: f32) -> impl Iterator<Item = Near> + '_ {
        let square = &self.squares[Self::square(y) * Self::SIDE + Self::square(x)];
        (square.iter().map(|&i| &self.pieces[i as usize])).filter_map(move |p| {
            let near = p.near(x, y);
            (near.far < p.reach).then_some(near)
        })
    }
}
/// Several fields at once, computed from the place and the number of a cell.
pub(super) fn fields<const K: usize>(
    n: usize,
    f: impl Fn(f32, f32, usize) -> [f32; K] + Sync,
) -> [Field; K] {
    const { assert!(K <= 4) }
    let last = (n - 1) as f32;
    let all = parallel(n, |i, j| {
        let made = f(i as f32 / last, j as f32 / last, j * n + i);
        std::array::from_fn::<f32, 4, _>(|k| made.get(k).copied().unwrap_or(0.))
    });
    std::array::from_fn(|k| Field {
        n,
        data: all.iter().map(|v| v[k]).collect(),
    })
}

/// A lake that a river flows through.
struct Lake {
    /// The middle of the river in it.
    spine: Vec<[f32; 2]>,
    /// Where the river leaves it.
    outlet: usize,
    /// The cells it may cover and those around them, whose ground holds its water.
    cells: Vec<usize>,
    /// How far from the spine it reaches where the ground is level.
    reach: f32,
    level: f32,
    depth: f32,
}
impl Lake {
    /// Shores wander by this share of the reach, to both sides.
    const WANDER: f32 = 0.35;
    /// How much a slope pushes the shore back.
    const STEEP: f32 = 0.45;
    fn far(spine: &[[f32; 2]], x: f32, y: f32) -> f32 {
        let piece = |a, b| Piece {
            a,
            b,
            level: [0.; 2],
            half: [0.; 2],
            depth: [0.; 2],
            reach: 0.,
        };
        (spine.windows(2))
            .map(|w| piece(w[0], w[1]).near(x, y).far)
            .fold(f32::MAX, f32::min)
    }
    /// Below 1 in the water, 1 at the shore and more away from it. High ground pushes the
    /// shore back, so a lake takes the shape of its valley.
    fn shore(&self, x: f32, y: f32, ground: f32, waves: &Fractal) -> f32 {
        let far = Self::far(&self.spine, x, y) / self.reach;
        if far > 3. {
            return far;
        }
        let wander = 1. + (waves.sample(x, y) - 0.5) * 2. * Self::WANDER;
        far * wander.max(1. - Self::WANDER)
            + (ground - self.level).max(0.) / self.reach * Self::STEEP
    }
}
/// What lakes need to know of the rivers, by cell.
struct Course<'a> {
    kept: &'a [bool],
    wet: &'a [bool],
    down: &'a [usize],
    /// From the highest cell to the lowest.
    order: &'a [usize],
    area: &'a [f32],
    ground: &'a Field,
    web: &'a Web,
}
impl Course<'_> {
    /// The largest river that flows into this one here.
    fn up(&self, k: usize) -> Option<usize> {
        neighbours(GRID, k)
            .filter(|&m| self.kept[m] && self.down[m] == k && m != k)
            .max_by(|&a, &b| self.area[a].total_cmp(&self.area[b]))
    }
    /// The lake around a cell of a river, if there is room for it.
    /// With it comes how much of the largest it could be fits between the slopes.
    fn lake(&self, k: usize, reach: f32, level: &[f32]) -> Option<(Lake, f32)> {
        let walk = |next: &dyn Fn(usize) -> Option<usize>| {
            let (mut cells, mut long, mut at) = (Vec::new(), 0., k);
            while long < 0.9 * reach
                && let Some(to) = next(at)
            {
                long += between(self.web.at(at), self.web.at(to));
                cells.push(to);
                at = to;
            }
            (long >= 0.9 * reach).then_some(cells)
        };
        let mut cells = walk(&|k| self.up(k))?;
        cells.reverse();
        cells.push(k);
        cells.extend(walk(&|k| Some(self.down[k]).filter(|&d| d != k))?);
        let outlet = *cells.last().expect("at least the middle");
        let spine: Vec<_> = cells.iter().map(|&k| self.web.at(k)).collect();
        let around = reach * (1. / (1. - Lake::WANDER) + 0.2) + CELL;
        let [low, high] = [f32::min, f32::max]
            .map(|pick| [0, 1].map(|i| spine.iter().map(|p| p[i]).reduce(pick).unwrap_or(0.5)));
        // The edge of the map holds no water.
        if low.iter().any(|v| v - around < 0.) || high.iter().any(|v| v + around > 1.) {
            return None;
        }
        let (first, last) = (
            cell(low[0] - around, low[1] - around),
            cell(high[0] + around, high[1] + around),
        );
        // Every other corner is close enough to choose by.
        let mut rough: Vec<_> = spine.iter().copied().step_by(2).collect();
        rough.extend(spine.last());
        let mut covered = Vec::new();
        for j in first / GRID..=last / GRID {
            for i in first % GRID..=last % GRID {
                let [x, y] = place(j * GRID + i);
                let far = Lake::far(&rough, x, y);
                if far < around {
                    if self.wet[j * GRID + i] {
                        return None;
                    }
                    covered.push((j * GRID + i, far));
                }
            }
        }
        cells.extend(covered.iter().map(|c| c.0));
        // As low as the lowest place around it, so that nothing has to be raised.
        let lowest = (cells.iter())
            .map(|&k| match self.kept[k] {
                true => self.ground.data[k].min(level[k]),
                false => self.ground.data[k],
            })
            .fold(f32::MAX, f32::min);
        // Where the river falls down a cliff there is no room for a lake.
        if self.ground.data[cells[0]].min(level[cells[0]]) - lowest > GORGE {
            return None;
        }
        let inside =
            |&&(k, far): &&(usize, f32)| far + (self.ground.data[k] - lowest) * Lake::STEEP < reach;
        let inside = covered.iter().filter(inside).count() as f32;
        let room = inside * CELL * CELL / (6.7 * reach * reach);
        let lake = Lake {
            spine,
            outlet,
            cells,
            reach,
            level: lowest,
            depth: 0.,
        };
        Some((lake, room))
    }
    /// Lakes where the valleys have the most room for them.
    fn lakes(&self, count: usize, size: f32, seed: u32, level: &mut [f32]) -> Vec<Lake> {
        let mut lakes: Vec<Lake> = Vec::new();
        if count == 0 {
            return lakes;
        }
        let taste = Fractal::new(11., 2, seed.wrapping_add(93));
        let most = (0..GRID * GRID)
            .filter(|&k| self.kept[k])
            .map(|k| self.area[k])
            .fold(1e-6, f32::max);
        // The next cell of a river has nearly the same lake.
        let mut steps = vec![0u32; GRID * GRID];
        for &k in self.order.iter().rev().filter(|&&k| self.kept[k]) {
            steps[k] = steps[self.down[k]] + 1;
        }
        let mut found: Vec<(f32, Lake)> = (0..GRID * GRID)
            .filter(|&k| self.kept[k] && steps[k].is_multiple_of(3))
            .filter_map(|k| {
                let [x, y] = place(k);
                let vary = taste.sample(x, y).clamp(0., 1.);
                // A brook feeds a pond at most.
                let river = (self.area[k] / most).powf(0.3);
                // Where a valley is too narrow or the sea too near, a smaller one may fit.
                [1., 0.75, 0.55, 0.4].into_iter().find_map(|part| {
                    let reach = part * size * (0.6 + 0.6 * vary);
                    let (lake, room) = self.lake(k, reach, level)?;
                    let covers = room * (lake.reach / size).powi(2);
                    (room > 0.3).then_some((-covers - 0.3 * river, lake))
                })
            })
            .collect();
        found.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (_, lake) in found {
            let apart = |other: &Lake| {
                let [a, b] = [&lake, other].map(|l| l.spine[l.spine.len() / 2]);
                between(a, b) > 3.5 * (lake.reach + other.reach)
            };
            if lakes.len() < count && lakes.iter().all(apart) {
                lakes.push(lake);
            }
        }
        // A lake lowers the rivers below it, which may lead to another lake.
        for _ in 0..=lakes.len() {
            for lake in &mut lakes {
                let rivers = || lake.cells.iter().filter(|&&k| self.kept[k]);
                lake.level = rivers().map(|&k| level[k]).fold(lake.level, f32::min);
                // Those that come down the slopes around it stay on them.
                for &k in rivers() {
                    let [x, y] = self.web.at(k);
                    let up = (self.ground.data[k] - lake.level) * Lake::STEEP;
                    if Lake::far(&lake.spine, x, y) + up < 1.1 * lake.reach {
                        level[k] = lake.level;
                    }
                }
            }
            self.descend(level);
        }
        lakes
    }
    /// Water never rises on its way.
    fn descend(&self, level: &mut [f32]) {
        for &k in self.order {
            let to = self.down[k];
            if self.kept[k] && !self.wet[to] {
                level[to] = level[to].min(level[k]);
            }
        }
    }
}

/// The height of the plain in every hollow that is too deep for the river through it to cut
/// its way out, by cell. A river that did would leave a chasm in the rim.
fn plains(ground: &Field, wet: &[bool], kept: &[bool]) -> Vec<Option<f32>> {
    let full = ground.filled(1e-7);
    let hollow = full.zip(ground, |full, ground| full - ground);
    let (group, sizes) = hollow.groups(|deep| deep > 1e-3);
    // How high the rim is, if a river passes and there is no water yet.
    let mut rims = vec![(f32::MAX, false, false); sizes.len()];
    for (k, &g) in group.iter().enumerate() {
        let rim = &mut rims[g as usize];
        *rim = (rim.0.min(full.data[k]), rim.1 | kept[k], rim.2 | wet[k]);
    }
    (group.iter())
        .map(|&g| match rims[g as usize] {
            (rim, true, false) if g > 0 => Some(rim - GORGE),
            _ => None,
        })
        .collect()
}
/// The ground with the plain in it. The two meet in a curve.
fn on_plain(ground: f32, plain: Option<f32>) -> f32 {
    let Some(plain) = plain else {
        return ground;
    };
    let floor = plain - (plain - ground).max(0.) * RELIEF;
    let edge = 0.006;
    let part = (0.5 + 0.5 * (ground - floor) / edge).clamp(0., 1.);
    floor + (ground - floor) * part + edge * part * (1. - part)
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
    let mut ground = coarse(&surface);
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
    let plains = plains(&ground, &wet, &kept);
    for (ground, &plain) in ground.data.iter_mut().zip(&plains) {
        *ground = on_plain(*ground, plain);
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
        // Rivers wind on flat land. On a slope that would take them out of their valley and
        // through the hill beside it.
        let e = 3. * CELL;
        let slope = (ground.at(x + e, y) - ground.at(x - e, y))
            .hypot(ground.at(x, y + e) - ground.at(x, y - e))
            / (2. * e);
        let calm = 1. / (1. + (slope / 0.5).powi(2));
        let bend = |f: &Fractal| (f.sample(x, y) - 0.5) * 0.06 * meander * calm;
        *at = [x + bend(&east), y + bend(&south)];
    }
    let course = Course {
        kept: &kept,
        wet: &wet,
        down: &down,
        order: &order,
        area: &area,
        ground: &ground,
        web: &web,
    };
    let mut level = ground.data.clone();
    course.descend(&mut level);
    let (many, large) = (node.i("Lake Count"), node.f("Lake Size"));
    let mut lakes = course.lakes(many, large, seed, &mut level);
    // It enters what was there before at its surface.
    for &k in order.iter().rev().filter(|&&k| kept[k]) {
        level[k] = level[k].max(level[down[k]]);
    }
    let most = mouths.first().map_or(1., |&k| area[k]).max(1e-6);
    // From nothing at a spring to the full size at the largest mouth.
    let size = |k: usize| ((area[k] - spring) / (most - spring).max(1e-6)).clamp(0., 1.);
    // Narrower than the samples are apart, its bed would go up and down between them.
    let half = |k: usize| (width / 2. * size(k).powf(0.45)).max(1.1 / h.n as f32);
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
                reach: half[0].max(half[1]) * (1. + valley.max(BANK)),
            }
        })
        .collect();
    let near = Nearby::new(pieces);
    for lake in &mut lakes {
        // Its surface is that of the river that leaves it.
        lake.level -= 0.25 * deep * size(lake.outlet).powf(0.35);
        lake.depth = 1.5 * deep * (lake.reach / large.max(1e-6)).min(1.);
    }
    let shores = Fractal::new(0.8 / large.max(1e-3), 3, seed.wrapping_add(124));
    let [out, depth, mask, lake_mask] = fields(h.n, |x, y, k| {
        let was = on_plain(h.data[k], plains[cell(x, y)]);
        let (mut bed, mut top, mut mask) = (was, f32::MIN, 0f32);
        let mut deepest = 0f32;
        // The level and depth of the water here or closest to here, how far away it is in
        // half widths, and all weights. A steep river is much lower a little further down,
        // so pieces count far less than those that are nearer.
        let (mut level, mut deep, mut d, mut total) = (0., 0., f32::MAX, 0.);
        for p in near.at(x, y) {
            let far = p.far / p.half;
            let weight = p.depth.max(1e-4).powi(2) / (far + 0.05).powi(8);
            level += weight * p.level;
            deep += weight * p.depth;
            total += weight;
            d = d.min(far);
            mask = mask.max(1. - ramp(0.75, 1., far));
        }
        let channel = d < 1.;
        if total > 0. {
            (level, deep) = (level / total, deep / total);
            // Where the ground beside it is lower than its water, a bank holds it.
            if water.as_ref().is_none_or(|w| w.data[k] <= 0.) {
                let rise = (level - was).clamp(0., 3. * deep);
                bed += rise * (1. - smooth((d - 1.) / BANK));
            }
            if channel {
                bed = bed.min(level - deep * (1. - d * d));
                (top, deepest) = (level - 0.25 * deep, deep);
            } else if valley > 0. && d < 1. + valley {
                bed = bed.min(level + (was - level).max(0.) * smooth((d - 1.) / valley));
            }
        }
        let mut lake_mask = 0f32;
        for lake in &lakes {
            let e = lake.shore(x, y, ground.at(x, y), &shores);
            let wide = 0.3 + 0.2 * valley;
            if e < 1. {
                bed = bed.min(lake.level - lake.depth * (1. - e * e));
                top = lake.level;
                deepest = deepest.max(lake.level - bed);
                lake_mask = lake_mask.max(1. - ramp(0.95, 1., e));
            } else if e < 1. + wide && !channel {
                let rise = (was - lake.level).max(0.) * smooth((e - 1.) / wide);
                // The valley of the river that leaves it does not open its shore.
                bed = bed.min(lake.level + rise).max(was.min(lake.level));
            }
        }
        // Where the ground falls away beside a river, its water does not fill the valley.
        let mut depth = (top - bed).clamp(0., deepest);
        if let Some(w) = water.as_ref().map(|w| w.data[k]).filter(|&w| w > 0.) {
            depth = depth.max(was + w - bed);
        }
        [bed, depth, mask, lake_mask]
    });
    // The largest one, from its spring. Without rivers it is empty.
    let mut stem: Vec<usize> = Vec::new();
    if let Some(&mouth) = mouths.first() {
        stem.extend([down[mouth], mouth]);
        stem.dedup();
        let mut k = mouth;
        while let Some(up) = course.up(k) {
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
        ("lake_mask", lake_mask.into()),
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

/// How steeply a levelled site goes down to its shore, as height over distance in shares of
/// the map.
const SHORE: f32 = 2.;

fn flatten(node: &Node<'_>) -> Option<Out> {
    let (h, sites) = (node.height("input")?, node.cloud("sites")?);
    let water = node.sampler("water_depth", 0.);
    let (radius, falloff) = (node.f("Site Radius"), node.f("Falloff Width").max(1e-4));
    let (vary, amount) = (node.f("Size Variation"), node.f("Flatness"));
    let (pick, rough) = (node.pick("Level"), node.f("Edge Roughness"));
    let calm = h.blurred(0.002);
    let shore = (node.height("water_depth")).map(|w| w.resized(h.n).distance(0, |w| w > DRY));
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
    let [out, mask, _] = fields(h.n, |x, y, k| {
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
        let mut change = (sum / total - was) * most * amount;
        // The ground under the water stays, so a site that ended there would be a wall.
        if let Some(shore) = &shore {
            let far = shore.data[k] * SHORE;
            change *= smooth((far / change.abs().max(1e-6)).min(1.));
        }
        [was + change, most, 0.]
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

/// The cells of each bridge, with dry ground at its ends. A bridge that forks is two.
fn crossings(
    roads: &[Road],
    web: &Web,
    wet: &[bool],
    water: &dyn Fn([f32; 2]) -> bool,
) -> Vec<Vec<usize>> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    // The grid makes water wider than it is, and misses the edges of some. What counts is
    // where the way is wet.
    let crosses = |a: usize, b: usize| {
        let (a, b) = (web.at(a), web.at(b));
        (0..=8).any(|i| water(along(a, b, i as f32 / 8.)))
    };
    for road in roads {
        let mut run: Vec<usize> = Vec::new();
        let mut runs = Vec::new();
        for pair in road.cells.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            let over = a != b && (wet[a] || wet[b] || crosses(a, b));
            let new = over && seen.insert((a.min(b), a.max(b)));
            if new && run.is_empty() {
                run.push(a);
            }
            if new {
                run.push(b);
            } else {
                runs.push(std::mem::take(&mut run));
            }
        }
        runs.push(run);
        for run in runs {
            let wet = |pair: &[usize]| crosses(pair[0], pair[1]);
            let first = run.windows(2).position(wet);
            let last = run.windows(2).rposition(wet);
            if let (Some(first), Some(last)) = (first, last) {
                out.push(run[first..=last + 1].to_vec());
            }
        }
    }
    out
}
pub(super) fn along(a: [f32; 2], b: [f32; 2], t: f32) -> [f32; 2] {
    [0, 1].map(|i| a[i] + (b[i] - a[i]) * t)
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
    web.relax(12, |k| ends.contains(&k));
    // No road is drawn with a ruler: it gives way to what is too small for the map.
    let sway = [71, 72].map(|seed| Fractal::new(34., 2, seed));
    for (_, (at, _)) in web.corners.iter_mut().filter(|(k, _)| !ends.contains(k)) {
        let [x, y] = *at;
        let by = [0, 1].map(|i| (sway[i].sample(x, y) - 0.5) * 1.6 * CELL);
        *at = [x + by[0], y + by[1]];
    }
    web.bend(80, |k| ends.contains(&k));
    // The way goes evenly up and down, and over water it stays above it.
    let mut level: BTreeMap<usize, f32> = (web.corners.iter())
        .map(|(&k, (at, _))| (k, ground.at(at[0], at[1])))
        .collect();
    // Bridges are straight and pass over the water. The road rises to them.
    let clear = node.f("Bridge Clearance").max(0.);
    let mut fixed = ends.clone();
    let mut held = BTreeSet::new();
    let mut spans = Vec::new();
    let is_wet = |[x, y]: [f32; 2]| (water.as_ref()).is_some_and(|w| w.at(x, y) > DRY);
    for cells in crossings(&found, &web, &wet, &is_wet) {
        let (first, last) = (cells[0], cells[cells.len() - 1]);
        let (a, b) = (web.at(first), web.at(last));
        let (mut from, mut to) = (level[&first], level[&last]);
        let (mut both, mut start, mut end) = (0f32, 0f32, 0f32);
        // On a steep river the water is higher at one side of the deck than at the other.
        let wide = node.f("Road Width") / 2. + 1. / h.n as f32;
        let part = wide / between(a, b).max(1e-6);
        let across = [(a[1] - b[1]) * part, (b[0] - a[0]) * part];
        for (t, side) in (0..=32).flat_map(|i| [-1., 0., 1.].map(|s| (i as f32 / 32., s))) {
            let at = along(a, b, t);
            let at = [0, 1].map(|i| at[i] + across[i] * side);
            if is_wet(at) {
                let miss = surface.at(at[0], at[1]) + clear - (from + (to - from) * t);
                both = both.max(miss);
                start = start.max(miss / (1. - t).max(0.25));
                end = end.max(miss / t.max(0.25));
            }
        }
        // An end that another bridge has as well stays where that one needs it.
        match (held.contains(&first), held.contains(&last)) {
            (false, false) => (from, to) = (from + both, to + both),
            (false, true) => from += start,
            (true, false) => to += end,
            (true, true) => {}
        }
        for (i, k) in cells.iter().enumerate() {
            let t = i as f32 / (cells.len() - 1) as f32;
            let inner = i > 0 && i + 1 < cells.len();
            if !held.insert(*k) && inner {
                continue;
            }
            fixed.insert(*k);
            level.insert(*k, from + (to - from) * t);
            if inner && !ends.contains(k) {
                web.corners.get_mut(k).expect("on a road").0 = along(a, b, t);
            }
        }
        spans.push((a, b, from, to));
    }
    for _ in 0..(node.f("Grading") * 60.).round() as usize {
        level = (web.corners.iter())
            .map(|(&k, (at, next))| {
                let now = level[&k];
                if fixed.contains(&k) {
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
    // At least a sample wide, or a slanted edge would be a stair.
    let soft = (0.9 / (h.n as f32 * half)).max(0.3);
    let ragged = Fractal::new(0.35 / half.max(1e-4), 3, 73);
    let [out, mask, bridges, worn] = fields(h.n, |x, y, k| {
        let was = h.data[k];
        let mut nearest = f32::MAX;
        let (mut most, mut sum, mut total, mut on) = (0f32, 0., 0., 0f32);
        for p in near.at(x, y) {
            let share = 1. - smooth(((p.far - half) / shoulder).clamp(0., 1.));
            most = most.max(share);
            // The nearest piece decides, without a step to the next one.
            let weight = share / (p.far + half * 0.2).powi(2);
            sum += weight * p.level;
            total += weight;
            nearest = nearest.min(p.far);
            on = on.max(1. - ramp(1. - soft / 2., 1. + soft / 2., p.far / half));
        }
        // The ground where people live is trodden as well.
        for p in &places {
            nearest = nearest.min((between(*p, [x, y]) - 2.2 * half).max(0.));
        }
        // Feet and wheels leave no sharp edge, and grass comes back where they are rare.
        let edge = nearest / half + (ragged.sample(x, y) - 0.5) * 1.1;
        let worn = 1. - ramp(0.95 - soft, 1.05 + soft, edge);
        // Water passes below bridges.
        if water.as_ref().is_some_and(|w| w.data[k] > DRY) {
            return [was, on, on, on];
        }
        let level = if total > 0. { sum / total } else { was };
        let mut now = was + (level - was) * most;
        // Banks stay below the deck, all the more towards the middle.
        for &(a, b, from, to) in &spans {
            let (way, to_here) = ([b[0] - a[0], b[1] - a[1]], [x - a[0], y - a[1]]);
            let long = between(a, b).max(1e-6);
            let t = (way[0] * to_here[0] + way[1] * to_here[1]) / (long * long);
            let off = between([x, y], along(a, b, t));
            if (0. ..=1.).contains(&t) && off < half + 1.5 / h.n as f32 {
                let inner = smooth(t.min(1. - t) * long / (2. * half));
                now = now.min(from + (to - from) * t - clear * 0.6 * inner);
            }
        }
        [now, on, 0., worn]
    });
    let (patches, grain) = (Fractal::new(60., 3, 74), Fractal::new(420., 2, 75));
    let paint = Picture::generate(h.n, |x, y| {
        let on = worn.at(x, y);
        if on <= 0. {
            return [EARTH[0][0], EARTH[0][1], EARTH[0][2], 0.];
        }
        let (patch, grain) = (patches.sample(x, y), grain.sample(x, y));
        let tread = (0.5 + (patch - 0.5) * 1.6 + (grain - 0.5) * 0.9).clamp(0., 1.);
        let [r, g, b] = [0, 1, 2].map(|i| EARTH[0][i] + (EARTH[1][i] - EARTH[0][i]) * tread);
        [r, g, b, on * (0.98 - 0.4 * smooth((patch - 0.45) * 3.))]
    });
    // Both ends of the deck, and the middle of its side.
    let width = node.f("Road Width") / 2.;
    let decks: Points = (spans.iter())
        .filter(|(a, b, ..)| between(*a, *b) > 1e-6)
        .flat_map(|&(a, b, from, to)| {
            let [x, y] = along(a, b, 0.5);
            let part = width / between(a, b);
            let side = [x - (b[1] - a[1]) * part, y + (b[0] - a[0]) * part];
            [
                [a[0], a[1], from],
                [b[0], b[1], to],
                [side[0], side[1], (from + to) / 2.],
            ]
        })
        .collect();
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
        ("bridges", decks.into()),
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
        let inputs = [("elevation", valley().into())];
        let out = run("RiverNetwork", &inputs, &[("Lake Count", 0.)]);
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
        // The hollow behind the ridge is a plain now, so the river cuts no chasm to leave it.
        let raised = |k: usize| bed.data[k] - valley().data[k];
        let cut = (0..N * N).map(|k| -raised(k)).fold(0., f32::max);
        assert!((0.5 * GORGE..2.5 * GORGE).contains(&cut), "{cut}");
        let filled = (0..N * N).filter(|&k| raised(k) > 0.01);
        assert!(filled.clone().count() > 50, "{}", filled.count());
        assert!(filled.clone().all(|k| k % N < N * 6 / 10));
        // Without a hollow it only digs, apart from its banks. There is water in it.
        assert!((0..N * N).all(|k| k % N < N * 6 / 10 || depth.data[k] <= 0. || raised(k) <= 0.02));
        assert!(
            line.points
                .iter()
                .filter(|p| depth.at(p[0], p[1]) > 0.)
                .count()
                > 60
        );
    }

    /// A lake has one surface, ground around it that holds it, and lies on the river.
    #[test]
    fn a_river_flows_through_a_lake() {
        let plain = |x: f32, y: f32| 0.5 - 0.15 * x + 1.2 * (y - 0.5).powi(2);
        let ground = Field::generate(N, plain);
        let inputs = [("elevation", ground.clone().into())];
        let set = [("Lake Count", 1.), ("Lake Size", 0.06), ("River Count", 1.)];
        let out = run("RiverNetwork", &inputs, &set);
        let [bed, depth, lake] = ["elevation", "water_depth", "lake_mask"].map(|n| field(&out, n));
        let inside: Vec<usize> = (0..N * N).filter(|&k| lake.data[k] >= 1.).collect();
        assert!(inside.len() > 60, "{}", inside.len());
        let surface = |k: usize| bed.data[k] + depth.data[k];
        let level = surface(inside[0]);
        assert!(inside.iter().all(|&k| (surface(k) - level).abs() < 1e-4));
        // Dry ground beside it is not below its water.
        for &k in &inside {
            for m in neighbours(N, k).filter(|&m| depth.data[m] <= 0.) {
                assert!(bed.data[m] >= level - 1e-4);
            }
        }
        // The river comes in from above and goes on below.
        let river = line(&out);
        let at = |p: &[f32; 3]| bed.at(p[0], p[1]) + depth.at(p[0], p[1]);
        let hits: Vec<usize> = (0..river.points.len())
            .filter(|&i| lake.at(river.points[i][0], river.points[i][1]) > 0.9)
            .collect();
        let (first, last) = (hits[0], hits[hits.len() - 1]);
        assert!(at(&river.points[first - 3]) > level - 1e-3);
        // Between samples the bank would count too, so only those in the river do.
        let channel = field(&out, "river_mask");
        let below: Vec<f32> = (river.points[last..].iter())
            .map(|p| [p[0], p[1]].map(|v| (v * (N - 1) as f32).round() as usize))
            .filter(|&[i, j]| i < N && channel.data[j * N + i] > 0.9)
            .map(|[i, j]| surface(j * N + i))
            .collect();
        assert!(below.len() > 15, "{}", below.len());
        assert!(below.iter().all(|&v| v < level + 1e-3), "{below:?} {level}");
        // Without lakes there is none.
        let none = run("RiverNetwork", &inputs, &[("Lake Count", 0.)]);
        assert!(field(&none, "lake_mask").data.iter().all(|&v| v == 0.));
    }

    #[test]
    fn a_river_on_a_slope_stays_in_its_valley() {
        // Steep valleys side by side, down a mountain.
        let hills = Field::generate(N, |x, y| {
            0.9 - 0.7 * y + 0.05 * (x * 10. * std::f32::consts::TAU).cos()
        });
        let inputs = [("elevation", hills.clone().into())];
        let set = [("Meander", 2.), ("River Count", 8.), ("Lake Count", 0.)];
        let out = run("RiverNetwork", &inputs, &set);
        let (bed, mask) = (field(&out, "elevation"), field(&out, "river_mask"));
        let wet: Vec<_> = (0..N * N).filter(|&k| mask.data[k] > 0.5).collect();
        assert!(wet.len() > 4 * N);
        // Bent as much as on flat land, they would cut twice as deep.
        for k in wet {
            assert!(hills.data[k] - bed.data[k] < 0.06, "at {k}");
        }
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

    #[test]
    fn a_site_goes_down_to_the_shore() {
        let slope = Field::generate(N, |x, _| x);
        let river = Field::generate(N, |x, _| if (0.42..0.46).contains(&x) { 0.01 } else { 0. });
        let inputs = [
            ("input", slope.clone().into()),
            ("sites", vec![[0.5, 0.5, 1.]].into()),
            ("water_depth", river.clone().into()),
        ];
        let set = [
            ("Site Radius", 0.1),
            ("Flatness", 1.),
            ("Edge Roughness", 0.),
        ];
        let out = field(&run("FlattenSite", &inputs, &set), "output");
        let made = |x: f32| out.at(x, 0.5) - slope.at(x, 0.5);
        assert_eq!(made(0.44), 0.);
        assert!(made(0.5) > 0.01, "{}", made(0.5));
        let row = N / 2 * N;
        let step = |i: usize| (out.data[row + i + 1] - out.data[row + i]).abs() * N as f32;
        let steepest = (N * 4 / 10..N / 2).map(step).fold(0., f32::max);
        assert!(steepest < 1. + 2. * SHORE, "{steepest}");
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
        // Each bridge spans the river from bank to bank, above the water.
        let decks = |out: &BTreeMap<String, Value>| match &out["bridges"] {
            Value::Cloud(points) => points.to_vec(),
            _ => panic!("no bridges"),
        };
        let bridges = decks(&out);
        assert!(!bridges.is_empty());
        for deck in bridges.as_chunks::<3>().0 {
            let [a, b, side] = *deck;
            assert!(
                (a[0] - 0.5).abs() > 0.03 && (b[0] - 0.5).abs() > 0.03,
                "{deck:?}"
            );
            assert!((a[0] < 0.5) != (b[0] < 0.5), "{deck:?}");
            assert!(a[2] >= 0.353 - 1e-4 && b[2] >= 0.353 - 1e-4, "{deck:?}");
            let middle = [(a[0] + b[0]) / 2., (a[1] + b[1]) / 2.];
            assert!((between(middle, [side[0], side[1]]) - 0.01).abs() < 1e-4);
        }
        // A steep river, higher at one side of the deck than at the other.
        let slope = Field::generate(N, |_, y| 0.3 + 0.8 * y);
        let steep = [
            ("elevation", slope.clone().into()),
            inputs[1].clone(),
            inputs[2].clone(),
        ];
        let out = run("RoadNetwork", &steep, &[width, ("Longest Bridge", 0.1)]);
        let ground = field(&out, "elevation");
        for deck in decks(&out).as_chunks::<3>().0 {
            let [a, b, side] = *deck;
            for t in [0.3, 0.4, 0.5, 0.6, 0.7] {
                let [x, y] = along([a[0], a[1]], [b[0], b[1]], t);
                let level = a[2] + (b[2] - a[2]) * t;
                let up = (side[1] - (a[1] + b[1]) / 2.).abs();
                if (x - 0.5).abs() < 0.025 {
                    assert!(level > slope.at(x, y + up) + 0.05, "{deck:?}");
                }
                assert!(ground.at(x, y) < level, "{deck:?}");
            }
        }
        // The river is wider than this, so the far side stays alone.
        let out = run("RoadNetwork", &inputs, &[width, ("Longest Bridge", 0.02)]);
        let mask = field(&out, "road_mask");
        assert!(connected(&mask, places[0], places[1]));
        assert_eq!(field(&out, "bridge_mask").range().1, 0.);
        assert!(decks(&out).is_empty());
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
