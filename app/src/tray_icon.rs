//! Tepsi simgesi çizimi: ölçeklenebilir vektör şekiller, 4×4 örnekleme.

use std::fs;
use std::io;
use std::os::unix::fs::DirBuilderExt;
use std::path::PathBuf;

use crate::daemon::Battery;

pub const FRAMES: usize = 4;

const BASE: f32 = 22.0;
const SS: usize = 4;
const GREY: [u8; 4] = [0x9A, 0x9A, 0x9A, 0xFF];
const GREEN: [u8; 4] = [0x44, 0xD6, 0x2C, 0xFF];
const YELLOW: [u8; 4] = [0xFF, 0xD0, 0x00, 0xFF];
const RED: [u8; 4] = [0xFF, 0x3B, 0x30, 0xFF];
const CYAN: [u8; 4] = [0x00, 0xB7, 0xFF, 0xFF];
const LIGHT: [u8; 4] = [0xE4, 0xE4, 0xE4, 0xFF];
const DIM: [u8; 4] = [0xE4, 0xE4, 0xE4, 0x66];
const TEXT: [u8; 4] = [0xF0, 0xF0, 0xF0, 0xFF];
const SEPARATOR: [u8; 4] = [0xE0, 0xE0, 0xE0, 0x90];
const BOLT: [u8; 4] = [0xFF, 0xFF, 0xFF, 0xFF];
const BOLT_EDGE: [u8; 4] = [0x00, 0x10, 0x20, 0xA0];
const CHARGE_LEVELS: [f32; FRAMES] = [1.0, 0.92, 0.84, 0.76];

const PAD: f32 = 1.5;
const GLYPH_W: f32 = 15.0;
const GLYPH_H: f32 = 16.0;
const GAP: f32 = 1.5;
const BATT_W: f32 = 15.2;
const TEXT_GAP: f32 = 1.8;
const SEP_GAP: f32 = 3.0;
const SEP_W: f32 = 1.0;
const TEXT_TOP: f32 = 6.0;
const TEXT_STROKE: f32 = 1.2;
const DIGIT_W: f32 = 5.0;
const PERCENT_W: f32 = 7.0;
const TRACK: f32 = 1.3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Mouse,
    Keyboard,
    Headset,
}

