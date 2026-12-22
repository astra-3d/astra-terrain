//! What a new node starts with. Values of the hydraulic nodes are those the reference
//! capture shows; the others are chosen so that a node shows its effect at once.
use super::library::Kind;
use super::nodes::{
    Setting,
    texture::LAND,
    world::{REGIONS, first_sketch},
};
use std::ops::RangeInclusive;

/// Default, range and decimals of a number.
pub fn number(node: &str, kind: Kind, name: &str) -> (f64, RangeInclusive<f64>, usize) {
    match kind {
        Kind::Seed => return (0., 0.0..=9999., 0),
        Kind::Integer => {
            let (default, range) = integer(node, name);
            return (default, range, 0);
        }
        _ => {}
    }
    let degrees = |default: f64| (default, -180.0..=180., 0);
    let (default, range) = match (node, name) {
        // The layout of the world.
        ("WorldSketch", "Sea Level") => (0.15, 0.0..=0.6),
        ("WorldSketch", "Mountain Height") => (0.8, 0.0..=1.),
        ("WorldSketch", "Hill Height") => (0.3, 0.0..=1.),
        ("WorldSketch", "Spatial Frequency") => (6., 0.5..=32.),
        ("RegionMap", "Spatial Frequency") => (4., 0.5..=32.),
        ("RegionMap", "Border Width") => (0.03, 0.001..=0.3),
        ("RegionBlend", "Strength") => (0.3, 0.0..=2.),
        ("RegionBlend", "Blend Width") => (0.03, 0.0..=0.2),
        ("RegionBlend", "Height Influence") => (0.3, 0.0..=1.),
        ("RegionMask", "Edge Softness") => (0.01, 0.0..=0.2),
        ("RiverNetwork", "Tributaries") => (0.5, 0.0..=1.),
        ("RiverNetwork", "River Width") => (0.01, 0.001..=0.05),
        ("RiverNetwork", "River Depth") => (0.02, 0.0..=0.1),
        ("RiverNetwork", "Lake Size") => (0.03, 0.01..=0.08),
        ("RiverNetwork", "Valley Ratio") => (3., 0.0..=12.),
        ("PlaceSites", "Minimum Distance") => (0.12, 0.01..=0.5),
        ("PlaceSites", "Steepest Slope") => (1.2, 0.05..=8.),
        ("PlaceSites", "Water Attraction") => (0.6, 0.0..=1.),
        ("PlaceSites", "Edge Margin") => (0.05, 0.0..=0.4),
        ("FlattenSite", "Site Radius") => (0.025, 0.002..=0.2),
        ("FlattenSite", "Size Variation") => (0.6, 0.0..=1.),
        ("FlattenSite", "Falloff Width") => (0.025, 0.001..=0.2),
        ("FlattenSite", "Flatness") => (0.95, 0.0..=1.),
        ("FlattenSite", "Edge Roughness") => (0.6, 0.0..=2.),
        ("RoadNetwork", "Road Width") => (0.002, 0.0005..=0.03),
        ("RoadNetwork", "Shoulder Width") => (0.006, 0.0005..=0.05),
        ("RoadNetwork", "Bridge Clearance") => (0.003, 0.0..=0.03),
        ("RoadNetwork", "Longest Bridge") => (0.04, 0.0..=0.5),
        ("BiomeMap", "Temperature") => (0.76, 0.0..=1.5),
        ("BiomeMap", "Height Cooling") => (0.75, 0.0..=2.),
        ("BiomeMap", "Colder North") => (0.15, -1.0..=1.),
        ("BiomeMap", "Moisture") => (0.48, 0.0..=1.),
        ("BiomeMap", "Beach Width") => (0.006, 0.0..=0.05),
        ("BiomeMask", "Edge Softness") => (0.004, 0.0..=0.1),
        ("LayerWeights", "Rock Slope") => (3.4, 0.1..=10.),
        ("LayerWeights", "Snow Line") => (0.7, 0.0..=1.),
        ("LayerWeights", "Sand Width") => (0.006, 0.0..=0.05),
        ("LayerWeights", "Transition") => (0.3, 0.0..=1.),
        ("ExportWorld", "Detail Height") => (0.003, 0.0..=0.02),
        ("ExportWorld", "Detail Size") => (0.006, 0.0005..=0.05),
        ("ScatterObjects", "Spacing") => (0.008, 0.002..=0.2),
        ("ScatterObjects", "Steepest Slope") => (3., 0.05..=10.),
        ("ScatterObjects", "Clearance") => (0.003, 0.0..=0.1),
        ("TownLayout", "Town Radius") => (0.026, 0.002..=0.2),
        ("TownLayout", "Size Variation") => (0.5, 0.0..=1.),
        ("TownLayout", "Square Size") => (0.007, 0.0..=0.05),
        ("TownLayout", "Street Width") => (0.0012, 0.0003..=0.02),
        ("TownLayout", "House Size") => (0.0022, 0.0005..=0.02),
        ("TownLayout", "Density") => (0.8, 0.0..=1.),
        ("TownLayout", "Steepest Slope") => (1.6, 0.05..=8.),
        ("RoadNetwork", "Extra Connections") => (0.3, 0.0..=1.),

        // Hydraulic nodes.
        (_, "Particle Density") => (0.5, 0.0..=4.),
        (_, "Sediment Capacity") => (5., 0.0..=40.),
        (_, "Erosion Rate") => (0.05, 0.0..=0.3),
        (_, "Deposition Rate") => (0.2, 0.0..=0.3),
        (_, "Particle Inertia Factor") => (0.2, 0.0..=0.9),
        (_, "Ridge Spatial Frequency") => (32., 1.0..=128.),
        (_, "Ridge Height") => (0.1, 0.0..=1.),
        (_, "Bedrock Elevation Gap") => (0.05, 0.0..=1.),
        (_, "Bedrock Slope Gap") => (0., 0.0..=1.),
        (_, "Bedrock Slope Limit") => (2., 0.0..=10.),
        (_, "Velocity Drag Rate" | "Evaporation Rate") => (0.001, 0.0..=0.05),
        ("HydraulicProcedural", "Spatial Frequency") => (16., 1.0..=64.),
        ("HydraulicProcedural", "Erosion Strength" | "Deposition Strength") => (0.08, 0.0..=0.5),
        (_, "Gradient Response Exponent" | "Gradient Scaling Ratio" | "Reference Talus") => {
            (1., 0.05..=4.)
        }
        ("HydraulicSaleve", "Erosion Strength") => (0.4, 0.0..=2.),
        (_, "Maximum Slope (Domain Center)") => (3., 0.0..=16.),
        (_, "Minimum Slope (Domain Border)") => (0.6, 0.0..=16.),
        (_, "Convergence Tolerance") => (0.001, 0.0..=0.1),
        (_, "Sediment Deposition Strength" | "Fine Erosion Strength") => (0.2, 0.0..=1.),
        (_, "Drainage Exponent") => (0.4, 0.0..=1.),
        ("HydraulicStreamLog", "Erosion Strength") => (0.08, 0.0..=0.5),
        (_, "Water Saturation Threshold") => (0.05, 0.001..=1.),
        (_, "Influence Power") => (1.5, 0.1..=4.),

        // Angles.
        (_, "angle_span") => return (180., 0.0..=180., 0),
        (_, "Sun Zenith") => return (45., 0.0..=90., 0),
        (_, "angle_shift" | "ridge_angle_shift") => return degrees(20.),
        ("Phasor" | "GaborWaveFbm" | "Gavoronoise", "angle" | "Angle Offset") => {
            return degrees(0.);
        }
        (
            _,
            "Directional Bias Angle" | "Slope Angle Shift" | "Rotation Angle" | "Lee-Side Angle",
        ) => {
            return degrees(0.);
        }
        (_, "valley_angle0" | "bias_angle" | "Direction Angle") => return degrees(0.),
        (n, "angle") if n.starts_with("Wave") || n == "Step" || n == "Slope" => return degrees(0.),
        (_, "angle" | "Angle" | "Orientation Angle" | "Sun Azimuth") => return degrees(30.),

        // Shared groups.
        (_, "mask_radius") => (0.01, 0.0..=0.2),
        (_, "mask_gain" | "mask_gamma" | "Mix Factor") => (1., 0.0..=4.),
        (_, "Gain" | "Gamma") => (1., 0.01..=4.),
        (_, "Smoothing Radius") => (0., 0.0..=0.2),
        (_, "Noise Frequency") => (4., 0.5..=32.),
        (_, "Noise Amplitude") if node == "HydraulicProcedural" => (0.3, 0.0..=2.),
        ("Crater" | "ValleyFill" | "CoastalErosionProfile", "Noise Amplitude") => (0.2, 0.0..=1.),
        (_, "Noise Amplitude") => (0.05, 0.0..=1.),
        (_, "Noise Smoothness") => (0., 0.0..=1.),
        (_, "Persistence") => (0.5, 0.0..=1.),
        (_, "Lacunarity") => (2., 1.0..=4.),
        ("GaborWaveFbm" | "Phasor" | "IslandLandMask", "Weight") => (0., 0.0..=1.),
        (_, "Weight") => (0.7, 0.0..=1.),

        // Frequencies of single nodes.
        ("BasaltField", "Spatial Frequency") => (4., 0.5..=32.),
        (_, "medium_scale_kw_ratio") => (3., 1.0..=16.),
        (_, "small_scale_kw_ratio") => (8., 1.0..=32.),
        (_, "rugosity_kw_ratio" | "flatten_kw_ratio") => (1., 0.1..=16.),
        (_, "warp_kw") => (4., 0.5..=32.),
        (_, "ridge_noise_kw") => (4., 0.5..=32.),
        ("KernelGabor", "kw") => (2., 0.5..=16.),
        (_, "kw") => (4., 0.5..=32.),
        (_, "peak_kw") => (4., 0.5..=32.),
        (_, "radial_waviness_kw") => (5., 0.0..=32.),
        ("CloudLattice", "jitter_ratio" | "stagger_ratio") => (0.5, 0.0..=1.),
        (_, "kw_multiplier") => (2., 0.5..=8.),
        (
            "Rifts" | "Strata" | "StrataCells" | "WaveletNoise" | "Voronoise",
            "Spatial Frequency",
        ) => (8., 0.5..=64.),
        ("GaborWaveFbm" | "Phasor", "Spatial Frequency") => (8., 0.5..=64.),
        (
            "Voronoi" | "VoronoiFbm" | "PolygonField" | "PolygonFieldFbm" | "HemisphereFieldFbm",
            "Spatial Frequency",
        ) => (4., 0.5..=64.),
        ("Plates", "Spatial Frequency") => (4., 0.5..=32.),
        (_, "Spatial Frequency") => (2., 0.5..=32.),
        (_, "Frequency Scale") => (3., 0.5..=8.),

        // Sizes and distances.
        (_, "jitter.x" | "jitter.y" | "vsize") => (1., 0.0..=1.),
        (_, "rmin") => (0.1, 0.0..=1.),
        (_, "rmax") => (0.6, 0.0..=1.5),
        (_, "distance_min") => (0.03, 0.005..=0.3),
        (_, "distance_max") => (0.1, 0.005..=0.5),
        ("CloudRandomPowerLaw", "alpha") => (2., 1.01..=6.),
        ("CloudRandomWeibull", "lambda") => (0.05, 0.0..=0.3),
        ("CloudRandomWeibull", "k") => (2., 0.1..=8.),
        ("CloudShuffle" | "PathShuffle", _) => (0.02, 0.0..=0.5),
        ("PathDig", "width") => (0.01, 0.0..=0.2),
        ("PathDig", "decay") => (0.03, 0.0..=0.3),
        ("PathDig", "depth") => (0.05, 0.0..=0.5),
        ("PathDig", "flattening_radius") => (0.02, 0.0..=0.2),
        ("PathFind", "distance_exponent") => (1., 0.1..=4.),
        (_, "Inflation Radius") => (0.05, -0.3..=0.3),
        (_, "Step Size") => (0.02, 0.001..=0.2),
        (_, "Sigma") => (0.3, 0.0..=1.),
        ("PathMeanderize", "Noise Ratio") => (0.1, 0.0..=1.),
        (_, "Midpoint Radius") => (0.4, 0.0..=1.),
        (_, "Bed Half-Width") => (0.02, 0.0..=0.2),
        (_, "Bed Depth") => (0.03, 0.0..=0.3),
        (_, "Bed Base Height") => (0., -0.5..=0.5),
        (_, "Falloff Width Ratio") => (3., 0.0..=16.),
        (_, "Outer Linear Slope") => (0.1, 0.0..=4.),
        (_, "Profile Sharpness" | "Bottom Profile Sharpness" | "Erosion Profile Sharpness")
            if node != "Phasor" =>
        {
            (1., 0.1..=8.)
        }
        ("Ridgelines", "talus_global") => (2., 0.0..=8.),
        ("Ridgelines", "width") => (0.01, 0.0..=0.3),
        ("Ridgelines", "vmin") => (0., -1.0..=1.),
        ("Ridgelines", "k_smoothing") => (0.1, 0.0..=1.),
        ("Stamping", "kernel_radius") => (0.12, 0.0..=0.5),
        (
            "KernelCupola" | "KernelDiskSmooth" | "KernelGabor" | "KernelPrim"
            | "HeightmapToKernel",
            "radius",
        ) => (0.03, 0.0..=0.12),
        ("SetBorders", "radius") => (0.15, 0.0..=0.5),
        ("SetBorders", _) => (0., -1.0..=1.),
        (_, "overlap") if node.contains("Periodic") => (0.25, 0.01..=0.5),
        ("SelectMultiband3", "overlap") => (0.1, 0.0..=1.),
        (_, "overlap") => (0.3, 0.05..=0.9),
        (_, "patch_width") => (0.25, 0.05..=0.9),
        (_, "expansion_ratio") => (2., 1.0..=8.),
        (_, "filter_width_ratio") => (0.8, 0.01..=1.),
        (_, "Additional Depth" | "Additional Water Depth") => (0.03, 0.0..=0.3),
        (_, "Scarp Extent") => (0.05, 0.0..=0.3),
        (_, "Ground Shore Width") => (0.06, 0.0..=0.3),
        (_, "Water Shore Width Ratio") => (1.5, 0.0..=8.),
        (_, "Shore Slope") => (0.15, 0.0..=2.),
        (_, "Minimum Radius" | "Minimum Lake Radius" | "mininal_radius") => (0.02, 0.0..=0.3),
        (_, "Filter Radius") => (0.004, 0.0..=0.1),
        (_, "search_radius") => (0.1, 0.0..=0.5),
        ("Rift", "Radius") => (0.15, 0.0..=1.),
        ("Bump" | "SelectMidrange" | "Multisteps", "gain" | "Transition Shape Gain") => {
            (1., 0.01..=8.)
        }
        ("GaussianPulse", "radius") => (0.15, 0.0..=1.),
        ("BumpLorentzian" | "ConeComplex", "radius") => (0.45, 0.0..=1.),
        ("ConeSigmoid" | "IslandLandMask", "radius") => (0.3, 0.0..=1.),
        ("IslandLandMask", "displacement") => (0.2, 0.0..=1.),
        ("BumpLorentzian", "width_factor") => (0.3, 0.01..=2.),
        ("Blend" | "Blend3" | "Transfer", _) if name.starts_with("radius") => (0.02, 0.0..=0.2),
        (_, "Radius Max.") => (0.2, 0.0..=0.5),
        (_, "Radius Min.") => (0.002, 0.0..=0.2),
        ("SelectSoilRocks", "Max Radius") => (0.05, 0.0..=0.3),
        ("SelectSoilRocks", "Min Radius") => (0.004, 0.0..=0.1),
        (_, "Crater Radius") => (0.3, 0.0..=1.),
        (_, "Shore Smoothing Radius" | "Prefilter Radius") => (0., 0.0..=0.2),
        ("SelectCavities", "Selection Scale") => (0.05, 0.0..=0.3),
        ("SelectSlope" | "SelectAngle", "radius") => (0.005, 0.0..=0.2),
        ("Rugosity" | "ValleyWidth" | "SelectValley" | "SelectBlobLog", "radius") => {
            (0.03, 0.0..=0.2)
        }
        (_, "smoothing_radius") => (0.01, 0.0..=0.2),
        (_, "radius" | "Radius" | "Deposition Radius" | "Gradient Radius" | "Curvature Radius") => {
            (0.02, 0.0..=0.2)
        }

        // Slopes, per width of the field.
        ("ThermalFlatten" | "Slope", "talus_global") => (1., 0.0..=8.),
        ("ThermalFlatten", _) if name.starts_with("sigma") => (1., 0.0..=1.),
        ("Step", "slope") => (6., 0.0..=64.),
        ("Cone", "slope") => (2., 0.0..=8.),
        ("Strata", "slope") => (0.2, -1.0..=1.),
        ("ProjectTalus" | "FillTalus", "Slope" | "slope") => (2., 0.0..=16.),
        ("ClampOblique", "Slope") => (0.5, -4.0..=4.),
        (_, "Ref. Talus" | "talus_ref") => (1., 0.0..=8.),
        (_, "Base Repose Slope") => (1., 0.0..=8.),
        (_, "Slope" | "slope") => (1., 0.0..=8.),
        ("Multisteps", "Outer Slope") => (0.2, 0.0..=4.),
        ("Rift", "Outer Slope") => (0., -4.0..=4.),
        ("Rift", "Axial Slope") => (0., -4.0..=4.),
        ("Rift", "Depth") => (0.5, 0.0..=2.),
        ("Rift", "Bottom Depth") => (0.15, 0.0..=1.),
        ("Rift", "Bottom Extent") => (0.4, 0.0..=1.),
        ("Island", "Apex Slope") => (3., 0.0..=16.),
        ("Island", "Upper Slope Limit") => (1.5, 0.0..=8.),
        ("Island", "Lower Slope Limit") => (0.4, 0.0..=8.),
        ("Island", "Lee-Side Amplitude" | "Amplitude" | "Uplift Amplitude") => (0.2, 0.0..=1.),
        ("Island", "Radial Profile Gain") => (1., 0.05..=4.),
        ("Island", "Noise Smoothing" | "Shore Smoothing" | "Water Depth Level") => (0.2, 0.0..=1.),

        // Crater.
        ("Crater", "Asymmetry Ratio") => (1., 0.1..=4.),
        ("Crater", "Central Peak Extent" | "Rim Width") => (0.3, 0.0..=2.),
        ("Crater", "Central Peak Height" | "Rim Height") => (0.2, 0.0..=1.),
        ("Crater", "Elevation Offset") => (0., -1.0..=1.),
        ("Crater", "Rim Falloff") => (1., 0.0..=4.),

        // Mountains and the like.
        (_, "elevation") if node.starts_with("Mountain") || node == "ShatteredPeak" => {
            (1., 0.0..=2.)
        }
        ("Badlands", "elevation") => (1., 0.0..=2.),
        (n, "gamma" | "cone_alpha") if n != "Strata" => (1., 0.05..=4.),
        ("ConeComplex", "alpha") => (1.2, 0.05..=8.),
        ("ConeSigmoid", "alpha") => (2., 0.05..=8.),
        ("ConeComplex", "bias_amp" | "radial_waviness_amp") => (0.1, 0.0..=1.),
        ("ConeComplex", "bias_exponent" | "valley_decay_ratio") => (1., 0.0..=8.),
        ("Cone", "apex_elevation") => (1., 0.0..=2.),
        ("MountainInselberg", "scale") => (0.7, 0.05..=2.),
        (_, "scale") => (0.9, 0.05..=2.),
        ("MountainTibesti", "angle_spread_ratio") => (0.1, 0.0..=1.),
        (_, "base_noise_amp") => (0.1, 0.0..=1.),
        (_, "k_smoothing") if node.starts_with("Mountain") => (0.05, 0.0..=1.),
        ("Badlands" | "ShatteredPeak" | "NoiseRidged", "k_smoothing") => (0.1, 0.0..=1.),
        ("BasaltField", "large_scale_gain" | "medium_scale_gain") => (2., 0.05..=8.),
        ("BasaltField", "small_scale_amp" | "rugosity_amp") => (0.1, 0.0..=1.),
        ("BasaltField", "small_scale_overlay_amp") => (1., 0.0..=4.),
        ("Multisteps", "Elevation Exponent") => (1., 0.05..=4.),
        ("Multisteps", "Overall Scale") => (0.6, 0.05..=4.),
        ("Multisteps", "Amplitude") => (0.1, 0.0..=1.),
        ("Multisteps", "Smoothness") => (0.3, 0.0..=1.),
        ("Multisteps", "Step Width Ratio") => (0.3, 0.01..=1.),

        // Coherent patterns.
        (_, "gradient_scale" | "warp_scale") => (0.2, 0.0..=2.),
        ("NoiseParberry", "mu") => (1.1, 1.0..=4.),
        ("AbsSmooth", "mu") => (0.1, 0.0..=1.),
        (_, "z_cut_min") => (0.2, 0.0..=1.),
        (_, "z_cut_max") => (0.9, 0.0..=1.),
        ("Gavoronoise", "amplitude") => (0.3, 0.0..=2.),
        ("Gavoronoise", "angle_spread_ratio") => (0.8, 0.0..=1.),
        ("GaborWaveFbm", "angle_spread_ratio") => (0.1, 0.0..=1.),
        (_, "branch_strength") => (0.8, 0.0..=4.),
        (_, "slope_strength") => (0.5, 0.0..=4.),
        ("PolygonField" | "PolygonFieldFbm" | "HemisphereFieldFbm" | "WaveletNoise", "density") => {
            (0.8, 0.0..=1.)
        }
        ("PolygonField" | "PolygonFieldFbm", "clamping_dist") => (0.3, 0.0..=1.),
        ("PolygonField" | "PolygonFieldFbm", "clamping_k") => (0.2, 0.0..=1.),
        ("PolygonField" | "PolygonFieldFbm" | "HemisphereFieldFbm", "shift") => (0., 0.0..=1.),
        (_, "exp_sigma") => (0.1, 0.0..=1.),
        ("Voronoi" | "VoronoiFbm" | "Vorolines" | "VorolinesFbm" | "Vororand", "k_smoothing") => {
            (0.02, 0.0..=1.)
        }
        ("Stamping", "k_smoothing") => (0.05, 0.0..=1.),
        (_, "vorticity") => (0.3, 0.0..=4.),
        ("Vororand", "variability") => (0., 0.0..=1.),
        ("WhiteSparse", "Density") => (0.01, 0.0..=1.),
        ("WaveTriangular", "slant_ratio") => (0.5, 0.0..=1.),
        ("WaveDune", "xtop") => (0.7, 0.0..=1.),
        ("WaveDune", "xbottom") => (0.9, 0.0..=1.),
        (_, "phase_shift") => (0., 0.0..=8.),
        ("Paraboloid", "a" | "b") => (1., 0.01..=4.),
        ("Paraboloid", "v0") => (0., -1.0..=1.),

        // Filters and arithmetic.
        ("Bulkify", "amplitude") => (0.5, -2.0..=2.),
        ("Transfer", "amplitude") => (1., 0.0..=4.),
        ("Rifts", "amplitude") => (0.15, 0.0..=1.),
        ("Rifts", "clamp_vmin" | "remap_vmin" | "elevation_noise_shift") => (0., 0.0..=1.),
        ("Rifts", _) => (0.1, 0.0..=1.),
        ("Falloff", "strength") => (1., 0.0..=4.),
        ("ZeroedEdges", "Falloff Exponent") => (3., 0.05..=16.),
        (_, "Clamp Value") => (0.5, -1.0..=2.),
        ("ClampOblique", "Smoothing") => (0.1, 0.0..=1.),
        (_, "K Max" | "K Min") => (0.1, 0.0..=1.),
        ("Rescale", "scaling") => (0.5, -4.0..=4.),
        (_, "scaling") => (1., -4.0..=4.),
        ("ShiftElevation", "shift") => (0.2, -1.0..=1.),
        ("Warp", _) => (0.2, -2.0..=2.),
        ("Fold" | "SmoothFill", "k") => (0.05, 0.0..=1.),
        (_, "Gain Factor" | "factor" | "Gamma Exponent") => (2., 0.05..=8.),
        ("RecurveKura", _) => (2., 0.05..=8.),
        ("Mixer", "gain_factor") => (1., 0.05..=8.),
        ("Saturate", "k_smoothing") => (0.1, 0.0..=1.),
        ("DirectionalBlur", _) => (0.05, 0.0..=0.5),
        ("Laplace", "sigma") => (0.5, 0.0..=1.),
        (_, "transition_extent") => (0.05, 0.0..=1.),
        ("Blend" | "Blend3", _) if name.starts_with('k') => (0.1, 0.0..=1.),
        ("Blend" | "Blend3", _) => (1., -2.0..=2.),
        ("Zoom", _) => (2., 0.05..=16.),
        ("Cos", "frequency") => (12.566, 0.0..=64.),
        ("Abs" | "AbsSmooth", "vshift") => (0.5, -1.0..=1.),
        ("GaussianDecay", "sigma") => (0.4, 0.0..=2.),
        ("RadialDisplacementToXy", "smoothing") => (0.01, 0.0..=1.),
        ("FillTalus", _) => (0.1, 0.0..=1.),

        // Layers of rock.
        ("Strata", "gamma") => (0.4, 0.05..=4.),
        ("Strata", "kz") => (8., 0.5..=64.),
        ("Strata", "gamma_noise_ratio" | "noise_amp" | "ridge_noise_amp") => (0.1, 0.0..=1.),
        ("Strata", _) => (0., 0.0..=1.),
        (_, "Number of Strata") => (8., 1.0..=64.),
        (_, "Strata Strength") => (0.3, 0.0..=2.),
        ("StrataCells", "Base Noise Amplitude") => (0.3, 0.0..=2.),
        ("StrataPlates", "Skew" | "Direction Offset") => (0., -1.0..=1.),

        // Water.
        (_, "Elevation") => (0.35, 0.0..=1.),
        ("FloodingFromBoundaries", _) => (0.4, 0.0..=1.),
        (_, "depth_min") => (0.1, 0.0..=1.),
        (_, "Initial Water Depth" | "Snow Amount") => (0.03, 0.0..=0.3),
        (_, "Initial Material Depth") => (0.06, 0.0..=0.3),
        (_, "Dry-Out Threshold Ratio") => (0.1, 0.0..=1.),
        (_, "Relaxation Factor") => (1.8, 0.1..=1.95),
        ("MergeWaterDepths", _) => (0.01, 0.0..=0.3),
        (_, "Flow Power" | "Elevation Exponent" | "Slope Exponent") => (1., 0.05..=4.),
        (_, "Duration" | "Simulation Duration") => (0.3, 0.0..=1.),
        ("DepositionFillHoles", "Strength") => (1., 0.0..=1.),
        ("ThermalScree" | "ValleyFill", "Scree Max Elevation") => (0.5, 0.0..=1.),
        ("ValleyFill", "Deposition Gamma") => (1., 0.05..=4.),
        ("ValleyFill", "Deposition Ratio") => (0.7, 0.0..=1.),

        // Selectors.
        ("SelectRivers" | "SelectSoilFlow", "clipping_ratio" | "Clipping Ratio") => (0.4, 0.0..=1.),
        (_, "Flow Distrib. Exponent") => (1., 0.1..=4.),
        ("SelectInterval", "value1") | ("SelectMultiband3", "ratio1") => (0.3, -1.0..=2.),
        ("SelectInterval", "value2") | ("SelectMultiband3", "ratio2") => (0.7, -1.0..=2.),
        ("SelectPulse" | "SelectAngle", "sigma") => (0.1, 0.0..=1.),
        ("SelectSoilRocks" | "SelectSoilWeathered", "Saturation Limit" | "Gradient Gain") => {
            (1., 0.01..=4.)
        }
        (_, "Saturation Ratio") => (0.1, 0.0..=1.),
        ("ScanMask", "contrast") => (0.3, 0.0..=1.),
        ("AreaRemove", "Background Value") => (0., -1.0..=1.),
        (_, "weights.x" | "weights.y" | "weights.z") => (1., 0.0..=4.),

        // Colours.
        ("ColorAdjust", "Exposure" | "Temperature") => (0., -2.0..=2.),
        ("ColorAdjust", "Dither Amplitude") => (0., 0.0..=1.),
        ("ColorAdjust", _) => (1., 0.0..=4.),
        ("ColorizeSolid", "Transparency") => (0., 0.0..=1.),
        ("MixNormalMap", _) | ("ExportAsset", "Normal Map Scale") => (1., 0.0..=4.),
        ("SetAlpha", "alpha") => (1., 0.0..=1.),
        ("TextureAdvectionParticle", "advection_length") => (0.1, 0.0..=0.5),
        ("TextureAdvectionParticle", "value_persistence") => (0.9, 0.0..=1.),
        ("TextureSelectColor", "Tolerance") => (0.3, 0.0..=1.7),

        // Files.
        ("ExportAsset", "Elevation Scale") => (0.2, 0.0..=2.),
        ("ExportAsset", "Max Error") => (0.05, 0.0..=1.),
        (_, "xmin" | "ymin" | "zmin") => (0., -1000.0..=1000.),
        (_, "xmax" | "ymax" | "zmax") => (1., -1000.0..=1000.),
        _ => (0.5, 0.0..=1.),
    };
    (default, range, 3)
}

