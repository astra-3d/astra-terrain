//! Colours, normal maps and what turns them into heightmaps and back.
use super::super::field::{Field, Picture, Value, neighbours, parallel, ramp};
use super::super::noise::{hash, random, unit};
use super::{Node, Out, Setting, filters::Quilt, geometry, one};

type Rgba = [f32; 4];

pub fn compute(node: &Node<'_>) -> Option<Out> {
    let n = node.n;
    let name = node.spec.name;
    let picture = match name {
        "HeightmapToKernel" => {
            let h = node.height("heightmap")?;
            let size = ((node.f("radius") * n as f32).ceil() as usize).clamp(1, 64) * 2 + 1;
            let mut field = h.resized(size);
            if node.on("envelope") {
                let rim = geometry::kernel(node.pick("envelope_kernel"), size);
                field = field.zip(&rim, |a, b| a * b);
            }
            return Some(vec![(
                "kernel",
                geometry::kernel_value(field, node.on("normalize")),
            )]);
        }
        "HeightmapToMask" => return one("mask", node.height("input")?.clone().normalized()),
        "HeightmapToNormalMap" => normals(node.height("input")?, 1.),
        "HeightmapToRGBA" => {
            let channels = ["R", "G", "B"].map(|c| node.sampler(c, 0.));
            let alpha = node.sampler("A", 1.);
            Picture::generate(n, |x, y| {
                let [r, g, b] = [0, 1, 2].map(|i: usize| channels[i](x, y).clamp(0., 1.));
                [r, g, b, alpha(x, y).clamp(0., 1.)]
            })
        }
        "ColorAdjust" => adjust(node, node.texture("texture_in")?),
        "ColorizeGradient" => {
            let Setting::Gradient(stops) = node.find("Gradient")? else {
                return None;
            };
            let level = node.height("level")?;
            let (lo, hi) = level.range();
            let (alpha, noise) = (node.sampler("alpha", 1.), node.sampler("noise", 0.));
            let (clamp, turn, back) = (
                node.on("clamp_alpha"),
                node.on("reverse_alpha"),
                node.on("reverse_colormap"),
            );
            Picture::generate(n, |x, y| {
                let t = (level.at(x, y) - lo) / (hi - lo).max(1e-6) + noise(x, y);
                let t = t.clamp(0., 1.);
                let mut color = sample(stops, if back { 1. - t } else { t });
                let mut a = alpha(x, y);
                if clamp {
                    a = a.clamp(0., 1.);
                }
                if turn {
                    a = 1. - a;
                }
                color[3] *= a;
                color
            })
        }
        "ColorizeSolid" => {
            let color = chosen(node, "Solid Color")?;
            let through = 1. - node.f("Transparency");
            let alpha = node.sampler("alpha", 1.);
            Picture::generate(n, |x, y| {
                [
                    color[0],
                    color[1],
                    color[2],
                    color[3] * through * alpha(x, y),
                ]
            })
        }
        "MixNormalMap" => {
            let (a, b) = (
                node.texture("normal map base"),
                node.texture("normal map detail"),
            );
            match (a, b) {
                (Some(a), Some(b)) => {
                    mix_normals(a, b, node.pick("blending_method"), node.f("detail_scaling"))
                }
                (a, b) => a.or(b)?.clone(),
            }
        }
        "MixTexture" => {
            let layers: Vec<&Picture> = ["texture1", "texture2", "texture3", "texture4"]
                .into_iter()
                .filter_map(|name| node.texture(name))
                .collect();
            layers.first()?;
            let (opaque, squares) = (node.on("reset_output_alpha"), node.on("use_sqrt_avg"));
            Picture::generate(n, |x, y| {
                let mut out = layers[0].at(x, y);
                for layer in &layers[1..] {
                    // Each texture lies over the ones before it.
                    let top = layer.at(x, y);
                    let a = top[3] + out[3] * (1. - top[3]);
                    let share = if a > 0. { top[3] / a } else { 0. };
                    for k in 0..3 {
                        out[k] = if squares {
                            // Averaging squares keeps mixed colours bright.
                            (out[k].powi(2) * (1. - share) + top[k].powi(2) * share).sqrt()
                        } else {
                            out[k] * (1. - share) + top[k] * share
                        };
                    }
                    out[3] = a;
                }
                if opaque {
                    out[3] = 1.;
                }
                out
            })
        }
        "SetAlpha" => {
            let texture = node.texture("texture in")?;
            let k = node.f("alpha");
            let (alpha, noise) = (node.sampler("alpha", 1.), node.sampler("noise", 0.));
            let (clamp, turn) = (node.on("clamp"), node.on("reverse"));
            Picture::generate(n, |x, y| {
                let [r, g, b, _] = texture.at(x, y);
                let mut a = k * alpha(x, y) + noise(x, y);
                if turn {
                    a = 1. - a;
                }
                [r, g, b, if clamp { a.clamp(0., 1.) } else { a.max(0.) }]
            })
        }
        "TextureAdvectionParticle" => carried(node)?,
        "TextureQuiltingExpand" | "TextureQuiltingShuffle" => return quilted(node),
        "TextureSelectColor" => {
            let (texture, color) = (node.texture("texture")?, chosen(node, "Color")?);
            let reach = node.f("Tolerance").max(1e-3);
            return one(
                "mask",
                Field::generate(n, |x, y| {
                    let c = texture.at(x, y);
                    let d = (0..3)
                        .map(|k| (c[k] - color[k]).powi(2))
                        .sum::<f32>()
                        .sqrt();
                    1. - ramp(reach * 0.5, reach, d)
                }),
            );
        }
        "TextureSplitChannels" => {
            let texture = node.texture("texture")?;
            return Some(
                ["R", "G", "B", "A"]
                    .into_iter()
                    .enumerate()
                    .map(|(k, name)| (name, texture.channel(k).into()))
                    .collect(),
            );
        }
        "TextureToHeightmap" => {
            let texture = node.texture("texture")?;
            return one(
                "elevation",
                Field::generate(n, |x, y| luminance(texture.at(x, y))),
            );
        }
        "TextureUvChecker" => {
            let count = 8 << node.pick("size").min(3);
            Picture::generate(n, |x, y| {
                let place = |v: f32| ((v * count as f32) as usize).min(count - 1);
                let (i, j) = (place(x), place(y));
                // The colour tells the column and row, light and dark tell cells apart.
                let (u, v) = (i as f32 / (count - 1) as f32, j as f32 / (count - 1) as f32);
                let shade = if (i + j) % 2 == 0 { 0.92 } else { 0.55 };
                [
                    (0.25 + 0.75 * u) * shade,
                    (0.25 + 0.75 * v) * shade,
                    0.6 * shade,
                    1.,
                ]
            })
        }
        _ => return None,
    };
    one(node.spec.outputs[0].1, picture)
}

