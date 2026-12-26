// Every step of drawing a frame is one rectangle with a kind. Colours are Y, U, V as they are in a video, from 0 to 1.
struct In {
    @builtin(vertex_index) i: u32,
    @location(0) bb: vec4f,
    @location(1) color: vec4f,
    @location(2) a: vec4f,
    @location(3) b: vec4f,
    @location(4) c: vec4f,
    @location(5) d: vec4f,
    @location(6) e: vec4f,
    @location(7) kind: vec4f,
};
struct Mid {
    @builtin(position) at: vec4f,
    @location(0) @interpolate(flat) color: vec4f,
    @location(1) @interpolate(flat) a: vec4f,
    @location(2) @interpolate(flat) b: vec4f,
    @location(3) @interpolate(flat) c: vec4f,
    @location(4) @interpolate(flat) d: vec4f,
    @location(5) @interpolate(flat) e: vec4f,
    @location(6) @interpolate(flat) kind: vec4f,
};
@group(0) @binding(0) var t0: texture_2d<f32>;
@group(0) @binding(1) var t1: texture_2d<f32>;
@group(0) @binding(2) var t2: texture_2d<f32>;
@group(0) @binding(3) var t3: texture_2d<f32>;
@group(0) @binding(4) var smooth_: sampler;

const BLACK = vec3f(16.0, 128.0, 128.0) / 255.0;

@vertex
fn vs(v: In) -> Mid {
    let k = vec2f(f32(v.i & 1u), f32(v.i >> 1u));
    let p = (v.bb.xy + v.bb.zw * k) / v.kind.yz;
    var o: Mid;
    o.at = vec4f(p.x * 2.0 - 1.0, 1.0 - p.y * 2.0, 0.0, 1.0);
    o.color = v.color; o.a = v.a; o.b = v.b; o.c = v.c; o.d = v.d; o.e = v.e; o.kind = v.kind;
    if u32(v.kind.x) == 13u {
        // Dark pictures need a pen that glows, light ones a pen that lets the letters stay dark.
        var sum = 0.0;
        for (var j = 0; j < 16; j++) {
            for (var i = 0; i < 32; i++) {
                sum += textureLoad(t0, vec2i(v.bb.xy + v.bb.zw * vec2f(f32(i) + 0.5, f32(j) + 0.5) / vec2f(32.0, 16.0)), 0).x;
            }
        }
        o.b.z = select(0.0, 0.32, sum / 512.0 < 90.0 / 255.0);
    }
    return o;
}

fn cover(e: f32) -> f32 { return clamp(0.5 - e, 0.0, 1.0); }
fn rounded(p: vec2f, r: vec4f, radius: f32) -> f32 {
    let h = r.zw / 2.0;
    let rad = min(radius, min(h.x, h.y));
    let q = abs(p - r.xy - h) - h + rad;
    return length(max(q, vec2f(0.0))) + min(max(q.x, q.y), 0.0) - rad;
}
fn capsule(p: vec2f, a: vec2f, b: vec2f, r: f32) -> f32 {
    let e = b - a;
    let w = p - a;
    return length(w - e * clamp(dot(w, e) / max(dot(e, e), 1e-9), 0.0, 1.0)) - r;
}
// One side of a polygon: x keeps the squared distance, y the sign.
fn side(s: vec2f, p: vec2f, i: vec2f, j: vec2f) -> vec2f {
    let e = j - i;
    let w = p - i;
    let q = w - e * clamp(dot(w, e) / dot(e, e), 0.0, 1.0);
    let c = vec3<bool>((p.y >= i.y), (p.y < j.y), (e.x * w.y > e.y * w.x));
    return vec2f(min(s.x, dot(q, q)), select(s.y, -s.y, all(c) || !any(c)));
}
fn arrow(p: vec2f) -> f32 {
    var v = array<vec2f, 7>(vec2f(0.0, 0.0), vec2f(0.0, 0.80), vec2f(0.185, 0.635), vec2f(0.31, 0.925), vec2f(0.435, 0.87), vec2f(0.31, 0.59), vec2f(0.555, 0.565));
    var s = vec2f(1e9, 1.0);
    for (var i = 0; i < 7; i++) { s = side(s, p, v[i], v[(i + 6) % 7]); }
    return s.y * sqrt(s.x);
}
fn pointer(shape: i32, p: vec2f) -> f32 {
    if shape == 1 {
        let q = vec2f(-abs(p.x), abs(p.y));
        return min(capsule(p, vec2f(0.0, -0.36), vec2f(0.0, 0.36), 0.018), capsule(q, vec2f(-0.09, 0.42), vec2f(0.0, 0.37), 0.018));
    }
    if shape == 2 {
        var d = capsule(p, vec2f(0.0, 0.07), vec2f(0.0, 0.55), 0.068);
        d = min(d, capsule(p, vec2f(0.145, 0.33), vec2f(0.145, 0.55), 0.068));
        d = min(d, capsule(p, vec2f(0.285, 0.36), vec2f(0.285, 0.55), 0.068));
        d = min(d, capsule(p, vec2f(0.42, 0.41), vec2f(0.42, 0.55), 0.068));
        d = min(d, capsule(p, vec2f(-0.17, 0.47), vec2f(0.02, 0.70), 0.066));
        return min(d, rounded(p, vec4f(-0.07, 0.48, 0.558, 0.42), 0.16));
    }
    return arrow(p);
}

