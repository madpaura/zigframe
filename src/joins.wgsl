// The pictures between two clips; the same formulas as in joins.rs, where they are explained.
// t0 = the old clip, t1 = the new one. a = effect, how far along, size of a pixel, open shutter, b = direction, half the
// size, c = how many moments, d and e = colours of light.
const PI = 3.14159265;
var<private> dir: vec2f;
var<private> hs: vec2f;
var<private> px: f32;
var<private> glow0: vec3f;
var<private> glow1: vec3f;

fn seen_at(s: vec2f) -> vec2f {
    let size = vec2f(textureDimensions(t0));
    return (vec2f(s.x * dir.x - s.y * dir.y, s.x * dir.y + s.y * dir.x) * size.y + size / 2.0) / size;
}
fn old(s: vec2f) -> vec3f { return textureSampleLevel(t0, smooth_, seen_at(s), 0.0).xyz; }
fn new_(s: vec2f) -> vec3f { return textureSampleLevel(t1, smooth_, seen_at(s), 0.0).xyz; }
fn either(n: bool, s: vec2f) -> vec3f { if n { return new_(s); } return old(s); }
fn dim(c: vec3f, l: f32) -> vec3f { return mix(BLACK, c, l); }
fn unit(x: f32) -> f32 { return clamp(x, 0.0, 1.0); }
fn soft(x: f32) -> f32 { return x * x * (3.0 - 2.0 * x); }
fn ramp(a: f32, b: f32, x: f32) -> f32 { return soft(unit((x - a) / (b - a))); }
fn hard(k: f32) -> f32 {
    if k < 0.5 { return 8.0 * k * k * k * k; }
    let j = 1.0 - k;
    return 1.0 - 8.0 * j * j * j * j;
}
fn blur_size(k: f32) -> f32 { return 0.07 * sin(PI * k); }
fn hash(x: i32, y: i32) -> f32 {
    var h = u32(x) * 374761393u + u32(y) * 668265263u;
    h = (h ^ (h >> 13u)) * 1274126177u;
    h ^= h >> 16u;
    return f32(h & 0xffffffu) / 16777216.0;
}
fn cloud(p: vec2f) -> f32 {
    let i = vec2i(floor(p));
    let f = p - floor(p);
    let s = f * f * (3.0 - 2.0 * f);
    return mix(mix(hash(i.x, i.y), hash(i.x + 1, i.y), s.x), mix(hash(i.x, i.y + 1), hash(i.x + 1, i.y + 1), s.x), s.y);
}
fn patches(p: vec2f) -> f32 {
    let n = cloud(p * 3.0 + vec2f(7.0, 3.0)) * 0.55 + cloud(p * 7.0 + vec2f(1.0, 9.0)) * 0.3 + cloud(p * 17.0) * 0.15;
    return unit((n - 0.18) / 0.64);
}
fn fold(x: f32, h: f32) -> f32 {
    let y = x + h;
    let m = y - floor(y / (4.0 * h)) * 4.0 * h;
    return select(m - h, 3.0 * h - m, m > 2.0 * h);
}
fn mirror(s: vec2f) -> vec2f { return vec2f(fold(s.x, hs.x), fold(s.y, hs.y)); }
fn turned(q: vec2f, a: f32) -> vec2f { return vec2f(q.x * cos(a) - q.y * sin(a), q.x * sin(a) + q.y * cos(a)); }
fn edge(d: f32) -> f32 { return unit(d / px + 0.5); }
fn inside(s: vec2f) -> f32 { return edge(min(hs.x - abs(s.x), hs.y - abs(s.y))); }
// The place on a turning body, how much light it gets, and whether it is seen.
fn face(q: vec2f, angle: f32, off: f32, away: f32) -> vec4f {
    let eye = 2.2;
    let nx = sin(angle);
    let nz = -cos(angle);
    let r = q.x * nx + eye * nz;
    if !(nz < -1e-3 && r < 0.0) { return vec4f(0.0); }
    let t = (off + (eye + off + away) * nz) / r;
    if t <= 0.0 { return vec4f(0.0); }
    return vec4f(-q.x * t * nz + (eye * t - eye - off - away) * nx, q.y * t, -nz, 1.0);
}
const LEAN = -0.28;
const ROLL = 0.11;
fn from_page(x: f32, y: f32) -> vec2f { return turned(vec2f(x, y), LEAN); }
fn paper(s: vec2f, l: f32) -> vec3f { return dim(mix(old(s), vec3f(0.86, BLACK.yz), 0.82), l); }
fn bare(q: vec2f, far: f32) -> vec3f { return dim(new_(q), 1.0 - 0.5 * exp(-max(far, 0.0) / 0.12)); }

