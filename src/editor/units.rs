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
}
impl Default for World {
    fn default() -> Self {
        Self {
            size: 4.,
            height: 900.,
        }
    }
}
/// What the fields in the toolbar allow.
pub const SIZES: RangeInclusive<f64> = 0.1..=64.;
pub const HEIGHTS: RangeInclusive<f64> = 10.0..=9000.;

impl World {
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
        format!("world = {} {}\n", self.size, self.height)
    }
    /// Reads what [`to_text`](Self::to_text) wrote. `None` for any other line.
    pub fn parse(line: &str) -> Option<Self> {
        let (size, height) = line.strip_prefix("world = ")?.split_once(' ')?;
        let within = |text: &str, range: RangeInclusive<f64>| {
            let v: f64 = text.trim().parse().ok()?;
            v.is_finite().then(|| v.clamp(*range.start(), *range.end()))
        };
        Some(Self {
            size: within(size, SIZES)?,
            height: within(height, HEIGHTS)?,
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
            Quantity::Slope => {
                let angle = (value * f64::from(self.relief())).atan().to_degrees();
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
    /// Height per width of the map.
    Slope,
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
            | "Clearance",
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
        ("Thermal" | "ThermalScree" | "ValleyFill" | "ProjectTalus", "Slope")
        | ("FillTalus" | "Cone", "slope")
        | ("PlaceSites" | "ScatterObjects", "Steepest Slope")
        | ("LayerWeights", "Rock Slope")
        | ("ThermalFlatten" | "Slope", "talus_global") => Quantity::Slope,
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
        let world = World {
            size: 8.,
            height: 1600.,
        };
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
        ] {
            assert!(named(node, name), "{node}: {name}");
        }
    }

    #[test]
    fn a_world_survives_as_text() {
        let world = World {
            size: 12.5,
            height: 2100.,
        };
        assert_eq!(World::parse(world.to_text().trim_end()), Some(world));
        assert_eq!(World::parse("world = 1e9 NaN"), None);
        assert_eq!(World::parse("world = 1e9 1").unwrap().size, 64.);
        assert_eq!(World::parse("hello"), None);
    }
}