fn kernel(v: f32, sharp: bool) -> f32 {
    let x = abs(v);
    if !sharp { return max(1.0 - x, 0.0); }
    if x < 1.0 { return (1.5 * x - 2.5) * x * x + 1.0; }
    if x < 2.0 { return ((-0.5 * x + 2.5) * x - 4.0) * x + 2.0; }
    return 0.0;
}
fn plane(t: texture_2d<f32>, at: vec2f, pace: vec2f, sharp: bool) -> f32 {
    return resample(t, at, pace, sharp).x;
}
// The value at `at`, counted in samples, where neighbouring results are `step` samples apart.
fn resample(t: texture_2d<f32>, at: vec2f, pace: vec2f, sharp: bool) -> vec4f {
    let size = vec2i(textureDimensions(t));
    let whole = round(at);
    if all(abs(pace - 1.0) < vec2f(1e-4)) && all(abs(at - whole) < vec2f(2e-3)) {
        return textureLoad(t, clamp(vec2i(whole), vec2i(0), size - 1), 0);
    }
    let r = max(pace, vec2f(1.0));
    if max(r.x, r.y) < 1.001 {
        let px = 1.0 / vec2f(size);
        if !sharp { return textureSampleLevel(t, smooth_, (at + 0.5) * px, 0.0); }
        // Sixteen samples in nine reads.
        let i = floor(at);
        let f = at - i;
        let w0 = f * (-0.5 + f * (1.0 - 0.5 * f));
        let w1 = 1.0 + f * f * (-2.5 + 1.5 * f);
        let w2 = f * (0.5 + f * (2.0 - 1.5 * f));
        let w3 = f * f * (-0.5 + 0.5 * f);
        let w12 = w1 + w2;
        let p0 = (i - 0.5) * px;
        let p1 = (i + 0.5 + w2 / w12) * px;
        let p2 = (i + 2.5) * px;
        var s = textureSampleLevel(t, smooth_, vec2f(p0.x, p0.y), 0.0) * w0.x * w0.y;
        s += textureSampleLevel(t, smooth_, vec2f(p1.x, p0.y), 0.0) * w12.x * w0.y;
        s += textureSampleLevel(t, smooth_, vec2f(p2.x, p0.y), 0.0) * w3.x * w0.y;
        s += textureSampleLevel(t, smooth_, vec2f(p0.x, p1.y), 0.0) * w0.x * w12.y;
        s += textureSampleLevel(t, smooth_, vec2f(p1.x, p1.y), 0.0) * w12.x * w12.y;
        s += textureSampleLevel(t, smooth_, vec2f(p2.x, p1.y), 0.0) * w3.x * w12.y;
        s += textureSampleLevel(t, smooth_, vec2f(p0.x, p2.y), 0.0) * w0.x * w3.y;
        s += textureSampleLevel(t, smooth_, vec2f(p1.x, p2.y), 0.0) * w12.x * w3.y;
        s += textureSampleLevel(t, smooth_, vec2f(p2.x, p2.y), 0.0) * w3.x * w3.y;
        return clamp(s, vec4f(0.0), vec4f(1.0));
    }
    let reach = r * select(1.0, 2.0, sharp);
    let n = min(vec2i(ceil(reach * 2.0)), vec2i(32));
    let low = vec2i(floor(at - vec2f(n) / 2.0)) + 1;
    var wx: array<f32, 32>;
    var tx = 0.0;
    for (var i = 0; i < n.x; i++) { wx[i] = kernel((f32(low.x + i) - at.x) / r.x, sharp); tx += wx[i]; }
    var s = vec4f(0.0);
    var ty = 0.0;
    for (var j = 0; j < n.y; j++) {
        let wy = kernel((f32(low.y + j) - at.y) / r.y, sharp);
        if wy == 0.0 { continue; }
        ty += wy;
        var line = vec4f(0.0);
        for (var i = 0; i < n.x; i++) { line += textureLoad(t, clamp(low + vec2i(i, j), vec2i(0), size - 1), 0) * wx[i]; }
        s += line * wy;
    }
    return clamp(s / (tx * ty), vec4f(0.0), vec4f(1.0));
}
fn corner(p: vec2f, r: vec4f, rad: f32) -> f32 {
    let straight = (p >= r.xy + rad) & (p <= r.xy + r.zw - rad);
    if rad < 0.5 || any(straight) { return 1.0; }
    return clamp(rad + 0.5 - distance(p, clamp(p, r.xy + rad, r.xy + r.zw - rad)), 0.0, 1.0);
}

