//! Shapes the radar draws: plane arrows, rings, trails.

use gh0st_app::gfx::{Canvas, Color};

/// A filled triangle, by scanlines.
pub fn tri(c: &mut Canvas, p: [(f32, f32); 3], col: Color) {
    let y0 = p.iter().map(|q| q.1).fold(f32::MAX, f32::min).floor() as i32;
    let y1 = p.iter().map(|q| q.1).fold(f32::MIN, f32::max).ceil() as i32;
    for y in y0..=y1 {
        let fy = y as f32 + 0.5;
        let mut lo = f32::MAX;
        let mut hi = f32::MIN;
        for i in 0..3 {
            let (a, b) = (p[i], p[(i + 1) % 3]);
            if (a.1 <= fy && b.1 > fy) || (b.1 <= fy && a.1 > fy) {
                let x = a.0 + (fy - a.1) * (b.0 - a.0) / (b.1 - a.1);
                lo = lo.min(x);
                hi = hi.max(x);
            }
        }
        if lo <= hi {
            let (xa, xb) = ((lo + 0.5).floor() as i32, (hi - 0.5).ceil() as i32);
            if xb >= xa {
                c.hline(xa, xb, y, col);
            } else {
                c.blend_px(xa, y, col, 255);
            }
        }
    }
}

/// An arrowhead plane pointing along `track` (degrees, 0 = up), `size`
/// pixels from nose to tail, with a dark edge so it reads on any map.
pub fn plane(c: &mut Canvas, x: f32, y: f32, track: f32, size: f32, col: Color, edge: Color) {
    let (s, co) = track.to_radians().sin_cos();
    // Screen y grows down: rotating (dx, dy) clockwise by `track`.
    let at = |dx: f32, dy: f32, k: f32| (x + (dx * co - dy * s) * k, y + (dx * s + dy * co) * k);
    let shape = |c: &mut Canvas, k: f32, col: Color| {
        let h = size / 2.0;
        let nose = at(0.0, -h, k);
        let left = at(-h * 0.8, h * 0.75, k);
        let notch = at(0.0, h * 0.3, k);
        let right = at(h * 0.8, h * 0.75, k);
        tri(c, [nose, left, notch], col);
        tri(c, [nose, notch, right], col);
    };
    shape(c, 1.45, edge);
    shape(c, 1.0, col);
}

/// A plane with no track: a dot.
pub fn dot(c: &mut Canvas, x: f32, y: f32, r: f32, col: Color, edge: Color) {
    c.circle(x, y, r + 1.2, edge);
    c.circle(x, y, r, col);
}

/// A dashed ring, faint.
pub fn ring(c: &mut Canvas, x: f32, y: f32, r: f32, col: Color, alpha: u8) {
    let steps = (r * std::f32::consts::TAU).ceil().max(8.0) as i32;
    for i in 0..steps {
        // Six pixels on, three off.
        if i % 9 >= 6 {
            continue;
        }
        let a = i as f32 / steps as f32 * std::f32::consts::TAU;
        let (s, co) = a.sin_cos();
        c.blend_px((x + co * r).round() as i32, (y + s * r).round() as i32, col, alpha);
    }
}

/// A solid ring one pixel wide, for the selected plane.
pub fn circle_line(c: &mut Canvas, x: f32, y: f32, r: f32, col: Color) {
    let steps = (r * std::f32::consts::TAU * 1.5).ceil().max(8.0) as i32;
    for i in 0..steps {
        let a = i as f32 / steps as f32 * std::f32::consts::TAU;
        let (s, co) = a.sin_cos();
        c.blend_px((x + co * r).round() as i32, (y + s * r).round() as i32, col, 255);
    }
}

/// A small up or down triangle after an altitude: climbing or descending.
pub fn climb(c: &mut Canvas, x: i32, base: i32, up: bool, h: i32, col: Color) {
    let (x, h) = (x as f32, h as f32);
    let top = base as f32 - h;
    let bot = base as f32;
    let p = if up {
        [(x + h * 0.5, top), (x, bot), (x + h, bot)]
    } else {
        [(x, top), (x + h, top), (x + h * 0.5, bot)]
    };
    tri(c, p, col);
}