impl Kind {
    pub fn parse(device_type: &str) -> Self {
        let kind = device_type.to_ascii_lowercase();
        if kind.contains("headset") || kind.contains("headphone") || kind.contains("audio") {
            Self::Headset
        } else if kind.contains("keyboard") || kind.contains("keypad") {
            Self::Keyboard
        } else {
            Self::Mouse
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Entry {
    pub kind: Kind,
    pub battery: Option<Battery>,
}

impl Entry {
    pub fn percent(&self) -> Option<f64> {
        self.battery.and_then(|b| b.percent)
    }

    pub fn charging(&self) -> bool {
        self.battery.is_some_and(|b| b.charging)
    }
}

pub fn any_charging(entries: &[Entry]) -> bool {
    entries.iter().any(Entry::charging)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Image {
    pub width: usize,
    pub height: usize,
    /// RGBA, düz alfa.
    pub data: Vec<u8>,
}

pub fn encode_png(image: &Image) -> Result<Vec<u8>, png::EncodingError> {
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, image.width as u32, image.height as u32);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header()?;
        writer.write_image_data(&image.data)?;
    }
    Ok(out)
}

#[derive(Clone, Copy)]
struct Rect {
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
}

impl Rect {
    fn new(x0: f32, y0: f32, x1: f32, y1: f32) -> Self {
        Self { x0, y0, x1, y1 }
    }

    fn pad(self, by: f32) -> Self {
        Self {
            x0: self.x0 - by,
            y0: self.y0 - by,
            x1: self.x1 + by,
            y1: self.y1 + by,
        }
    }

    fn center(self) -> (f32, f32) {
        ((self.x0 + self.x1) * 0.5, (self.y0 + self.y1) * 0.5)
    }
}

struct Canvas {
    w: usize,
    h: usize,
    q: f32,
    buf: Vec<[f32; 4]>,
}

impl Canvas {
    fn new(base_w: f32, base_h: f32, unit: f32) -> Self {
        let w = ((base_w * unit).round() as usize).max(1);
        let h = ((base_h * unit).round() as usize).max(1);
        let q = unit * SS as f32;
        Self {
            w,
            h,
            q,
            buf: vec![[0.0; 4]; w * SS * h * SS],
        }
    }

    fn hi(&self) -> (usize, usize) {
        (self.w * SS, self.h * SS)
    }

    fn blend(&mut self, px: usize, py: usize, color: [u8; 4]) {
        let alpha = color[3] as f32 / 255.0;
        if alpha <= 0.0 {
            return;
        }
        let at = py * self.w * SS + px;
        let dst = &mut self.buf[at];
        let inv = 1.0 - alpha;
        dst[0] = color[0] as f32 / 255.0 * alpha + dst[0] * inv;
        dst[1] = color[1] as f32 / 255.0 * alpha + dst[1] * inv;
        dst[2] = color[2] as f32 / 255.0 * alpha + dst[2] * inv;
        dst[3] = alpha + dst[3] * inv;
    }

    fn paint(&mut self, bounds: Rect, color: [u8; 4], inside: impl Fn(f32, f32) -> bool) {
        let (hw, hh) = self.hi();
        let px0 = (bounds.x0 * self.q).floor().clamp(0.0, hw as f32) as usize;
        let px1 = (bounds.x1 * self.q).ceil().clamp(0.0, hw as f32) as usize;
        let py0 = (bounds.y0 * self.q).floor().clamp(0.0, hh as f32) as usize;
        let py1 = (bounds.y1 * self.q).ceil().clamp(0.0, hh as f32) as usize;
        for py in py0..py1 {
            let y = (py as f32 + 0.5) / self.q;
            for px in px0..px1 {
                let x = (px as f32 + 0.5) / self.q;
                if inside(x, y) {
                    self.blend(px, py, color);
                }
            }
        }
    }

    fn fill_rect(&mut self, r: Rect, color: [u8; 4]) {
        self.paint(r, color, |x, y| {
            x >= r.x0 && x <= r.x1 && y >= r.y0 && y <= r.y1
        });
    }

    fn fill_round_rect(&mut self, r: Rect, radius: f32, color: [u8; 4]) {
        self.paint(r, color, |x, y| round_rect_dist(x, y, r, radius) <= 0.0);
    }

    fn stroke_round_rect(&mut self, r: Rect, radius: f32, thickness: f32, color: [u8; 4]) {
        let half = thickness * 0.5;
        self.paint(r.pad(half + 0.05), color, |x, y| {
            round_rect_dist(x, y, r, radius).abs() <= half
        });
    }

    fn fill_polygon(&mut self, points: &[(f32, f32)], color: [u8; 4]) {
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for &(x, y) in points {
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x);
            y1 = y1.max(y);
        }
        self.paint(Rect::new(x0, y0, x1, y1), color, |x, y| {
            polygon_contains(points, x, y)
        });
    }

    fn stroke_polyline(&mut self, points: &[(f32, f32)], thickness: f32, color: [u8; 4]) {
        if points.is_empty() {
            return;
        }
        let half = thickness * 0.5;
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for &(x, y) in points {
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x);
            y1 = y1.max(y);
        }
        let bounds = Rect::new(x0, y0, x1, y1).pad(half + 0.05);
        self.paint(bounds, color, |x, y| {
            let mut best = f32::MAX;
            for pair in points.windows(2) {
                let d = segment_dist(x, y, pair[0], pair[1]);
                best = best.min(d);
            }
            if points.len() == 1 {
                let (px, py) = points[0];
                best = ((x - px).powi(2) + (y - py).powi(2)).sqrt();
            }
            best <= half
        });
    }

    fn fill_circle(&mut self, cx: f32, cy: f32, radius: f32, color: [u8; 4]) {
        let r = Rect::new(cx - radius, cy - radius, cx + radius, cy + radius);
        self.paint(r, color, |x, y| {
            (x - cx).powi(2) + (y - cy).powi(2) <= radius * radius
        });
    }

