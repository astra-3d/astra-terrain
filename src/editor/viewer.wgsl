struct Scene {
    eye: vec4f,      // position, height scale
    right: vec4f,    // axis, horizontal zoom
    up: vec4f,       // axis, vertical zoom
    forward: vec4f,  // axis, near plane
    sun: vec4f,      // direction towards it, whether it casts shadows
    field: vec4f,    // samples per side, mesh vertices per side, normal strength, gamma
    look: vec4f,     // wireframe, normals, coloured, tone mapping
    map: vec4f,      // centre of the map, its size in viewer heights, width over height
    tone: vec4f,     // lowest and highest value, colours of the map, its shading
    size: vec4f,     // viewer in pixels, whether it is a map, whether there is ground
    light: vec4f,    // brightness of the picture, the sun and the sky, and the haze
    object: vec4f,   // shape of the objects, height of one of size 1
}
@group(0) @binding(0) var<uniform> u: Scene;
@group(0) @binding(1) var heights: texture_2d<f32>;
@group(0) @binding(2) var depths: texture_2d<f32>;
@group(0) @binding(3) var colors: texture_2d<f32>;
@group(0) @binding(4) var normals: texture_2d<f32>;

struct Varying {
    @builtin(position) clip: vec4f,
    @location(0) world: vec3f,
    @location(1) uv: vec2f,
    @location(2) @interpolate(flat) kind: u32,
}
const TERRAIN = 0u;
const WALL = 1u;
const BACKDROP = 2u;
const PLANE = 3u;
const WATER = 4u;
const MAP = 5u;

fn sample_at(map: texture_2d<f32>, uv: vec2f) -> vec4f {
    let last = vec2f(textureDimensions(map)) - 1.;
    let p = clamp(uv, vec2f(0.), vec2f(1.)) * last;
    let i = vec2u(p);
    let j = min(i + 1u, vec2u(last));
    let f = fract(p);
    let a = mix(textureLoad(map, i, 0), textureLoad(map, vec2u(j.x, i.y), 0), f.x);
    let b = mix(textureLoad(map, vec2u(i.x, j.y), 0), textureLoad(map, j, 0), f.x);
    return mix(a, b, f.y);
}
/// The four weights of a smooth curve through the samples around a place, and their slopes.
fn curve(t: f32) -> vec4f {
    let s = 1. - t;
    return vec4f(s * s * s, 3. * t * t * t - 6. * t * t + 4., 3. * s * s * s - 6. * s * s + 4., t * t * t) / 6.;
}
fn rise(t: f32) -> vec4f {
    let s = 1. - t;
    return vec4f(-s * s, 3. * t * t - 4. * t, -3. * s * s + 4. * s, t * t) * 0.5;
}
/// A map without the corners that straight lines between its samples have.
fn smooth_at(map: texture_2d<f32>, uv: vec2f) -> vec4f {
    let last = vec2f(textureDimensions(map)) - 1.;
    let p = clamp(uv, vec2f(0.), vec2f(1.)) * last;
    let i = vec2i(p);
    let f = fract(p);
    let across = curve(f.x);
    let down = curve(f.y);
    var sum = vec4f(0.);
    for (var y = 0; y < 4; y++) {
        for (var x = 0; x < 4; x++) {
            let k = clamp(i + vec2i(x, y) - 1, vec2i(0), vec2i(last));
            sum += textureLoad(map, k, 0) * across[x] * down[y];
        }
    }
    return sum;
}
/// How steeply the ground rises along both sides of the map.
fn climb(uv: vec2f) -> vec2f {
    let last = vec2f(textureDimensions(heights)) - 1.;
    let p = clamp(uv, vec2f(0.), vec2f(1.)) * last;
    let i = vec2i(p);
    let f = fract(p);
    let across = curve(f.x);
    let down = curve(f.y);
    let dx = rise(f.x);
    let dy = rise(f.y);
    var sum = vec2f(0.);
    for (var y = 0; y < 4; y++) {
        for (var x = 0; x < 4; x++) {
            let k = clamp(i + vec2i(x, y) - 1, vec2i(0), vec2i(last));
            sum += textureLoad(heights, k, 0).x * vec2f(dx[x] * down[y], across[x] * dy[y]);
        }
    }
    return sum * last * u.eye.w;
}
fn ground(uv: vec2f) -> f32 { return sample_at(heights, uv).x * u.eye.w; }