fn integer(node: &str, name: &str) -> (f64, RangeInclusive<f64>) {
    match (node, name) {
        ("Phasor" | "GaborWaveFbm" | "Gavoronoise" | "HydraulicProcedural", "Octaves") => {
            (4., 1.0..=12.)
        }
        (
            "VoronoiFbm" | "VorolinesFbm" | "PolygonFieldFbm" | "HemisphereFieldFbm"
            | "WaveletNoise" | "StrataCells",
            "Octaves",
        ) => (4., 1.0..=12.),
        ("RiverNetwork", "River Count") => (6., 1.0..=40.),
        ("RiverNetwork", "Lake Count") => (3., 0.0..=16.),
        ("ScatterObjects", "Most Objects") => (20_000., 1.0..=100_000.),
        ("PlaceSites", "Site Count") => (8., 1.0..=64.),
        ("RegionMask", "Region") => (1., 1.0..=REGIONS as f64),
        (_, "Octaves") => (8., 1.0..=12.),
        (_, "Propagation Direction (D8)") => (0., 0.0..=7.),
        ("CloudLattice", "npoints") => (64., 1.0..=4096.),
        (_, "npoints") => (100., 1.0..=5000.),
        (_, "Point Count Target") => (8., 2.0..=512.),
        ("PathFind", "downsampling") => (4., 1.0..=16.),
        ("PathFractalize", "Iterations") => (4., 0.0..=8.),
        ("PathFractalize", "Orientation") => (0., -1.0..=1.),
        ("PathMeanderize", "Solver Iterations") => (12., 0.0..=60.),
        ("PathMeanderize", "Edge Divisions") => (16., 1.0..=64.),
        ("PathResample", "Sampling Rate") => (8., 1.0..=64.),
        ("PathSmooth", "navg") => (2., 1.0..=32.),
        ("FindCutPath", "Samples") => (64., 3.0..=512.),
        ("FindCutPath", "Search Steps") => (12., 1.0..=64.),
        ("ExpandShrink" | "Fold", "iterations") => (1., 0.0..=8.),
        ("BlendPoissonBf", "iterations") => (100., 1.0..=500.),
        ("Laplace", "iterations") => (10., 0.0..=100.),
        ("DirectionalBlur", "steps") => (12., 1.0..=64.),
        ("ConvolveSVD", "rank") => (3., 1.0..=16.),
        ("WaterDepthFromMask", "Max Iterations") => (300., 1.0..=2000.),
        ("HydraulicSaleve", "Control Points Count") => (40_000., 1000.0..=250_000.),
        ("HydraulicSaleve", "Max. Iterations") => (12., 1.0..=60.),
        ("CoastalErosionDiffusion" | "CoastalErosionProfile", "Iterations") => (20., 0.0..=200.),
        ("ConeComplex", "valley_nb") => (8., 1.0..=64.),
        ("Crater", "Terrace Count") => (4., 0.0..=16.),
        ("Multisteps", "Number of Steps") => (4., 1.0..=32.),
        ("PolygonField" | "PolygonFieldFbm", "n_vertices_max") => (6., 3.0..=16.),
        ("PolygonField" | "PolygonFieldFbm", "n_vertices_min") => (3., 3.0..=16.),
        ("SelectSoilRocks", "Sampling Steps") => (6., 1.0..=24.),
        ("TextureAdvectionParticle", "iterations") => (1., 1.0..=16.),
        ("ExportTiled", "Leading Zeroes") => (0., 0.0..=8.),
        ("ExportWorld", _) => (4., 1.0..=16.),
        ("ExportTiled", _) => (4., 1.0..=64.),
        (_, "Solver Iteration Stride" | "Solver Stride") => (1., 1.0..=16.),
        ("FillTalus", "Radius Search") => (1., 1.0..=16.),
        ("StrataPlates", "Direction Offset") => (0., 0.0..=16.),
        _ => (4., 1.0..=64.),
    }
}

