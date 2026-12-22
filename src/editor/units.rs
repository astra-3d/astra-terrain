//! How large the map is in the world. Nodes count in shares of the map and of its height, so
//! a graph works at every size; this turns their numbers into metres and degrees.
use super::field::Field;
use super::library::Kind;
use std::ops::RangeInclusive;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct World {
    /// Length of an edge of the map in kilometres.
    pub size: f64,
    /// Metres between the heights 0 and 1.
    pub height: f64,
    /// The height as a share of the size for which the limits on slopes were chosen. They
    /// keep their angle when the world changes. `None` lets them follow the map instead.
    pub slopes: Option<f64>,
}
impl Default for World {
    fn default() -> Self {
        Self::new(4., 900.)
    }
}
/// What the fields in the toolbar allow.
pub const SIZES: RangeInclusive<f64> = 0.1..=64.;
pub const HEIGHTS: RangeInclusive<f64> = 10.0..=9000.;
/// Fields count these steps from the smallest value, so round numbers have to be among them.
pub const SIZE_STEP: f64 = 0.1;
pub const HEIGHT_STEP: f64 = 10.;

impl World {
    /// A world in which slopes keep their angle.
    pub const fn new(size: f64, height: f64) -> Self {
        Self {
            size,
            height,
            slopes: Some(height / (size * 1000.)),
        }
    }
    /// The same world, with slopes that keep the angle they have now, or that follow the map.
    pub fn holding(self, on: bool) -> Self {
        let slopes = on.then(|| self.height / self.metres());
        Self { slopes, ..self }
    }
    /// The number a node computes with, for one that is set.
    pub fn applied(self, node: &str, kind: Kind, name: &str, value: f64) -> f64 {
        let Some(held) = self.slopes else {
            return value;
        };
        let part = held / (self.height / self.metres());
        match (node, name) {
            // A cost for each slope, not a slope.
            ("RoadNetwork", "Slope Avoidance") => value / part,
            _ if quantity(node, kind, name) == Some(Quantity::Limit) => value * part,
            _ => value,
        }
    }
    pub fn metres(self) -> f64 {
        self.size * 1000.
    }
    /// The height as a share of the size.
    pub fn relief(self) -> f32 {
        (self.height / self.metres()) as f32
    }
    /// Metres from one sample to the next.
    pub fn spacing(self, samples: usize) -> f64 {
        self.metres() / (samples.max(2) - 1) as f64
    }
    pub fn to_text(self) -> String {
        let slopes = self.slopes.map_or(String::new(), |v| format!(" {v}"));
        format!("world = {} {}{slopes}\n", self.size, self.height)
    }
    /// Reads what [`to_text`](Self::to_text) wrote. `None` for any other line.
    pub fn parse(line: &str) -> Option<Self> {
        let mut words = line.strip_prefix("world = ")?.split_whitespace();
        let (size, height) = (words.next()?, words.next()?);
        let slopes = words.next().and_then(|v| v.parse().ok());
        let within = |text: &str, range: RangeInclusive<f64>| {
            let v: f64 = text.trim().parse().ok()?;
            v.is_finite().then(|| v.clamp(*range.start(), *range.end()))
        };
        Some(Self {
            size: within(size, SIZES)?,
            height: within(height, HEIGHTS)?,
            // Projects from before slopes could be held do not say it.
            slopes: slopes.filter(|v: &f64| v.is_finite() && *v > 0.),
        })
    }
    /// What black and white stand for in a picture of these heights, which is stretched to
    /// use all of its range. An engine needs both numbers to give the land its real height.
    pub fn span(self, field: &Field) -> String {
        let (lo, hi) = field.range();
        let at = |v: f32| f64::from(v) * self.height;
        format!("black is {:.1} m, white is {:.1} m", at(lo), at(hi))
    }
    /// A setting's number in the world, if it is a length, a height, a slope or a frequency.
    pub fn measure(self, node: &str, kind: Kind, name: &str, value: f64) -> Option<String> {
        Some(match quantity(node, kind, name)? {
            Quantity::Length => length(value * self.metres()),
            Quantity::Height => length(value * self.height),
            Quantity::Slope | Quantity::Limit => {
                let applied = self.applied(node, kind, name, value);
                let angle = (applied * self.height / self.metres()).atan().to_degrees();
                format!("{angle:.0}°")
            }
            Quantity::Pattern => length(self.metres() / value.max(1e-6)),
        })
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Quantity {
    Length,
    Height,
    /// Height per width of the map, for a shape.
    Slope,
    /// The same for a limit on slopes, which can hold its angle.
    Limit,
    /// How often a pattern repeats across the map; shown as the size of one repeat.
    Pattern,
}
fn quantity(node: &str, kind: Kind, name: &str) -> Option<Quantity> {
    if kind == Kind::Frequency {
        return Some(Quantity::Pattern);
    }
    if kind != Kind::Float {
        return None;
    }
    Some(match (node, name) {
        // These count in something else.
        ("KernelCupola" | "KernelDiskSmooth" | "KernelGabor" | "KernelPrim", _) => return None,
        (
            _,
            "Blend Width" | "Border Width" | "Edge Softness" | "distance_min" | "distance_max"
            | "Bed Half-Width" | "River Width" | "Minimum Distance" | "Edge Margin" | "Site Radius"
            | "Road Width" | "Shoulder Width" | "Longest Bridge" | "Beach Width" | "Sand Width"
            | "Clearance" | "Town Radius" | "Square Size" | "Street Width" | "House Size",
        )
        | ("FlattenSite", "Falloff Width")
        | ("ScatterObjects", "Spacing")
        | ("ExportWorld", "Detail Size")
        | ("PathDig", "width" | "decay") => Quantity::Length,
        (
            _,
            "radius" | "Radius" | "Smoothing Radius" | "mask_radius" | "Deposition Radius"
            | "Gradient Radius" | "Curvature Radius" | "Inflation Radius" | "Crater Radius",
        ) => Quantity::Length,
        (_, "Sea Level" | "Bed Depth" | "River Depth" | "Snow Line") => Quantity::Height,
        ("FloodingUniformLevel", "Elevation")
        | ("ShiftElevation", "shift")
        | ("ExportWorld", "Detail Height")
        | ("RoadNetwork", "Bridge Clearance")
        | ("PathDig", "depth") => Quantity::Height,
        ("Cone", "slope") | ("Slope", "talus_global") => Quantity::Slope,
        ("Thermal" | "ThermalScree" | "ValleyFill" | "ProjectTalus", "Slope")
        | ("FillTalus", "slope")
        | ("HydraulicParticle", "Bedrock Slope Limit")
        | ("HydraulicProcedural", "Reference Talus")
        | ("SnowSimulation", "Base Repose Slope")
        | ("CoastalErosionProfile", "Shore Slope")
        | ("SelectSoilFlow", "Ref. Talus")
        | ("SelectRivers", "talus_ref")
        | ("PlaceSites" | "ScatterObjects" | "TownLayout", "Steepest Slope")
        | ("LayerWeights", "Rock Slope")
        | ("ThermalFlatten", "talus_global") => Quantity::Limit,
        _ => return None,
    })
}
/// Metres or kilometres with as many digits as matter.
pub fn length(metres: f64) -> String {
    match metres.abs() {
        m if m >= 9995. => format!("{:.0} km", metres / 1000.),
        m if m >= 999.5 => format!("{:.1} km", metres / 1000.),
        m if m >= 9.95 || m < 0.05 => format!("{metres:.0} m"),
        _ => format!("{metres:.1} m"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::library::specs;

    #[test]
    fn settings_have_a_size_in_the_world() {
        let world = World::new(8., 1600.);
        let of = |node, kind, name, v| world.measure(node, kind, name, v);
        let is = |text: &str| Some(text.to_owned());
        assert_eq!(
            of("RegionBlend", Kind::Float, "Blend Width", 0.05),
            is("400 m")
        );
        assert_eq!(
            of("NoiseFbm", Kind::Frequency, "Spatial Frequency", 4.),
            is("2.0 km")
        );
        assert_eq!(
            of("WorldSketch", Kind::Float, "Sea Level", 0.25),
            is("400 m")
        );
        // As high as a fifth of the width, five times over: one up for each one across.
        assert_eq!(of("Thermal", Kind::Float, "Slope", 5.), is("45°"));
        assert_eq!(of("Thermal", Kind::Float, "Duration", 5.), None);
        assert_eq!(world.spacing(1025), 7.8125);
        assert_eq!(
            [0., 3.91, 80., 1234., 16_000.].map(length),
            ["0 m", "3.9 m", "80 m", "1.2 km", "16 km"]
        );
    }

    #[test]
    fn round_numbers_can_be_typed() {
        let on_step = |v: f64, range: RangeInclusive<f64>, step: f64| {
            let steps = (v - range.start()) / step;
            (steps - steps.round()).abs() < 1e-6
        };
        for size in [0.5, 1., 4., 8., 16., 64.] {
            assert!(on_step(size, SIZES, SIZE_STEP), "{size} km");
        }
        for height in [100., 900., 1600., 9000.] {
            assert!(on_step(height, HEIGHTS, HEIGHT_STEP), "{height} m");
        }
    }

    /// Held slopes keep their angle in a larger world, and others keep their number.
    #[test]
    fn slopes_hold_their_angle() {
        let small = World::new(2., 800.);
        let large = World { size: 16., ..small };
        let angle = |w: World| w.measure("Thermal", Kind::Float, "Slope", 1.5);
        let number = |w: World| w.applied("Thermal", Kind::Float, "Slope", 1.5);
        assert_eq!(number(small), 1.5);
        assert_eq!(angle(small), angle(large));
        assert!((number(large) - 12.).abs() < 1e-9);
        let loose = large.holding(false);
        assert_eq!(number(loose), 1.5);
        assert_ne!(angle(loose), angle(small));
        // Holding them changes nothing by itself.
        assert_eq!(number(loose.holding(true)), 1.5);
        // A mountain is as high as it was told to be.
        assert_eq!(large.applied("Cone", Kind::Float, "slope", 1.5), 1.5);
        // Roads mind a grade that is an eighth as steep an eighth as much.
        let mind = |w: World| w.applied("RoadNetwork", Kind::Float, "Slope Avoidance", 0.8);
        assert!((mind(large) - 0.1).abs() < 1e-9);
        for world in [small, large, loose] {
            assert_eq!(World::parse(world.to_text().trim_end()), Some(world));
        }
        assert_eq!(World::parse("world = 4 900").unwrap().slopes, None);
    }

    #[test]
    fn every_measured_setting_exists() {
        let named = |node: &str, name: &str| {
            (specs().iter().filter(|s| s.name == node))
                .any(|s| s.settings.iter().any(|t| t.1 == name))
        };
        for (node, name) in [
            ("FloodingUniformLevel", "Elevation"),
            ("ShiftElevation", "shift"),
            ("PathDig", "depth"),
            ("Thermal", "Slope"),
            ("FillTalus", "slope"),
            ("Cone", "slope"),
            ("ThermalFlatten", "talus_global"),
            ("WorldSketch", "Sea Level"),
            ("RegionMap", "Border Width"),
            ("RegionBlend", "Blend Width"),
            ("RegionMask", "Edge Softness"),
            ("RiverNetwork", "River Width"),
            ("RiverNetwork", "River Depth"),
            ("RiverNetwork", "Lake Size"),
            ("PlaceSites", "Minimum Distance"),
            ("PlaceSites", "Steepest Slope"),
            ("PlaceSites", "Edge Margin"),
            ("FlattenSite", "Site Radius"),
            ("FlattenSite", "Falloff Width"),
            ("BiomeMap", "Beach Width"),
            ("BiomeMask", "Edge Softness"),
            ("LayerWeights", "Rock Slope"),
            ("LayerWeights", "Snow Line"),
            ("LayerWeights", "Sand Width"),
            ("ScatterObjects", "Spacing"),
            ("ExportWorld", "Detail Height"),
            ("ExportWorld", "Detail Size"),
            ("ScatterObjects", "Steepest Slope"),
            ("ScatterObjects", "Clearance"),
            ("RoadNetwork", "Road Width"),
            ("RoadNetwork", "Shoulder Width"),
            ("RoadNetwork", "Longest Bridge"),
            ("RoadNetwork", "Bridge Clearance"),
            ("RoadNetwork", "Slope Avoidance"),
            ("TownLayout", "Town Radius"),
            ("TownLayout", "Square Size"),
            ("TownLayout", "Street Width"),
            ("TownLayout", "House Size"),
            ("TownLayout", "Steepest Slope"),
            ("ThermalScree", "Slope"),
            ("ValleyFill", "Slope"),
            ("ProjectTalus", "Slope"),
            ("HydraulicParticle", "Bedrock Slope Limit"),
            ("HydraulicProcedural", "Reference Talus"),
            ("SnowSimulation", "Base Repose Slope"),
            ("CoastalErosionProfile", "Shore Slope"),
            ("SelectSoilFlow", "Ref. Talus"),
            ("SelectRivers", "talus_ref"),
        ] {
            assert!(named(node, name), "{node}: {name}");
        }
    }

    #[test]
    fn a_world_survives_as_text() {
        let world = World::new(12.5, 2100.);
        assert_eq!(World::parse(world.to_text().trim_end()), Some(world));
        assert_eq!(World::parse("world = 1e9 NaN"), None);
        assert_eq!(World::parse("world = 1e9 1").unwrap().size, 64.);
        assert_eq!(World::parse("hello"), None);
    }
}