fn project(world: vec3f) -> vec4f {
    let d = world - u.eye.xyz;
    let w = dot(d, u.forward.xyz);
    let near = u.forward.w;
    return vec4f(dot(d, u.right.xyz) * u.right.w, dot(d, u.up.xyz) * u.up.w, (w - near) * 1.001, w);
}
/// The same, but drawn as if it were a little nearer: `lift` in the units of the world.
fn project_nearer(world: vec3f, lift: f32) -> vec4f {
    var clip = project(world);
    let near = u.forward.w;
    let w = max(clip.w - min(lift, clip.w * 0.1), near);
    if clip.w > near { clip.z = (w - near) * 1.001 / w * clip.w; }
    return clip;
}
/// Water and the bridges over it, against ground that is finer than the mesh.
const LIFT = 0.0008;
/// Where a place in the unit square is on the flat map.
fn on_map(uv: vec2f) -> vec2f {
    let p = (uv - u.map.xy) * u.map.z * 2.;
    return vec2f(p.x / u.map.w, -p.y);
}

@vertex
fn vertex(@builtin(vertex_index) index: u32, @builtin(instance_index) kind: u32) -> Varying {
    var out: Varying;
    out.kind = kind;
    let corner = vec2f(f32(index & 1u), f32((index >> 1u) & 1u));
    if kind == BACKDROP {
        out.uv = corner;
        out.clip = vec4f(corner.x * 2. - 1., 1. - corner.y * 2., 1., 1.);
        return out;
    }
    if kind == MAP {
        out.uv = corner;
        out.clip = vec4f(on_map(corner), 0.5, 1.);
        return out;
    }
    if kind == PLANE {
        out.uv = corner;
        out.world = vec3f(corner.x * 6. - 3., -0.004, corner.y * 6. - 3.);
        out.clip = project(out.world);
        return out;
    }
    let side = u32(u.field.y);
    let last = f32(side - 1u);
    var y = 0.;
    if index < side * side {
        out.uv = vec2f(f32(index % side), f32(index / side)) / last;
        y = ground(out.uv);
        if kind == WATER { y += sample_at(depths, out.uv).x * u.eye.w; }
    } else {
        // The walls: two vertices per step along each edge, the upper one first.
        let i = index - side * side;
        let edge = i / (2u * side);
        let t = f32((i / 2u) % side) / last;
        out.kind = WALL;
        switch edge {
            case 0u: { out.uv = vec2f(t, 0.); }
            case 1u: { out.uv = vec2f(1., t); }
            case 2u: { out.uv = vec2f(1. - t, 1.); }
            default: { out.uv = vec2f(0., 1. - t); }
        }
        y = select(ground(out.uv), 0., (i & 1u) == 1u);
    }
    out.world = vec3f(out.uv.x * 2. - 1., y, out.uv.y * 2. - 1.);
    out.clip = project(out.world);
    // The mesh is coarser than the ground. What decides about the shore is the depth, so
    // the water is a little nearer than the ground it meets.
    if kind == WATER { out.clip = project_nearer(out.world, LIFT); }
    return out;
}

/// How much of the sun reaches a point, from 0 to 1.
fn sunlight(start: vec3f) -> f32 {
    if u.sun.w < 0.5 { return 1.; }
    var light = 1.;
    var t = 0.012;
    for (var i = 0; i < 48; i++) {
        let p = start + u.sun.xyz * t;
        let uv = p.xz * 0.5 + 0.5;
        if any(uv < vec2f(0.)) || any(uv > vec2f(1.)) || p.y > u.eye.w * 1.2 { break; }
        light = min(light, 1. - (ground(uv) - p.y) * 40.);
        if light <= 0. { return 0.; }
        t *= 1.12;
    }
    return clamp(light, 0., 1.);
}