/// The value a setting of a new node has. Numbers come from [`number`].
pub fn setting(node: &str, kind: Kind, name: &str) -> Setting {
    match kind {
        Kind::Float | Kind::Integer | Kind::Seed | Kind::Frequency => {
            Setting::Number(number(node, kind, name).0)
        }
        Kind::Flag => Setting::Flag(flag(node, name)),
        Kind::Choice => Setting::Choice(choice(node, name)),
        Kind::Range => {
            let (a, b) = match (node, name) {
                ("Clamp", "Clamp") => (0.2, 0.8),
                ("Saturate", "range") => (0.1, 0.9),
                ("SnowMeltingMap", _) => (0.2, 0.8),
                ("ScatterObjects", "Size Range") => (0.5, 1.),
                _ => (0., 1.),
            };
            Setting::Range(a, b)
        }
        Kind::Text => Setting::Text(if name == "tag" { "tag" } else { "" }.into()),
        Kind::File => Setting::Text(String::new()),
        Kind::Vector => Setting::Place([0.5, 0.5]),
        Kind::Points => Setting::Points(match node {
            "Path" => vec![
                [0.15, 0.8, 1.],
                [0.35, 0.45, 1.],
                [0.6, 0.6, 1.],
                [0.85, 0.2, 1.],
            ],
            "RegionMap" => vec![
                [0.3, 0.28, 1.],
                [0.72, 0.36, 1.],
                [0.34, 0.68, 1.],
                [0.72, 0.74, 1.],
            ],
            _ => vec![[0.3, 0.3, 1.], [0.7, 0.4, 1.], [0.45, 0.75, 1.]],
        }),
        Kind::Canvas if node == "WorldSketch" => Setting::Canvas(first_sketch(CANVAS).into()),
        Kind::Canvas => Setting::Canvas(super::field::Field::constant(CANVAS, 0.).into()),
        Kind::Gradient => Setting::Gradient(LAND.to_vec()),
        Kind::Color => Setting::Color([0.62, 0.45, 0.29, 1.]),
        Kind::Curve => Setting::Curve(match node {
            // All bands as they are.
            "SpectralEqualizer" => vec![0.5; 2],
            _ => vec![0., 1.],
        }),
    }
}
/// Rows and columns of the painted heightmap.
pub const CANVAS: usize = 32;