    fn into_image(self) -> Image {
        let mut data = vec![0u8; self.w * self.h * 4];
        let cols = self.w * SS;
        let total = (SS * SS) as f32;
        for y in 0..self.h {
            for x in 0..self.w {
                let mut sum = [0.0f32; 4];
                for sy in 0..SS {
                    for sx in 0..SS {
                        let at = (y * SS + sy) * cols + x * SS + sx;
                        let p = self.buf[at];
                        for (s, v) in sum.iter_mut().zip(p) {
                            *s += v;
                        }
                    }
                }
                let alpha = sum[3] / total;
                let at = (y * self.w + x) * 4;
                if alpha > 0.0 {
                    let inv = 1.0 / (alpha * total);
                    for c in 0..3 {
                        data[at + c] = (sum[c] * inv * 255.0).round().clamp(0.0, 255.0) as u8;
                    }
                    data[at + 3] = (alpha * 255.0).round().clamp(0.0, 255.0) as u8;
                }
            }
        }
        Image {
            width: self.w,
            height: self.h,
            data,
        }
    }
}

fn round_rect_dist(x: f32, y: f32, r: Rect, radius: f32) -> f32 {
    let (cx, cy) = r.center();
    let hx = (r.x1 - r.x0) * 0.5;
    let hy = (r.y1 - r.y0) * 0.5;
    let radius = radius.min(hx).min(hy).max(0.0);
    let qx = (x - cx).abs() - (hx - radius);
    let qy = (y - cy).abs() - (hy - radius);
    let ox = qx.max(0.0);
    let oy = qy.max(0.0);
    (ox * ox + oy * oy).sqrt() + qx.max(qy).min(0.0) - radius
}