fn finish(color: vec3f) -> vec3f {
    var c = max(color * u.light.x, vec3f(0.));
    if u.look.w > 0.5 { c = c * (2.51 * c + 0.03) / (c * (2.43 * c + 0.59) + 0.14); }
    return c;
}

/// The direction the ground faces, with the bumps of the normal map on it.
fn facing(uv: vec2f) -> vec3f {
    var slope = climb(uv) * 0.5 * u.field.z;
    let bump = sample_at(normals, uv).xyz * 2. - 1.;
    slope += vec2f(-bump.x, bump.y) / max(bump.z, 0.05) * u.field.z;
    return normalize(vec3f(-slope.x, 1., -slope.y));
}

/// Colours of the map for a value from 0 to 1: grey, land or heat.
fn palette(v: f32) -> vec3f {
    if u.tone.z < 0.5 { return vec3f(v); }
    if u.tone.z < 1.5 {
        let low = mix(vec3f(0.17, 0.35, 0.24), vec3f(0.55, 0.60, 0.33), smoothstep(0., 0.35, v));
        let high = mix(low, vec3f(0.56, 0.42, 0.30), smoothstep(0.3, 0.7, v));
        return mix(high, vec3f(0.96), smoothstep(0.72, 1., v));
    }
    let dark = mix(vec3f(0.02, 0.02, 0.09), vec3f(0.55, 0.12, 0.42), smoothstep(0., 0.45, v));
    let warm = mix(dark, vec3f(0.96, 0.48, 0.22), smoothstep(0.4, 0.75, v));
    return mix(warm, vec3f(1., 0.96, 0.70), smoothstep(0.72, 1., v));
}
/// From 0 on land to 1 in the water, over a pixel or the water's first centimetres.
fn wetness(depth: f32) -> f32 {
    return smoothstep(0., max(fwidth(depth), 0.0004), depth);
}
fn water_color(depth: f32) -> vec3f {
    return mix(vec3f(0.36, 0.62, 0.70), vec3f(0.05, 0.22, 0.36), clamp(depth * 6., 0., 1.));
}

@fragment
fn fragment(v: Varying) -> @location(0) vec4f {
    if v.kind == BACKDROP {
        let g = mix(0.25, 0.285, v.uv.y);
        return vec4f(vec3f(g), 1.);
    }
    let line_width = fwidth(v.uv * 64.);
    let grid_width = fwidth(v.world.xz * 4.);
    let normal = facing(v.uv);
    if v.kind == MAP {
        var base = vec3f(0.5);
        if u.size.w > 0.5 {
            let height = sample_at(heights, v.uv).x;
            base = palette(clamp((height - u.tone.x) / (u.tone.y - u.tone.x), 0., 1.));
        }
        if u.look.z > 0.5 {
            let c = smooth_at(colors, v.uv);
            base = mix(base, c.rgb, c.a);
        }
        if u.look.y > 0.5 { base = normal.xzy * 0.5 + 0.5; }
        else if u.tone.w > 0.5 { base *= 0.25 + 0.95 * max(dot(normal, u.sun.xyz), 0.); }
        let depth = smooth_at(depths, v.uv).y;
        return vec4f(mix(base, water_color(depth), wetness(depth) * 0.85), 1.);
    }
    if v.kind == PLANE {
        let lines = abs(fract(v.world.xz * 4. + 0.5) - 0.5) / grid_width;
        let line = 1. - clamp(min(lines.x, lines.y), 0., 1.);
        let fade = 1. - smoothstep(1.2, 3., length(v.world.xz));
        let inside = all(abs(v.world.xz) < vec2f(1.));
        let light = select(sunlight(v.world), 1., inside);
        return vec4f(mix(vec3f(0.05), vec3f(0.55), line * light), fade * (0.25 + 0.5 * (1. - light) + 0.35 * line));
    }
    if v.kind == WALL { return vec4f(vec3f(0.115), 1.); }
    let light = max(dot(normal, u.sun.xyz), 0.) * sunlight(v.world + vec3f(0., 0.002, 0.));
    if v.kind == WATER {
        let depth = smooth_at(depths, v.uv).y;
        let wet = wetness(depth);
        if wet <= 0. { discard; }
        let deep = clamp(depth * 6., 0., 1.);
        let view = normalize(u.eye.xyz - v.world);
        let glint = pow(max(dot(normalize(view + u.sun.xyz), vec3f(0., 1., 0.)), 0.), 120.);
        return vec4f(finish(water_color(depth) + glint * 0.5), wet * mix(0.55, 0.94, deep));
    }
    if u.look.y > 0.5 { return vec4f(normal.xzy * 0.5 + 0.5, 1.); }
    var base = vec3f(0.86);
    if u.look.z > 0.5 {
        let c = smooth_at(colors, v.uv);
        base = mix(base, pow(max(c.rgb, vec3f(0.)), vec3f(u.field.w / 2.)), c.a);
    }
    let sky = 0.5 + 0.5 * normal.y;
    var color = base * (light * 1.1 * u.light.y + 0.13 * sky * u.light.z);
    if u.look.x > 0.5 {
        let lines = abs(fract(v.uv * 64. + 0.5) - 0.5) / line_width;
        color = mix(vec3f(0.37, 0.51, 0.67), color, clamp(min(lines.x, lines.y), 0., 1.) * 0.85);
    }
    let far = length(v.world - u.eye.xyz);
    let haze = 1. - exp(-pow(far * u.light.w * 0.5, 2.));
    return vec4f(mix(finish(color), vec3f(0.27), haze), 1.);
}