fn flag(node: &str, name: &str) -> bool {
    matches!(
        (node, name),
        (
            "HydraulicParticle",
            "Enable Ridge Forcing" | "Enable Bedrock Resistance"
        ) | (
            "HydraulicProcedural",
            "Enable Base Noise" | "Enable Sediment Deposition"
        ) | (
            "HydraulicSaleve",
            "Enable Smoothing" | "Terrain Shape Preservation"
        ) | ("CoastalErosionProfile", "Enable Shore Smoothing")
            | (
                "ValleyFill" | "Rifts" | "StrataPlates" | "Crater" | "Rift",
                "Noise"
            )
            | ("StrataCells", "Enable Base Noise")
            | ("Strata", "enable_ridge_noise")
            | ("StrataPlates", "Random Directions")
            | ("Clamp", "Smooth Max" | "Smooth Min")
            | ("Rescale", "centered")
            | (
                "FindCutPath",
                "Favor Boundary Center" | "Favor Lower Elevation" | "Enable Path Smoothing"
            )
            | ("PathDig", "force_downhill")
            | ("PathInflate", "Enable Resampling")
            | (
                "PathMeanderize" | "PathFractalize",
                "Remove Geometric Loops"
            )
            | ("CloudToPath", "reorder_nns")
            | ("FloodingFromBoundaries", "from_west")
            | (
                "FlowSimulation",
                "Remove Small Flow Regions" | "Enable Filtering"
            )
            | ("SnowSimulation", "Enable Thermal Relaxation")
            | ("Stamping", "kernel_scale_amplitude" | "kernel_rotate")
            | (
                "KmeansClustering2" | "KmeansClustering3",
                "normalize_inputs"
            )
            | ("SelectCavities", "Enable Smoothing")
            | ("ColorizeGradient", "clamp_alpha")
            | ("SetAlpha", "clamp")
            | ("MixTexture", "use_sqrt_avg")
            | ("MountainInselberg", "round_shape" | "add_deposition")
            | ("BasaltField", "flatten_activate")
            | (_, "patch_flip" | "patch_rotate" | "patch_transpose")
            | (
                _,
                "sqrt_output" | "normalize" | "envelope" | "smooth_profile"
            )
            | ("Rift", "Scale Radius with Depth")
            | ("ExportTiled" | "ExportWorld", "Overlapping Edges")
            | ("ExportNormalMap", "16bit")
            | ("ExportAsset", "Real Size in Metres")
            | ("Rotate", "zoom_in")
    )
}

fn choice(node: &str, name: &str) -> usize {
    match (node, name) {
        (_, "Mix Method" | "mask_type") => 0,
        ("Noise" | "NoiseFbm" | "NoiseIq" | "NoiseJordan" | "NoisePingpong", "Type")
        | ("NoiseRidged" | "NoiseSwiss" | "IslandLandMask", "Type")
        | (_, "Noise Type") => super::noise::PERLIN,
        // Smooth cross-sections, and the look most often wanted of cells.
        ("FlatbedCarve" | "HydraulicProcedural" | "ConeComplex" | "Rift", _) => 1,
        (_, "blend_method") => 0,
        ("Vorolines" | "VorolinesFbm", "return_type") => 6,
        ("KernelPrim" | "ExpandShrink", _) => 3,
        ("HeightmapToKernel", _) => 3,
        ("CloudRandom", _) => 2,
        ("FindCutPath", "End Boundary") => 1,
        ("SelectSoilRocks", _) => 2,
        ("PathResample", _) => 3,
        _ => 0,
    }
}