fn turn(how: u32, k: f32, q: vec2f) -> vec3f {
    let e = soft(k);
    let up = sin(PI * k);
    let hx = hs.x;
    let hy = hs.y;
    switch how {
        case BLACK_: {
            if k < 0.5 { return dim(old(q), 1.0 - soft(2.0 * k)); }
            return dim(new_(q), soft(2.0 * k - 1.0));
        }
        case BLUR_: {
            let r = blur_size(k);
            var x = vec3f(0.0);
            var y = vec3f(0.0);
            for (var i = 0; i < 24; i++) {
                let t = f32(i) * 2.399963;
                let s = q + r * sqrt((f32(i) + 0.5) / 24.0) * vec2f(cos(t), sin(t));
                x += old(s) / 24.0;
                y += new_(s) / 24.0;
            }
            return mix(x, y, unit(k * 2.0 - 0.5));
        }
        case INK_: { return mix(old(q), new_(q), ramp(0.0, 1.0, (e * 1.2 - patches(q)) / 0.2)); }
        case BURN_: {
            let d = e * 1.5 - 0.25 - patches(q);
            var c = new_(q);
            if d < 0.0 { c = dim(old(q), unit(1.0 - ramp(-0.16, -0.03, d) * 0.85)); }
            let heat = exp(-(d / 0.045) * (d / 0.045)) * ramp(0.0, 0.08, k) * ramp(1.0, 0.92, k);
            return mix(mix(c, glow0, unit(heat * 1.3)), glow1, unit(heat * 2.0 - 1.1));
        }
        case LEAK_: {
            let c = mix(old(q), new_(q), ramp(0.3, 0.7, k));
            let d1 = q - vec2f(mix(-hx * 1.3, hx * 0.9, k), -0.25);
            let d2 = q - vec2f(mix(hx * 1.2, -hx * 0.3, k), 0.4);
            let g = up * (exp(-dot(d1, d1) / 0.36) * 0.95 + exp(-dot(d2, d2) / 0.2025) * 0.65);
            return mix(mix(c, glow0, unit(g * 0.95)), glow1, unit(g * 1.5 - 0.5));
        }
        case SLIDE_: {
            let s = 2.0 * hx * e;
            return mix(old(vec2f(q.x - s, q.y)), new_(vec2f(q.x + 2.0 * hx - s, q.y)), edge(s - hx - q.x));
        }
        case COVER_: {
            let d = q.x + hx - 2.0 * hx * e;
            let shade = 1.0 - 0.3 * e - 0.45 * exp(-max(d, 0.0) / 0.09) * unit(k * 12.0);
            return mix(dim(old(vec2f(q.x - 0.3 * hx * e, q.y)), shade), new_(vec2f(q.x + 2.0 * hx * (1.0 - e), q.y)), edge(-d));
        }
        case REVEAL_: {
            let d = q.x + hx - 2.0 * hx * e;
            let shade = 0.7 + 0.3 * e - 0.45 * exp(-max(-d, 0.0) / 0.09) * unit((1.0 - k) * 12.0);
            return mix(dim(new_(q), shade), old(vec2f(q.x - 2.0 * hx * e, q.y)), edge(d));
        }
        case WHIP_: {
            let x = q.x + hx - 6.0 * hx * hard(k);
            let n = clamp(floor(x / (2.0 * hx)), -3.0, 0.0);
            let s = x - n * 2.0 * hx - hx;
            return either(n < -1.5, vec2f(select(s, -s, n == -1.0 || n == -2.0), q.y));
        }
        case DROP_: {
            let t = k * 2.75;
            var y = (t - 2.625) * (t - 2.625) + 0.984375;
            if t < 1.0 { y = t * t; } else if t < 2.0 { y = (t - 1.5) * (t - 1.5) + 0.75; } else if t < 2.5 { y = (t - 2.25) * (t - 2.25) + 0.9375; }
            let high = 2.0 * hx * (1.0 - y);
            return mix(dim(old(q), 1.0 - 0.5 * unit(k * 3.0)), new_(vec2f(q.x + high, q.y)), edge(hx - high - q.x));
        }
        case SLICES_: {
            let n = clamp(floor((q.y + hy) / (2.0 * hy) * 6.0), 0.0, 5.0);
            let t = soft(unit(k * 1.35 - n * 0.07));
            let s = vec2f(q.x - select(-2.0, 2.0, i32(n) % 2 == 0) * hx * t, q.y);
            return mix(dim(new_(q), 0.6 + 0.4 * e), old(s), edge(hx - abs(s.x)));
        }
        case ZOOM_: { return mix(old(q / (1.0 + 1.6 * k * k)), new_(q / (1.0 + 0.8 * (1.0 - k) * (1.0 - k))), ramp(0.3, 0.7, k)); }
        case PULL_: { return mix(old(mirror(q * (1.0 + 1.6 * k * k))), new_(mirror(q / (1.0 + 1.6 * (1.0 - k) * (1.0 - k)))), ramp(0.35, 0.65, k)); }
        case SPIN_: {
            let z = 1.0 + 0.5 * up;
            let j = 1.0 - k;
            return mix(old(mirror(turned(q, -5.0 * k * k * k) / z)), new_(mirror(turned(q, 5.0 * j * j * j) / z)), ramp(0.42, 0.58, k));
        }
        case POP_, SHRINK_: {
            let grow = how == POP_;
            let t = select(k, k - 1.0, grow);
            let z = max(1.0 + select(-2.5, 2.5, grow) * t * t * t + 1.5 * t * t, 1e-3);
            let s = q / z;
            let r = 0.06 * unit((1.0 - z) * 6.0);
            let g = abs(s) - hs + r;
            let d = (length(max(g, vec2f(0.0))) + min(max(g.x, g.y), 0.0) - r) * z;
            let shade = 1.0 - 0.4 * exp(-max(d, 0.0) / 0.06) * unit((1.0 - z) * 8.0);
            let low = dim(either(!grow, q), 1.0 - 0.45 * unit(select(3.0 - k * 3.0, k * 3.0, grow)));
            return mix(dim(low, shade), either(grow, s), edge(-d));
        }
        case WIPE_: {
            let w = 0.16 * hx;
            return mix(old(q), new_(q), unit((e * (2.0 * hx + w) - w / 2.0 - hx - q.x) / w + 0.5));
        }
        case SPLIT_: { return mix(old(q), new_(q), edge(hx * e * 1.01 - abs(q.x))); }
        case CIRCLE_: { return mix(old(q), new_(q), edge(length(hs) * e * 1.01 - length(q))); }
        case DIAMOND_: { return mix(old(q), new_(q), edge(((hx + hy) * e * 1.01 - abs(q.x) - abs(q.y)) * 0.7071)); }
        case CLOCK_: {
            let t = fract(atan2(q.x, -q.y) / (2.0 * PI) + 1.0);
            return mix(old(q), new_(q), edge((e * 1.01 - t) * 2.0 * PI * max(length(q), px)));
        }
        case BLINDS_: {
            let x = (q.x + hx) / (2.0 * hx) * 8.0;
            let n = clamp(floor(x), 0.0, 7.0);
            let t = soft(unit(k * 1.5 - n * 0.07));
            return mix(old(q), new_(q), edge((t * 1.02 - (x - n)) * hx / 4.0));
        }
        case TILES_: {
            let c = floor(q * 6.0);
            let f = abs(q * 6.0 - c - 0.5);
            let t = soft(unit(k * 1.8 - hash(i32(c.x), i32(c.y)) * 0.8));
            return mix(old(q), new_(q), edge((t * 0.52 - max(f.x, f.y)) / 6.0));
        }
        case DOORS_: {
            let s = hx * e;
            let low = new_(q / (1.25 - 0.25 * e));
            return mix(dim(low, 0.45 + 0.55 * e), old(vec2f(q.x - select(-s, s, q.x >= 0.0), q.y)), edge(abs(q.x) - s));
        }
        case CUBE_: {
            let t = e * PI / 2.0;
            let x = face(q, t, hx, 0.55 * up);
            let y = face(q, t - PI / 2.0, hx, 0.55 * up);
            var c = BLACK;
            if x.w > 0.0 { c = mix(c, dim(old(x.xy), 0.35 + 0.65 * x.z), inside(x.xy)); }
            if y.w > 0.0 { c = mix(c, dim(new_(y.xy), 0.35 + 0.65 * y.z), inside(y.xy)); }
            return c;
        }
        case FLIP_: {
            let n = e >= 0.5;
            let f = face(q, PI * (e - select(0.0, 1.0, n)), 0.0, 0.7 * up);
            if f.w == 0.0 { return BLACK; }
            return mix(BLACK, dim(either(n, f.xy), 0.4 + 0.6 * f.z), inside(f.xy));
        }
        case PAGE_: {
            let p = turned(q, -LEAN);
            let wide = hx * cos(LEAN) + hy * abs(sin(LEAN));
            let c = mix(-wide - ROLL, wide + ROLL + 0.35, e);
            let d = c - p.x;
            if d > ROLL { return bare(q, d - ROLL); }
            if d < 0.0 {
                let s = from_page(c + d - PI * ROLL, p.y);
                let far = max(max(abs(s.x) - hx, abs(s.y) - hy), 0.0);
                return mix(dim(old(q), 1.0 - 0.4 * exp(-far / 0.07)), paper(s, 0.94), inside(s));
            }
            let t = asin(min(d / ROLL, 1.0));
            let high = from_page(c - ROLL * (PI - t), p.y);
            let low = from_page(c - ROLL * t, p.y);
            let under = mix(bare(q, 0.0), dim(old(low), 1.0 - 0.45 * (d / ROLL)), inside(low));
            return mix(under, paper(high, 0.94 - 0.4 * (d / ROLL) * (d / ROLL)), inside(high));
        }
        case PIXELS_: {
            let size = 0.09 * up;
            let n = ramp(0.35, 0.65, k);
            if size < 3.0 * px { return mix(old(q), new_(q), n); }
            var c = vec3f(0.0);
            for (var i = 0; i < 4; i++) {
                let s = (floor(q / size) + 0.25 + vec2f(f32(i & 1), f32(i >> 1u)) * 0.5) * size;
                c += mix(old(s), new_(s), n) / 4.0;
            }
            return c;
        }
        case GLITCH_: {
            let slot = i32(floor(k * 14.0));
            let band = i32(floor(q.y * 22.0 + hash(slot, 5) * 3.0));
            let wild = hash(band, slot * 3 + 1);
            let push = select(0.0, (hash(band, slot * 3 + 2) - 0.5) * 0.5 * up, wild > 0.55);
            let n = hash(band / 3 + 40, slot * 3 + 3) < ramp(0.15, 0.85, k);
            let s = vec2f(q.x + push, q.y);
            let light = either(n, s);
            let tint = either(n, vec2f(s.x + 0.03 * up * (0.4 + wild), s.y));
            let line = 1.0 - 0.25 * up * f32(i32(floor(q.y * 90.0)) & 1);
            return vec3f(BLACK.x + (light.x - BLACK.x) * line, tint.yz);
        }
        case RIPPLE_: {
            let d = max(length(q), 1e-4);
            let s = mirror(q + q / d * sin(d * 38.0 - k * 22.0) * 0.035 * up);
            return mix(old(s), new_(s), ramp(0.2, 0.8, k));
        }
        case SWIRL_: {
            let near = unit(1.0 - length(q) / length(hs));
            let s = mirror(turned(q, up * up * 4.5 * near * near));
            return mix(old(s), new_(s), ramp(0.3, 0.7, k));
        }
        default: { return mix(old(q), new_(q), e); }
    }
}
fn joined(v: Mid, p: vec2f) -> vec3f {
    dir = v.b.xy;
    hs = v.b.zw;
    px = v.a.z;
    glow0 = v.d.xyz;
    glow1 = v.e.xyz;
    let size = v.kind.yz;
    let r = (p - size / 2.0) / size.y;
    let q = vec2f(dot(r, dir), r.y * dir.x - r.x * dir.y);
    let n = i32(v.c.x);
    if n == 1 { return turn(u32(v.a.x), v.a.y, q); }
    var c = vec3f(0.0);
    for (var i = 0; i < n; i++) {
        c += turn(u32(v.a.x), unit(v.a.y + ((f32(i) + 0.5) / f32(n) - 0.5) * v.a.w), q);
    }
    return c / f32(n);
}