// Points and the pieces of paths: a line with round ends between two places, as wide as
// it says in pixels, whatever the distance.
struct Mark {
    @builtin(position) clip: vec4f,
    @location(0) @interpolate(flat) ends: vec4f, // both ends in pixels
    @location(1) @interpolate(flat) color: vec4f,
    @location(2) @interpolate(flat) radius: f32,
}
fn place(p: vec3f) -> vec4f {
    if u.size.z > 0.5 { return vec4f(on_map(p.xy), 0.4, 1.); }
    // On the ground if there is some, or as high as the value says.
    let y = select(p.z * u.eye.w, ground(p.xy), u.size.w > 0.5) + 0.006;
    return project(vec3f(p.x * 2. - 1., y, p.y * 2. - 1.));
}
fn pixel(clip: vec4f) -> vec2f {
    return (clip.xy / clip.w * vec2f(0.5, -0.5) + 0.5) * u.size.xy;
}
@vertex
fn mark(
    @builtin(vertex_index) index: u32,
    @location(0) start: vec4f, // and the radius
    @location(1) end: vec4f,
    @location(2) color: vec4f,
) -> Mark {
    var out: Mark;
    let a = place(start.xyz);
    let b = place(end.xyz);
    let near = u.forward.w;
    if a.w <= near || b.w <= near {
        out.clip = vec4f(2., 2., 2., 1.);
        return out;
    }
    let p = pixel(a);
    let q = pixel(b);
    out.ends = vec4f(p, q);
    out.color = color;
    out.radius = start.w * u.size.y / 480.;
    var along = vec2f(1., 0.);
    if distance(p, q) > 0.01 { along = normalize(q - p); }
    let across = vec2f(-along.y, along.x);
    let far = (index & 1u) == 1u;
    let side = f32((index >> 1u) & 1u) * 2. - 1.;
    let reach = out.radius + 1.5;
    let corner = select(p - along * reach, q + along * reach, far) + across * side * reach;
    let at = select(a, b, far);
    let ndc = (corner / u.size.xy * 2. - 1.) * vec2f(1., -1.);
    // A little nearer than the ground it lies on.
    out.clip = vec4f(ndc * at.w, at.z - 0.004, at.w);
    return out;
}
@fragment
fn mark_color(v: Mark) -> @location(0) vec4f {
    let p = v.clip.xy - v.ends.xy;
    let line = v.ends.zw - v.ends.xy;
    let t = clamp(dot(p, line) / max(dot(line, line), 1e-6), 0., 1.);
    let edge = distance(p, line * t);
    let alpha = clamp(v.radius + 0.5 - edge, 0., 1.);
    if alpha <= 0. { discard; }
    // Dots have a dark rim, so that they show on light ground too.
    let rim = smoothstep(v.radius - 1.6, v.radius - 0.6, edge) * step(dot(line, line), 1e-4);
    return vec4f(mix(v.color.rgb, vec3f(0.04), rim), v.color.a * alpha);
}