fn segment_dist(x: f32, y: f32, a: (f32, f32), b: (f32, f32)) -> f32 {
    let dx = b.0 - a.0;
    let dy = b.1 - a.1;
    let len2 = dx * dx + dy * dy;
    let t = if len2 > 0.0 {
        (((x - a.0) * dx + (y - a.1) * dy) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let px = a.0 + t * dx;
    let py = a.1 + t * dy;
    ((x - px).powi(2) + (y - py).powi(2)).sqrt()
}

fn polygon_contains(points: &[(f32, f32)], x: f32, y: f32) -> bool {
    let mut inside = false;
    let mut j = points.len() - 1;
    for i in 0..points.len() {
        let (xi, yi) = points[i];
        let (xj, yj) = points[j];
        if (yi > y) != (yj > y) && x < (xj - xi) * (y - yi) / (yj - yi) + xi {
            inside = !inside;
        }
        j = i;
    }
    inside
}

fn ellipse(cx: f32, cy: f32, rx: f32, ry: f32) -> Vec<(f32, f32)> {
    let mut points = Vec::with_capacity(25);
    let steps = 24;
    for i in 0..=steps {
        let angle = std::f32::consts::TAU * i as f32 / steps as f32;
        points.push((cx + rx * angle.cos(), cy + ry * angle.sin()));
    }
    points
}

fn scale_color(color: [u8; 4], factor: f32) -> [u8; 4] {
    let scale = |c: u8| (c as f32 * factor).round().clamp(0.0, 255.0) as u8;
    [scale(color[0]), scale(color[1]), scale(color[2]), color[3]]
}

fn battery_color(percent: f64, charging: bool, frame: usize, animate: bool) -> [u8; 4] {
    if charging {
        let factor = if animate {
            CHARGE_LEVELS[frame % FRAMES]
        } else {
            1.0
        };
        scale_color(CYAN, factor)
    } else if percent <= 15.0 {
        RED
    } else if percent <= 30.0 {
        YELLOW
    } else {
        GREEN
    }
}

fn draw_glyph(c: &mut Canvas, kind: Kind, center: (f32, f32), max: (f32, f32), color: [u8; 4]) {
    let s = (max.0 / 16.0).min(max.1 / 16.0);
    let p = |x: f32, y: f32| -> (f32, f32) { (center.0 + (x - 8.0) * s, center.1 + (y - 8.0) * s) };
    let th = |v: f32| v * s;
    let rect = |x0: f32, y0: f32, x1: f32, y1: f32| -> Rect {
        let a = p(x0, y0);
        let b = p(x1, y1);
        Rect::new(a.0, a.1, b.0, b.1)
    };
    match kind {
        Kind::Mouse => {
            c.stroke_round_rect(rect(3.1, 1.0, 12.9, 15.0), th(4.5), th(1.35), color);
            let a = p(3.4, 5.5);
            let b = p(12.6, 5.5);
            c.stroke_polyline(&[a, b], th(1.2), color);
            let a = p(8.0, 2.4);
            let b = p(8.0, 5.4);
            c.stroke_polyline(&[a, b], th(1.35), color);
        }
        Kind::Headset => {
            let mut band = Vec::with_capacity(25);
            for i in 0..=24 {
                let angle = std::f32::consts::PI + std::f32::consts::PI * i as f32 / 24.0;
                band.push(p(8.0 + 5.5 * angle.cos(), 9.2 + 5.5 * angle.sin()));
            }
            c.stroke_polyline(&band, th(1.5), color);
            c.fill_round_rect(rect(1.1, 8.8, 5.0, 15.4), th(1.7), color);
            c.fill_round_rect(rect(11.0, 8.8, 14.9, 15.4), th(1.7), color);
        }
        Kind::Keyboard => {
            c.stroke_round_rect(rect(0.7, 2.8, 15.3, 13.5), th(1.9), th(1.3), color);
            for row in [4.8f32, 6.9] {
                for cx in [3.8f32, 6.6, 9.4, 12.2] {
                    c.fill_round_rect(rect(cx - 0.75, row, cx + 0.75, row + 1.25), th(0.35), color);
                }
            }
            c.fill_round_rect(rect(4.6, 9.0, 11.4, 10.3), th(0.35), color);
            for cx in [2.85f32, 13.15] {
                c.fill_round_rect(rect(cx - 0.65, 9.0, cx + 0.65, 10.3), th(0.35), color);
            }
        }
    }
}

struct BatteryBox {
    body: Rect,
    nub: Rect,
    border: f32,
}

fn draw_battery(
    c: &mut Canvas,
    b: BatteryBox,
    percent: Option<f64>,
    charging: bool,
    frame: usize,
    animate: bool,
) {
    let inner = b.body.pad(b.border * 0.5);
    if let Some(percent) = percent {
        let clamped = percent.clamp(0.0, 100.0);
        let full = inner.x1 - inner.x0;
        let width = full * clamped as f32 / 100.0;
        let fill = Rect::new(inner.x0, inner.y0, inner.x0 + width, inner.y1);
        if width > 0.0 {
            c.fill_rect(fill, battery_color(clamped, charging, frame, animate));
        }
    }
    if charging {
        let (cx, cy) = b.body.center();
        let h = (b.body.y1 - b.body.y0) * 0.9;
        let w = h * 0.62;
        let outline = [
            (0.62, 0.0),
            (0.12, 0.55),
            (0.45, 0.55),
            (0.32, 1.0),
            (0.88, 0.40),
            (0.55, 0.40),
        ];
        let point = |(u, v): (f32, f32)| (cx + (u - 0.5) * w, cy + (v - 0.5) * h);
        let polygon: Vec<(f32, f32)> = outline.iter().map(|&p| point(p)).collect();
        let mut ring = polygon.clone();
        ring.push(polygon[0]);
        c.stroke_polyline(&ring, h * 0.1, BOLT_EDGE);
        c.fill_polygon(&polygon, BOLT);
    }
    c.fill_round_rect(b.nub, 0.45, GREY);
    c.stroke_round_rect(b.body, 0.0, b.border, GREY);
}

fn text_width(text: &str) -> f32 {
    let mut width = 0.0;
    for (i, ch) in text.chars().enumerate() {
        if i > 0 {
            width += TRACK;
        }
        width += if ch == '%' { PERCENT_W } else { DIGIT_W };
    }
    width
}

fn draw_text(c: &mut Canvas, text: &str, x: f32, top: f32, color: [u8; 4]) {
    let mut at = x;
    for ch in text.chars() {
        let width = if ch == '%' { PERCENT_W } else { DIGIT_W };
        draw_char(c, ch, at, top, color);
        at += width + TRACK;
    }
}

fn draw_char(c: &mut Canvas, ch: char, x: f32, top: f32, color: [u8; 4]) {
    if ch == '%' {
        let slash_a = (x + 5.7, top + 0.9);
        let slash_b = (x + 1.3, top + 9.1);
        c.stroke_polyline(&[slash_a, slash_b], TEXT_STROKE, color);
        c.fill_circle(x + 1.85, top + 2.1, 1.25, color);
        c.fill_circle(x + 5.15, top + 7.9, 1.25, color);
        return;
    }
    let x0 = x + 0.85;
    let y0 = top + 0.85;
    let w = 3.3;
    let h = 8.3;
    let map = |u: f32, v: f32| (x0 + u * w, y0 + v * h);
    match ch {
        '0' => {
            let points = ellipse(x0 + w * 0.5, y0 + h * 0.5, w * 0.5, h * 0.5);
            c.stroke_polyline(&points, TEXT_STROKE, color);
        }
        '8' => {
            let top_loop = ellipse(x0 + w * 0.5, y0 + h * 0.25, w * 0.42, h * 0.25);
            let bottom_loop = ellipse(x0 + w * 0.5, y0 + h * 0.74, w * 0.5, h * 0.27);
            c.stroke_polyline(&top_loop, TEXT_STROKE, color);
            c.stroke_polyline(&bottom_loop, TEXT_STROKE, color);
        }
        _ => {
            let strokes: &[&[(f32, f32)]] = match ch {
                '1' => &[&[(0.26, 0.22), (0.55, 0.02), (0.55, 1.0)]],
                '2' => &[&[
                    (0.08, 0.25),
                    (0.2, 0.08),
                    (0.46, 0.0),
                    (0.76, 0.07),
                    (0.92, 0.25),
                    (0.85, 0.45),
                    (0.62, 0.66),
                    (0.08, 0.98),
                    (0.95, 0.98),
                ]],
                '3' => &[&[
                    (0.1, 0.1),
                    (0.45, 0.0),
                    (0.8, 0.08),
                    (0.9, 0.27),
                    (0.7, 0.46),
                    (0.4, 0.5),
                    (0.68, 0.55),
                    (0.9, 0.72),
                    (0.8, 0.9),
                    (0.5, 1.0),
                    (0.1, 0.9),
                ]],
                '4' => &[&[(0.72, 1.0), (0.72, 0.02), (0.08, 0.68), (0.95, 0.68)]],
                '5' => &[&[
                    (0.9, 0.0),
                    (0.2, 0.0),
                    (0.12, 0.44),
                    (0.45, 0.36),
                    (0.78, 0.43),
                    (0.93, 0.62),
                    (0.84, 0.84),
                    (0.55, 1.0),
                    (0.25, 0.97),
                    (0.08, 0.82),
                ]],
                '6' => &[&[
                    (0.85, 0.08),
                    (0.55, 0.0),
                    (0.25, 0.12),
                    (0.08, 0.42),
                    (0.08, 0.72),
                    (0.28, 0.95),
                    (0.58, 1.0),
                    (0.82, 0.88),
                    (0.92, 0.66),
                    (0.8, 0.45),
                    (0.55, 0.38),
                    (0.28, 0.48),
                    (0.1, 0.68),
                ]],
                '7' => &[&[(0.08, 0.0), (0.92, 0.0), (0.45, 1.0)]],
                '9' => &[&[
                    (0.12, 0.92),
                    (0.45, 1.0),
                    (0.75, 0.88),
                    (0.92, 0.58),
                    (0.92, 0.28),
                    (0.72, 0.06),
                    (0.45, 0.0),
                    (0.2, 0.1),
                    (0.08, 0.3),
                    (0.18, 0.52),
                    (0.45, 0.62),
                    (0.72, 0.52),
                    (0.9, 0.35),
                ]],
                _ => return,
            };
            for stroke in strokes {
                let points: Vec<(f32, f32)> = stroke.iter().map(|&(u, v)| map(u, v)).collect();
                c.stroke_polyline(&points, TEXT_STROKE, color);
            }
        }
    }
}

struct Segment {
    entry: Entry,
    text: Option<String>,
}

fn layout(entries: &[Entry]) -> (f32, Vec<(f32, Segment)>, Vec<f32>) {
    let mut x = PAD;
    let mut placed = Vec::new();
    let mut separators = Vec::new();
    for (i, entry) in entries.iter().enumerate() {
        if i > 0 {
            x += SEP_GAP;
            separators.push(x + SEP_W * 0.5);
            x += SEP_W + SEP_GAP;
        }
        let text = entry.percent().map(crate::gui::percent_text);
        let mut width = GLYPH_W + GAP + BATT_W;
        if let Some(text) = &text {
            width += TEXT_GAP + text_width(text);
        }
        placed.push((
            x,
            Segment {
                entry: *entry,
                text,
            },
        ));
        x += width;
    }
    (x + PAD, placed, separators)
}

pub fn render_wide(entries: &[Entry], size: usize, frame: usize, animate: bool) -> Image {
    if entries.is_empty() {
        return render_square(None, size, frame, animate);
    }
    let (total_width, placed, separators) = layout(entries);
    let unit = size as f32 / BASE;
    let mut canvas = Canvas::new(total_width, BASE, unit);
    for sep in separators {
        let x = sep;
        canvas.stroke_polyline(&[(x, 4.0), (x, 18.0)], SEP_W, SEPARATOR);
    }
    for (x, segment) in placed {
        let unknown = segment.entry.percent().is_none();
        let glyph_color = if unknown { DIM } else { LIGHT };
        draw_glyph(
            &mut canvas,
            segment.entry.kind,
            (x + GLYPH_W * 0.5, 11.0),
            (GLYPH_W, GLYPH_H),
            glyph_color,
        );
        let bx = x + GLYPH_W + GAP;
        let body = Rect::new(bx, 6.0, bx + 13.0, 16.0);
        let nub = Rect::new(bx + 13.0, 8.5, bx + BATT_W, 13.5);
        let charging = segment.entry.charging();
        draw_battery(
            &mut canvas,
            BatteryBox {
                body,
                nub,
                border: 1.2,
            },
            segment.entry.percent(),
            charging,
            frame,
            animate,
        );
        if let Some(text) = &segment.text {
            draw_text(&mut canvas, text, bx + BATT_W + TEXT_GAP, TEXT_TOP, TEXT);
        }
    }
    canvas.into_image()
}

pub fn render_square(entry: Option<&Entry>, size: usize, frame: usize, animate: bool) -> Image {
    let unit = size as f32 / BASE;
    let mut canvas = Canvas::new(BASE, BASE, unit);
    let (kind, percent, charging, unknown) = match entry {
        Some(entry) => (
            Some(entry.kind),
            entry.percent(),
            entry.charging(),
            entry.percent().is_none(),
        ),
        None => (None, None, false, true),
    };
    if let Some(kind) = kind {
        let glyph_color = if unknown { DIM } else { LIGHT };
        draw_glyph(&mut canvas, kind, (11.0, 6.6), (18.0, 12.0), glyph_color);
    }
    let body = Rect::new(1.0, 14.5, 18.6, 21.3);
    let nub = Rect::new(18.6, 16.6, 20.8, 19.2);
    draw_battery(
        &mut canvas,
        BatteryBox {
            body,
            nub,
            border: 1.1,
        },
        percent,
        charging,
        frame,
        animate,
    );
    canvas.into_image()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IconFileState {
    hash: u64,
    path: PathBuf,
}

pub struct IconFiles {
    dir: PathBuf,
    current: Option<IconFileState>,
}

impl IconFiles {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir, current: None }
    }

    pub fn show(&mut self, png: &[u8]) -> io::Result<PathBuf> {
        let hash = content_hash(png);
        if let Some(current) = &self.current
            && current.hash == hash
            && current.path.is_file()
        {
            return Ok(current.path.clone());
        }
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&self.dir)?;
        let name = format!("tray-{hash:016x}.png");
        let path = self.dir.join(&name);
        let temp = self.dir.join(format!(".tray-{}.tmp", std::process::id()));
        fs::write(&temp, png)?;
        if let Err(error) = fs::rename(&temp, &path) {
            let _ = fs::remove_file(&temp);
            return Err(error);
        }
        let old = self.current.replace(IconFileState {
            hash,
            path: path.clone(),
        });
        if let Some(old) = old
            && old.path != path
        {
            let _ = fs::remove_file(old.path);
        }
        if let Ok(entries) = fs::read_dir(&self.dir) {
            for entry in entries.flatten() {
                let name = entry.file_name();
                let name = name.to_string_lossy();
                if (name.starts_with("tray-") || name.starts_with(".tray-")) && entry.path() != path
                {
                    let _ = fs::remove_file(entry.path());
                }
            }
        }
        Ok(path)
    }

    pub fn clear(&mut self) {
        if let Some(current) = self.current.take() {
            let _ = fs::remove_file(current.path);
        }
    }
}

impl Drop for IconFiles {
    fn drop(&mut self) {
        self.clear();
    }
}

fn content_hash(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

#[cfg(test)]
mod tests;