// A decoded picture: a = the part of it, b = where it goes, c = radius, sharp, opacity, flipped,
// d = light, contrast, colour, warmth, e = wall U, wall V, reach, what decides who stays (1 mask, 2 colour).
fn picture(v: Mid, p: vec2f) -> vec4f {
    let pace = v.a.zw / v.b.zw;
    let sharp = v.c.y > 0.5;
    var s = (p - v.b.xy) * pace + v.a.xy;
    let size = vec2f(textureDimensions(t0));
    if v.c.w > 0.5 { s.x = size.x - s.x; }
    let chroma = s / 2.0 - 0.5;
    var o = vec3f(plane(t0, s - 0.5, pace, sharp), plane(t1, chroma, pace / 2.0, sharp), plane(t2, chroma, pace / 2.0, sharp));
    let strong = 1.0 + v.d.z;
    let tint = vec2f(-14.0, 12.0) * v.d.w / 255.0;
    if any(v.d != vec4f(0.0)) {
        var x = pow(clamp((o.x * 255.0 - 16.0) / 219.0, 0.0, 1.0), exp2(-v.d.x));
        if v.d.y >= 0.0 { x += (x * x * (3.0 - 2.0 * x) - x) * v.d.y * 1.4; } else { x = 0.5 + (x - 0.5) * (1.0 + 0.7 * v.d.y); }
        o.x = (16.0 + 219.0 * clamp(x, 0.0, 1.0)) / 255.0;
        o = vec3f(o.x, clamp((o.yz - BLACK.y) * strong + BLACK.y + tint, vec2f(16.0 / 255.0), vec2f(240.0 / 255.0)));
    }
    var a = v.c.z * corner(p, v.b, v.c.x);
    if v.e.w > 1.5 {
        let wall = max(length(v.e.xy), 8.0 / 255.0);
        let dir = v.e.xy / wall;
        let low = wall * (1.0 - v.e.z) * 0.55;
        let to = wall * (1.0 - v.e.z * 0.6);
        // Camera noise is judged over a small square, or it would shine through as specks.
        var c = vec2f(0.0);
        let px = 1.0 / vec2f(textureDimensions(t1));
        for (var j = -1; j <= 1; j++) {
            for (var i = -1; i <= 1; i++) {
                let q = (chroma + 0.5 + vec2f(f32(i), f32(j))) * px;
                c += vec2f(textureSampleLevel(t1, smooth_, q, 0.0).x, textureSampleLevel(t2, smooth_, q, 0.0).x);
            }
        }
        c = (c / 9.0 - BLACK.yz) * strong + tint;
        let along = dot(c, dir);
        let across = abs(c.x * dir.y - c.y * dir.x);
        let keep = 1.0 - (along - across * 1.2 - low) / max(to - low, 1.0 / 255.0);
        a *= clamp((keep - 0.12) / 0.76, 0.0, 1.0);
        o = vec3f(o.x, o.yz - dir * max(along, 0.0) * 0.8);
    } else if v.e.w > 0.5 {
        a *= textureSampleLevel(t3, smooth_, s / size, 0.0).x;
    }
    return vec4f(o * a, a);
}