fn chosen(node: &Node<'_>, name: &str) -> Option<Rgba> {
    match node.find(name)? {
        Setting::Color(color) => Some(*color),
        _ => None,
    }
}
pub fn luminance(c: Rgba) -> f32 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

/// The colour at a place of a gradient.
pub fn sample(stops: &[(f32, Rgba)], t: f32) -> Rgba {
    let after = stops.iter().position(|s| s.0 >= t);
    match after {
        Some(0) => stops[0].1,
        Some(i) => {
            let ((a, p), (b, q)) = (stops[i - 1], stops[i]);
            let k = (t - a) / (b - a).max(1e-6);
            std::array::from_fn(|c| p[c] + (q[c] - p[c]) * k)
        }
        None => stops.last().map_or([0.; 4], |s| s.1),
    }
}
/// Sea floor to snow: the gradient a new node starts with.
pub const LAND: [(f32, Rgba); 8] = [
    (0., [0.07, 0.18, 0.27, 1.]),
    (0.11, [0.23, 0.42, 0.46, 1.]),
    (0.135, [0.72, 0.65, 0.49, 1.]),
    (0.2, [0.39, 0.45, 0.25, 1.]),
    (0.42, [0.45, 0.44, 0.28, 1.]),
    (0.62, [0.50, 0.42, 0.33, 1.]),
    (0.82, [0.62, 0.57, 0.51, 1.]),
    (1., [0.95, 0.95, 0.94, 1.]),
];

/// Directions that face away from the ground, as colours. Green points up the picture.
pub fn normals(h: &Field, strength: f32) -> Picture {
    let [dx, dy] = h.gradient();
    Picture {
        n: h.n,
        data: dx
            .data
            .iter()
            .zip(&dy.data)
            .map(|(&x, &y)| encode([-x * strength, y * strength, 1.]))
            .collect(),
    }
}
fn encode(v: [f32; 3]) -> Rgba {
    let length = v.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-9);
    let [x, y, z] = v.map(|v| v / length * 0.5 + 0.5);
    [x, y, z, 1.]
}
fn decode(c: Rgba) -> [f32; 3] {
    [c[0] * 2. - 1., c[1] * 2. - 1., (c[2] * 2. - 1.).max(1e-3)]
}
pub fn mix_normals(a: &Picture, b: &Picture, method: usize, scale: f32) -> Picture {
    Picture::generate(a.n, |x, y| {
        let (p, mut q) = (decode(a.at(x, y)), decode(b.at(x, y)));
        q[0] *= scale;
        q[1] *= scale;
        encode(match method {
            // The slopes of both add up.
            1 => [p[0] / p[2] + q[0] / q[2], p[1] / p[2] + q[1] / q[2], 1.],
            2 => [p[0] + q[0], p[1] + q[1], p[2] * q[2]],
            3 => [p[0] + q[0], p[1] + q[1], p[2] + q[2]],
            _ => {
                // The detail is turned to stand on the surface of the base.
                let t = [p[0], p[1], p[2] + 1.];
                let d = t[0] * -q[0] + t[1] * -q[1] + t[2] * q[2];
                [t[0] * d / t[2] + q[0], t[1] * d / t[2] + q[1], d - q[2]]
            }
        })
    })
}