// Objects: a stem and a body turned around it, in four bands of six sides. From far away
// they are drawn larger than they are, or a forest would be too small to see.
struct Object {
    @builtin(position) clip: vec4f,
    @location(0) world: vec3f,
    @location(1) normal: vec3f,
    @location(2) color: vec3f,
    @location(3) @interpolate(flat) base: vec3f,
}
/// Height and radius of a ring, for an object 1 high.
fn ring(shape: u32, i: u32) -> vec2f {
    var broad = array(vec2f(0., .05), vec2f(.3, .05), vec2f(.5, .33), vec2f(.82, .27), vec2f(1., 0.));
    var conifer = array(vec2f(0., .04), vec2f(.14, .04), vec2f(.15, .25), vec2f(.55, .13), vec2f(1., 0.));
    var bush = array(vec2f(0., .3), vec2f(.25, .55), vec2f(.6, .52), vec2f(.9, .28), vec2f(1., 0.));
    var rock = array(vec2f(-.1, .7), vec2f(.35, .72), vec2f(.75, .5), vec2f(.95, .25), vec2f(1., 0.));
    switch shape {
        case 0u: { return broad[i]; }
        case 1u: { return conifer[i]; }
        case 2u: { return bush[i]; }
        default: { return rock[i]; }
    }
}
@vertex
fn object(
    @builtin(vertex_index) index: u32,
    @builtin(instance_index) which: u32,
    @location(0) point: vec3f, // a place and a size
) -> Object {
    var out: Object;
    let shape = u32(u.object.x);
    let y = select(0., ground(point.xy), u.size.w > 0.5);
    let base = vec3f(point.x * 2. - 1., y, point.y * 2. - 1.);
    let far = dot(base - u.eye.xyz, u.forward.xyz);
    if far <= u.forward.w {
        out.clip = vec4f(2., 2., 2., 1.);
        return out;
    }
    // Pixels for a length of 1 there, and the least height in pixels.
    let scale = u.up.w * u.size.y * 0.5 / far;
    let least = select(4., 9., shape < 2u) * u.size.y / 480.;
    let height = max(u.object.y, least / scale) * point.z;
    // Differences that stay with each object.
    let chance = fract(sin(vec2f(f32(which) * 12.9898, f32(which) * 78.233)) * 43758.5453);

    let band = index / 36u;
    let side = (index / 6u) % 6u;
    // Two triangles: 0 1 2, 2 1 3, with the first bit around and the second up.
    var corners = array(0u, 1u, 2u, 2u, 1u, 3u);
    let corner = corners[index % 6u];
    let step = (side + (corner & 1u)) % 6u;
    let low = ring(shape, band);
    let high = ring(shape, band + 1u);
    let here = select(low, high, corner >= 2u);
    let angle = (f32(step) + chance.x * 6.) * 1.0471976;
    let around = vec2f(cos(angle), sin(angle));
    var radius = here.y * (0.85 + 0.3 * chance.y);
    // Rocks are not round.
    if shape == 3u { radius *= 0.75 + 0.5 * fract(f32(step) * 0.618 + chance.x); }
    let slope = low.y - high.y;
    out.normal = normalize(vec3f(around.x * (high.x - low.x), slope, around.y * (high.x - low.x)));
    out.world = base + vec3f(around.x * radius, here.x, around.y * radius) * height;
    out.base = base;
    let tint = 0.82 + 0.36 * chance.y;
    switch shape {
        case 0u: { out.color = vec3f(0.20, 0.36, 0.13) * tint + vec3f(0.06, 0., 0.) * chance.x; }
        case 1u: { out.color = vec3f(0.11, 0.27, 0.17) * tint; }
        case 2u: { out.color = vec3f(0.30, 0.41, 0.17) * tint; }
        default: { out.color = vec3f(0.47, 0.44, 0.41) * tint; }
    }
    if shape < 2u && band == 0u { out.color = vec3f(0.27, 0.19, 0.12); }
    // Darker below, where the body shades itself.
    out.color *= 0.6 + 0.5 * here.x;
    out.clip = project(out.world);
    return out;
}
/// A bridge of six boxes: the deck, a parapet on each side and three piers.
@vertex
fn bridge(
    @builtin(vertex_index) index: u32,
    @location(0) start: vec3f, // places and heights of the ends of the deck
    @location(1) end: vec3f,
    @location(2) side: vec3f, // the middle of its side
) -> Object {
    var out: Object;
    let a = vec3f(start.x * 2. - 1., start.z * u.eye.w, start.y * 2. - 1.);
    let b = vec3f(end.x * 2. - 1., end.z * u.eye.w, end.y * 2. - 1.);
    let middle = (a + b) * 0.5;
    let across = vec3f(side.x * 2. - 1., middle.y, side.y * 2. - 1.) - middle;
    let half = length(across);
    let box = index / 36u;
    let face = (index / 6u) % 6u;
    var corners = array(0u, 1u, 2u, 2u, 1u, 3u);
    let corner = corners[index % 6u];
    // The corner from -1 to 1: one axis is that of the face, the others go around it.
    let axis = face / 2u;
    var c = vec3f(0.);
    c[axis] = f32(face & 1u) * 2. - 1.;
    c[(axis + 1u) % 3u] = f32(corner & 1u) * 2. - 1.;
    c[(axis + 2u) % 3u] = f32(corner >> 1u) * 2. - 1.;

    // Along the bridge, up, and across, in halves of its width.
    let long = length(b - a);
    var at = c.x * 0.5 + 0.5;
    var low = -0.28;
    var high = 0.02;
    var wide = c.z;
    if box == 1u || box == 2u {
        low = 0.02;
        high = 0.16;
        wide = (f32(box) * 2. - 3.) * (0.94 + 0.06 * c.z);
    }
    var foot = 0.;
    if box > 2u {
        let where_ = f32(box - 2u) * 0.25;
        at = where_ + c.x * 0.14 * half / max(long, 1e-6);
        wide = c.z * 0.72;
        high = -0.2;
        let p = mix(start.xy, end.xy, where_);
        foot = ground(p) - mix(a.y, b.y, where_) - 0.1 * half;
    }
    var p = mix(a, b, at) + across * wide;
    if box > 2u && c.y < 0. {
        p.y += min(foot, high * half);
    } else {
        p.y += select(low, high, c.y > 0.) * half;
    }
    let forward = normalize(b - a);
    var frame = mat3x3f(forward, vec3f(0., 1., 0.), across / max(half, 1e-9));
    out.normal = frame[axis] * c[axis];
    out.world = p;
    out.base = vec3f(middle.x, middle.y, middle.z);
    out.color = vec3f(0.55, 0.51, 0.45);
    if box == 0u && axis == 1u && c.y > 0. { out.color = vec3f(0.50, 0.43, 0.33); }
    if box > 2u { out.color = vec3f(0.42, 0.40, 0.37); }
    // As much nearer as the water below it.
    out.clip = project_nearer(p, LIFT);
    return out;
}
/// A house: walls that go into the ground, and a roof with its ridge between both ends.
@vertex
fn house(
    @builtin(vertex_index) index: u32,
    @location(0) start: vec3f, // places and heights of the ends of the ridge, on the floor
    @location(1) end: vec3f,
    @location(2) side: vec3f, // the middle of the front
) -> Object {
    var out: Object;
    let a = vec3f(start.x * 2. - 1., start.z * u.eye.w, start.y * 2. - 1.);
    let b = vec3f(end.x * 2. - 1., end.z * u.eye.w, end.y * 2. - 1.);
    let middle = (a + b) * 0.5;
    let across = vec3f(side.x * 2. - 1., middle.y, side.y * 2. - 1.) - middle;
    let half = max(length(across), 1e-9);
    let chance = fract(sin(vec3f(dot(start.xy, vec2f(12.9898, 78.233)),
        dot(start.xy, vec2f(39.346, 11.135)), dot(end.xy, vec2f(73.156, 52.235)))) * 43758.547);
    // One floor or two.
    let walls = half * select(1.05, 1.7, chance.x > 0.7);
    let ridge = walls + half * (0.8 + 0.35 * chance.y);
    var corners = array(0u, 1u, 2u, 2u, 1u, 3u);
    // Along the ridge from -1 to 1, up, and across in halves of the depth.
    var p: vec3f;
    var normal: vec3f;
    let plaster = mix(vec3f(0.66, 0.60, 0.49), vec3f(0.50, 0.42, 0.33), chance.z);
    out.color = plaster;
    if index < 36u {
        let face = index / 6u;
        let corner = corners[index % 6u];
        let axis = face / 2u;
        var c = vec3f(0.);
        c[axis] = f32(face & 1u) * 2. - 1.;
        c[(axis + 1u) % 3u] = f32(corner & 1u) * 2. - 1.;
        c[(axis + 2u) % 3u] = f32(corner >> 1u) * 2. - 1.;
        normal = vec3f(0.);
        normal[axis] = c[axis];
        p = vec3f(c.x, select(-0.8 * half, walls, c.y > 0.), c.z);
        if c.y < 0. { out.color *= 0.75; }
    } else if index < 48u {
        // The roof reaches over the walls.
        let slope = f32((index - 36u) / 6u) * 2. - 1.;
        let corner = corners[index % 6u];
        let low = f32(corner >> 1u);
        let fall = (ridge - walls) * 1.18;
        p = vec3f((f32(corner & 1u) * 2. - 1.) * 1.07, ridge - low * fall, slope * low * 1.18);
        normal = normalize(vec3f(0., half, slope * (ridge - walls)));
        out.color = mix(vec3f(0.34, 0.17, 0.12), vec3f(0.27, 0.23, 0.20), smoothstep(0.35, 0.65, chance.y))
            * (0.85 + 0.3 * chance.x);
    } else {
        let gable = f32((index - 48u) / 3u) * 2. - 1.;
        let corner = index % 3u;
        p = vec3f(gable, select(walls, ridge, corner == 2u), select(f32(corner) * 2. - 1., 0., corner == 2u));
        normal = vec3f(gable, 0., 0.);
    }
    let along = (b - a) * 0.5;
    out.world = middle + along * p.x + vec3f(0., p.y, 0.) + across * p.z;
    out.normal = normalize(normalize(along) * normal.x + vec3f(0., normal.y, 0.) + across / half * normal.z);
    out.base = middle;
    out.clip = project(out.world);
    return out;
}
@fragment
fn object_color(v: Object) -> @location(0) vec4f {
    let normal = normalize(v.normal);
    if u.look.y > 0.5 { return vec4f(normal.xzy * 0.5 + 0.5, 1.); }
    let light = max(dot(normal, u.sun.xyz) * 0.75 + 0.25, 0.) * sunlight(v.base + vec3f(0., 0.004, 0.));
    let color = v.color * (light * 1.3 * u.light.y + 0.3 * (0.6 + 0.4 * normal.y) * u.light.z);
    let far = length(v.world - u.eye.xyz);
    let haze = 1. - exp(-pow(far * u.light.w * 0.5, 2.));
    return vec4f(mix(finish(color), vec3f(0.27), haze), 1.);
}