@fragment
fn fs(v: Mid) -> @location(0) vec4f {
    let p = v.at.xy;
    let col = v.color.xyz;
    var a = 0.0;
    switch u32(v.kind.x) {
        case 0u: { a = v.a.x; }
        case 1u: { a = cover(rounded(p, v.a, v.b.x)) * v.b.y; }
        case 2u: {
            let k = clamp(1.0 - (rounded(p, v.a, v.b.x) + v.b.y) / v.b.z, 0.0, 1.0);
            a = k * k * v.b.w;
        }
        case 3u: {
            let e = distance(p, v.a.xy) - v.a.z;
            a = max(clamp(0.5 + v.a.w / 2.0 - abs(e + v.a.w / 2.0), 0.0, 1.0), cover(e) * 0.45 * v.b.y) * v.b.x;
        }
        case 4u: { a = clamp((distance(p, v.a.xy) / v.a.z - 1.0) / 0.25, 0.0, 1.0) * v.a.w; }
        // Arrow or line: a = from, to, b = tip, direction, c = width, head, is an arrow, strength, d.x = halo.
        case 5u: {
            var e = capsule(p, v.a.xy, v.a.zw, v.c.x / 2.0);
            if v.c.z > 0.5 {
                let q = v.b.xy;
                let u = v.b.zw * v.c.y;
                let n = vec2f(-u.y, u.x) * 0.52;
                var s = vec2f(1e18, 1.0);
                s = side(s, p, q, q - u - n);
                s = side(s, p, q - u + n, q);
                s = side(s, p, q - u - n, q - u + n);
                e = min(e, s.y * sqrt(s.x) - v.c.x * 0.12);
            }
            let k = clamp(1.0 - e / (v.c.x * 0.9 + 1.5), 0.0, 1.0);
            a = select(cover(e), k * k * 0.32, v.d.x > 0.5) * v.c.w;
        }
        // Box or oval: a = place, b = width, grown, strength, is a box, c.x = 0 line, 1 halo, 2 filling.
        case 6u: {
            let h = max(v.a.zw / 2.0, vec2f(1.0));
            let q = p - v.a.xy - v.a.zw / 2.0;
            var d = 0.0;
            if v.b.w > 0.5 { d = rounded(p, v.a, v.b.x * 1.6); } else {
                let k0 = length(q / h);
                let k1 = length(q / (h * h));
                d = select(k0 * (k0 - 1.0) / k1, -min(h.x, h.y), k1 < 1e-6);
            }
            let e = abs(d) - v.b.x / 2.0;
            let turn = atan2(q.y / h.y, q.x / h.x) / 6.283185307 + 0.625;
            let shown = select(0.0, v.b.z, v.b.y >= 1.0 || fract(turn) <= v.b.y);
            let k = clamp(1.0 - e / (v.b.x * 0.9 + 1.5), 0.0, 1.0);
            if v.c.x > 1.5 { a = cover(d) * 0.28 * v.b.z * v.b.y; }
            else if v.c.x > 0.5 { a = k * k * 0.32 * shown; }
            else { a = cover(e) * shown; }
        }
        // Pointer: a = place, height, shape, b = 0 shadow, 1 edge, 2 body, then rim and strength.
        case 8u: {
            let q = (p - v.a.xy) / v.a.z;
            let shape = i32(v.a.w);
            if v.b.x < 0.5 {
                let k = clamp(1.0 - (pointer(shape, q - vec2f(0.0, 0.045)) - v.b.y) / 0.11, 0.0, 1.0);
                a = k * k * 0.35 * v.b.z;
            } else { a = cover((pointer(shape, q) - v.b.y) * v.a.z) * v.b.z; }
        }
        // Text and small pictures: a = place, scale, opacity.
        case 9u: {
            let size = vec2i(textureDimensions(t0));
            let q = p - v.a.xy;
            if v.a.z == 1.0 {
                let c = textureLoad(t0, clamp(vec2i(q), vec2i(0), size - 1), 0);
                return vec4f(c.xyz, 1.0) * c.w * v.a.w;
            }
            let at = clamp(q / v.a.z - 0.5, vec2f(0.0), vec2f(size - 1));
            let i = vec2i(at);
            let f = fract(at);
            var s = vec4f(0.0);
            for (var n = 0; n < 4; n++) {
                let o = vec2i(n & 1, n >> 1);
                let c = textureLoad(t0, min(i + o, size - 1), 0);
                let w = select(1.0 - f, f, o == vec2i(1));
                s += vec4f(c.xyz, 1.0) * c.w * w.x * w.y;
            }
            return s * v.a.w;
        }
        case 10u: { return picture(v, p); }
        // Another canvas: a = the part of it, b = where it goes, c = opacity, edge and softness of a wipe.
        case 11u: {
            let pace = v.a.zw / v.b.zw;
            let c = resample(t0, (p - v.b.xy) * pace + v.a.xy - 0.5, pace, false);
            a = v.c.x;
            if v.c.z > 0.0 { a *= clamp((v.c.y - floor(p.x)) / v.c.z + 0.5, 0.0, 1.0); }
            return vec4f(c.xyz, 1.0) * a;
        }
        // A leaning canvas: a, b, c = the way back to it, d = the part that leans, e.x = soft edge.
        case 12u: {
            let q = vec3f(p, 1.0);
            let s = vec2f(dot(v.a.xyz, q), dot(v.b.xyz, q)) / dot(v.c.xyz, q);
            let g = max(v.d.xy - s, s - v.d.xy - v.d.zw);
            a = clamp(1.0 - max(g.x, g.y) / v.e.x, 0.0, 1.0);
            return vec4f(textureSampleLevel(t0, smooth_, s / vec2f(textureDimensions(t0)), 0.0).xyz, 1.0) * a;
        }
        // Ink that multiplies: a = place, b = radius, strength, glow.
        case 13u: {
            let under = textureLoad(t0, vec2i(p), 0).xyz;
            let k = cover(rounded(p, v.a, v.b.x)) * 0.85 * v.b.y;
            let l = max(under.x * 255.0 - 16.0, 0.0) / 219.0;
            let to = BLACK.x + (col.x - BLACK.x) * (v.b.z + (1.0 - v.b.z) * l);
            return vec4f(under.x + (to - under.x) * k, under.yz + (col.yz - under.yz) * k * (0.45 + 0.55 * max(l, v.b.z)), 1.0);
        }
        // Coarse cells of an area, a = its corners, b.x = the size of a cell.
        case 14u: {
            let c0 = vec2i(v.a.xy + floor(p) * v.b.x);
            let c1 = min(c0 + vec2i(i32(v.b.x)), vec2i(v.a.zw));
            var s = vec3f(0.0);
            for (var y = c0.y; y < c1.y; y++) { for (var x = c0.x; x < c1.x; x++) { s += textureLoad(t0, vec2i(x, y), 0).xyz; } }
            return vec4f(s / f32(max((c1.x - c0.x) * (c1.y - c0.y), 1)), 1.0);
        }
        // ... and a smooth picture made from nothing but those cells.
        case 15u: { return vec4f(textureSampleLevel(t0, smooth_, (p - v.a.xy) / v.b.x / vec2f(textureDimensions(t0)), 0.0).xyz, 1.0); }
        // Drifting patches: a, b, c = colours, d = where the patches are.
        case 16u: {
            let q = p / v.kind.yz;
            let k1 = exp(-dot(q - v.d.xy, q - v.d.xy) / 0.25);
            let k2 = exp(-dot(q - v.d.zw, q - v.d.zw) / 0.1225) * 0.55;
            return vec4f(mix(mix(v.a.xyz, v.b.xyz, k1), v.c.xyz, k2) - 0.5 / 255.0, 1.0);
        }
        // The finished picture as video: Y on top, U and V side by side below.
        case 17u: {
            let size = vec2f(textureDimensions(t0));
            if p.y < size.y { return vec4f(textureLoad(t0, vec2i(p), 0).x); }
            let q = vec2f(p.x, p.y - size.y) * 2.0;
            if p.x < size.x / 2.0 { return vec4f(textureSampleLevel(t0, smooth_, q / size, 0.0).y); }
            return vec4f(textureSampleLevel(t0, smooth_, (q - vec2f(size.x, 0.0)) / size, 0.0).z);
        }
        default: {}
    }
    a = clamp(a, 0.0, 1.0);
    return vec4f(col * a, a);
}