fn adjust(node: &Node<'_>, texture: &Picture) -> Picture {
    let (a, b) = node.range("Levels");
    let (contrast, light) = (node.f("Contrast"), node.f("Exposure").exp2());
    let (strong, gamma) = (node.f("Saturation"), node.f("Gamma").max(0.01));
    let (warm, dither) = (node.f("Temperature"), node.f("Dither Amplitude"));
    let (aces, agx, film) = (
        node.on("ACES Tonemap"),
        node.on("AGX Tonemap"),
        node.on("Filmic Tonemap"),
    );
    let n = node.n;
    let last = (n - 1).max(1) as f32;
    let data = parallel(n, |i, j| {
        let [r, g, bl, alpha] = texture.at(i as f32 / last, j as f32 / last);
        let mut c = [r * (1. + warm * 0.3), g, bl * (1. - warm * 0.3)].map(|v| {
            let v = (v - a) / (b - a).max(1e-6);
            ((v * light - 0.5) * contrast + 0.5).max(0.)
        });
        let grey = luminance([c[0], c[1], c[2], 1.]);
        c = c.map(|v| (grey + (v - grey) * strong).max(0.));
        // Three ways to bend highlights so that they do not clip.
        if aces {
            c = c.map(|v| (v * (2.51 * v + 0.03)) / (v * (2.43 * v + 0.59) + 0.14));
        }
        if agx {
            c = c.map(|v| {
                let t = (((v + 1e-4).log2() + 10.) / 14.).clamp(0., 1.);
                ramp(0.25, 1.05, t)
            });
        }
        if film {
            c = c.map(|v| 1. - (-v * 1.8).exp());
        }
        let grain = (unit(hash(i as i32, j as i32, 77)) - 0.5) * dither * 0.1;
        let [r, g, b] = c.map(|v| (v.max(0.).powf(1. / gamma) + grain).clamp(0., 1.));
        [r, g, b, alpha]
    });
    Picture { n, data }
}

/// Colour washed downhill by drops of water.
fn carried(node: &Node<'_>) -> Option<Picture> {
    let (texture, h) = (node.texture("input")?, node.height("elevation")?);
    let n = node.n;
    let sign = if node.on("reverse") { 1. } else { -1. };
    let slope = h.blurred(2. / n as f32).gradient();
    let length = node.f("advection_length");
    let steps = ((length * n as f32) as usize).clamp(1, 2048);
    let (inertia, keep) = (
        node.f("inertia").clamp(0., 0.99),
        node.f("value_persistence").clamp(0., 1.),
    );
    let push = node.sampler("advection_mask", 1.);
    let count = (node.f("particle_density") * (n * n) as f32 * 0.25) as usize;
    let last = (n - 1) as f32;
    let start = Picture::generate(n, |x, y| texture.at(x, y));
    let mut out = start.clone();
    let seed = node.seed();
    for round in 0..node.i("iterations").clamp(1, 32) {
        for drop in 0..count {
            let r: [f32; 2] = random(drop as i32, round as i32, seed);
            let (mut x, mut y) = (r[0], r[1]);
            let mut color = out.at(x, y);
            let (mut dx, mut dy) = (0f32, 0f32);
            for _ in 0..steps {
                let k = (y * last) as usize * n + (x * last) as usize;
                dx = dx * inertia + sign * slope[0].data[k] * (1. - inertia);
                dy = dy * inertia + sign * slope[1].data[k] * (1. - inertia);
                let d = dx.hypot(dy);
                let step = push(x, y) / last;
                if d < 1e-5 || step <= 0. {
                    break;
                }
                x += dx / d * step;
                y += dy / d * step;
                if !(0. ..=1.).contains(&x) || !(0. ..=1.).contains(&y) {
                    break;
                }
                let spot = &mut out.data[(y * last) as usize * n + (x * last) as usize];
                for c in 0..4 {
                    // The drop leaves some of its colour and takes some along.
                    let here = spot[c];
                    spot[c] = here + (color[c] - here) * 0.3 * keep;
                    color[c] += (here - color[c]) * (1. - keep) * 0.3;
                }
            }
        }
    }
    if node.on("post_filtering") {
        let k = node.f("post_filtering_sigma").clamp(0., 1.);
        let old = out.clone();
        out.data = parallel(n, |x, y| {
            let k0 = y * n + x;
            let (mut sum, mut total) = ([0.; 4], 0.);
            for m in neighbours(n, k0) {
                (0..4).for_each(|c| sum[c] += old.data[m][c]);
                total += 1.;
            }
            std::array::from_fn(|c| old.data[k0][c] * (1. - k) + sum[c] / total * k)
        });
    }
    Some(match node.mask() {
        Some(mask) => Picture::generate(n, |x, y| {
            let (a, b, w) = (start.at(x, y), out.at(x, y), mask.at(x, y));
            std::array::from_fn(|c| a[c] + (b[c] - a[c]) * w)
        }),
        None => out,
    })
}

