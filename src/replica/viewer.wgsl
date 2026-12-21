struct Scene {
    eye: vec4f,      // position, height scale
    right: vec4f,    // axis, horizontal zoom
    up: vec4f,       // axis, vertical zoom
    forward: vec4f,  // axis, near plane
    sun: vec4f,      // direction towards it, whether it casts shadows
    field: vec4f,    // samples per side, mesh vertices per side, normal strength, gamma
    look: vec4f,     // wireframe, normals, coloured, tone mapping
}
@group(0) @binding(0) var<uniform> u: Scene;
@group(0) @binding(1) var heights: texture_2d<f32>;
@group(0) @binding(2) var depths: texture_2d<f32>;
@group(0) @binding(3) var colors: texture_2d<f32>;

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
fn ground(uv: vec2f) -> f32 { return sample_at(heights, uv).x * u.eye.w; }

fn project(world: vec3f) -> vec4f {
    let d = world - u.eye.xyz;
    let w = dot(d, u.forward.xyz);
    let near = u.forward.w;
    return vec4f(dot(d, u.right.xyz) * u.right.w, dot(d, u.up.xyz) * u.up.w, (w - near) * 1.001, w);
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
    var c = max(color, vec3f(0.));
    if u.look.w > 0.5 { c = c * (2.51 * c + 0.03) / (c * (2.43 * c + 0.59) + 0.14); }
    return c;
}

@fragment
fn fragment(v: Varying) -> @location(0) vec4f {
    if v.kind == BACKDROP {
        // Measured from the reference: quick at the top, then slow.
        let g = mix(0.18, 0.345, pow(v.uv.y, 0.55));
        return vec4f(vec3f(g), 1.);
    }
    let texel = 1. / (u.field.x - 1.);
    let slope = vec2f(
        ground(v.uv + vec2f(texel, 0.)) - ground(v.uv - vec2f(texel, 0.)),
        ground(v.uv + vec2f(0., texel)) - ground(v.uv - vec2f(0., texel)),
    ) / (4. * texel) * u.field.z;
    let normal = normalize(vec3f(-slope.x, 1., -slope.y));
    if v.kind == PLANE {
        let lines = abs(fract(v.world.xz * 4. + 0.5) - 0.5) / fwidth(v.world.xz * 4.);
        let line = 1. - clamp(min(lines.x, lines.y), 0., 1.);
        let fade = 1. - smoothstep(1.2, 3., length(v.world.xz));
        let inside = all(abs(v.world.xz) < vec2f(1.));
        let light = select(sunlight(v.world), 1., inside);
        return vec4f(mix(vec3f(0.05), vec3f(0.55), line * light), fade * (0.25 + 0.5 * (1. - light) + 0.35 * line));
    }
    if v.kind == WALL { return vec4f(vec3f(0.115), 1.); }
    let light = max(dot(normal, u.sun.xyz), 0.) * sunlight(v.world + vec3f(0., 0.002, 0.));
    if v.kind == WATER {
        let depth = sample_at(depths, v.uv).x;
        if depth < 0.0008 { discard; }
        let deep = clamp(depth * 6., 0., 1.);
        let view = normalize(u.eye.xyz - v.world);
        let glint = pow(max(dot(normalize(view + u.sun.xyz), vec3f(0., 1., 0.)), 0.), 120.);
        let body = mix(vec3f(0.36, 0.62, 0.70), vec3f(0.05, 0.22, 0.36), deep);
        return vec4f(finish(body + glint * 0.5), mix(0.55, 0.94, deep));
    }
    if u.look.y > 0.5 { return vec4f(normal.xzy * 0.5 + 0.5, 1.); }
    var base = vec3f(0.86);
    if u.look.z > 0.5 { base = pow(sample_at(colors, v.uv).rgb, vec3f(u.field.w / 2.)); }
    let sky = 0.5 + 0.5 * normal.y;
    var color = base * (light * 1.1 + 0.13 * sky);
    if u.look.x > 0.5 {
        let cells = v.uv * 64.;
        let lines = abs(fract(cells + 0.5) - 0.5) / fwidth(cells);
        color = mix(vec3f(0.37, 0.51, 0.67), color, clamp(min(lines.x, lines.y), 0., 1.) * 0.85);
    }
    return vec4f(finish(color), 1.);
}