/// All layers cut into the same patches, so that they still fit together.
fn quilted(node: &Node<'_>) -> Option<Out> {
    let (map, texture) = (
        node.height("heightmap (guide)"),
        node.texture("texture (guide)"),
    );
    let guide = match (map, texture) {
        (Some(h), _) => h.clone().normalized(),
        (None, Some(t)) => Field::generate(node.n.min(256), |x, y| luminance(t.at(x, y))),
        _ => return None,
    };
    let quilt = Quilt::new(node, &guide, 1);
    let lay = |t: &Picture| -> Value {
        Picture {
            n: node.n,
            data: quilt.lay(|_, x, y| t.at(x, y)),
        }
        .into()
    };
    let mut out: Out = Vec::new();
    if let Some(h) = map {
        out.push(("heightmap", quilt.field(&[h]).into()));
    }
    if let Some(t) = texture {
        out.push(("texture", lay(t)));
    }
    for (from, to) in [
        ("texture A", "texture A out"),
        ("texture B", "texture B out"),
        ("texture C", "texture C out"),
        ("texture D", "texture D out"),
    ] {
        if let Some(t) = node.texture(from) {
            out.push((to, lay(t)));
        }
    }
    Some(out)
}

/// A value as a square of colours, for the cards and the flat viewer.
pub fn picture_of(value: &Value, side: usize) -> Picture {
    match value {
        Value::Height(field) | Value::Kernel(field) => {
            let (lo, hi) = field.range();
            let span = (hi - lo).max(1e-6);
            Picture::generate(side, |x, y| {
                let v = (field.at(x, y) - lo) / span;
                [v, v, v, 1.]
            })
        }
        Value::Texture(texture) => Picture::generate(side, |x, y| {
            let [r, g, b, a] = texture.at(x, y);
            // Squares show where it is see-through.
            let square = ((x * 8.) as usize + (y * 8.) as usize) % 2;
            let back = 0.25 + 0.12 * square as f32;
            let a = a.clamp(0., 1.);
            [r, g, b]
                .map(|v| back + (v - back) * a)
                .into_iter()
                .chain([1.])
                .enumerate()
                .fold([0.; 4], |mut out, (i, v)| {
                    out[i] = v;
                    out
                })
        }),
        Value::Cloud(points) => drawn(side, &geometry::coverage(side, points, None, 0.012)),
        Value::Path(line) => drawn(
            side,
            &geometry::coverage(side, &line.points, Some(line), 0.012),
        ),
        Value::Vector(values) => {
            // Bars, one per number, or per group of numbers if there are many.
            let count = values.len().clamp(1, side / 2);
            let bars: Vec<f32> = (0..count)
                .map(|i| values.get(i * values.len() / count).copied().unwrap_or(0.))
                .collect();
            let lo = bars.iter().copied().fold(0., f32::min);
            let hi = bars.iter().copied().fold(1e-6, f32::max);
            Picture::generate(side, |x, y| {
                let v = (bars[((x * count as f32) as usize).min(count - 1)] - lo) / (hi - lo);
                let on = if 1. - y < v { 0.85 } else { 0.08 };
                [on, on, on, 1.]
            })
        }
    }
}
fn drawn(n: usize, cover: &[f32]) -> Picture {
    Picture {
        n,
        data: cover
            .iter()
            .map(|&v| [0.08 + 0.85 * v, 0.08 + 0.85 * v, 0.08 + 0.85 * v, 1.])
            .collect(),
    }
}

/// A hue for tests and labels.
#[cfg(test)]
pub fn sample_picture(n: usize) -> Value {
    Picture::generate(n, |x, y| {
        [
            x,
            (y * std::f32::consts::TAU).sin() * 0.5 + 0.5,
            (x * 9.).sin() * 0.5 + 0.5,
            0.4 + 0.6 * y,
        ]
    })
    .into()
}
