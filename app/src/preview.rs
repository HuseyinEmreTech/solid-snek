//! Ekrandaki ışık: efektlerin benzetimi ve onunla boyanan cihaz çizimleri.
//!
//! Klavye, efekt karoları ve aradaki şerit aynı `Light` üzerinden renk alır; böylece
//! ekranda görünen ile seçilen efekt birbirinden ayrılamaz.

use std::f32::consts::TAU;

use eframe::egui::{
    Color32, CornerRadius, FontId, Mesh, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, Vec2,
    pos2, vec2,
};

use crate::daemon::{Device, Effect, EffectArgs, Rgb, Zone, ZoneState};
use crate::desk::Tempo;
use crate::keys::{KeyColors, Keyboard};
use crate::theme;

/// Seken ışığın bir uçtan ötekine varma süresi.
const CROSSING_SECONDS: f32 = 1.8;
/// Hareketli olmayan örneklerin durduğu an; bütün efektler burada tanınır görünür.
const STILL: f32 = 2.9;
/// Bakır çubukların bir tekrarındaki parlaklıklar.
const COPPER: [f32; 6] = [0.42, 0.7, 1.0, 0.86, 0.6, 0.34];

#[derive(Clone, Copy)]
pub enum Pattern<'a> {
    Effect(Effect, EffectArgs),
    Keys(&'a KeyColors),
    /// Cihazdan cihaza gidip kenarlardan dönen ışık.
    Bounce(Rgb, Track),
}

/// Seken ışığın yolu: `Light::area` uzayında yön ve yolun iki ucu.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Track {
    pub axis: Vec2,
    pub from: f32,
    pub to: f32,
}

impl Track {
    pub const ACROSS: Self = Self {
        axis: vec2(1.0, 0.0),
        from: 0.0,
        to: 1.0,
    };
}

/// Tek başına duran cihaz bütün efekti kaplar.
pub const WHOLE: Rect = Rect {
    min: Pos2::ZERO,
    max: pos2(1.0, 1.0),
};
/// Efekt uzayının eni boyuna oranı.
pub const ASPECT: f32 = 2.4;

#[derive(Clone, Copy)]
pub struct Light<'a> {
    pub pattern: Pattern<'a>,
    /// 0 ile 1 arası.
    pub brightness: f32,
    /// Saniye; `None` hareketsiz örnektir.
    pub time: Option<f32>,
    /// Cihazın efekt içinde kapladığı yer; yan yana cihazlar efekti böyle paylaşır.
    pub area: Rect,
}

impl<'a> Light<'a> {
    pub fn of(state: &ZoneState, keys: Option<&'a KeyColors>, time: Option<f32>) -> Self {
        let pattern = match keys {
            Some(keys) if state.zone == Zone::Main && keys.active => Pattern::Keys(keys),
            _ => Pattern::Effect(state.current.unwrap_or(Effect::Static), state.args),
        };
        Self {
            pattern,
            brightness: state
                .brightness
                .map_or(1.0, |percent| percent as f32 / 100.0),
            time,
            area: WHOLE,
        }
    }

    pub fn moves(&self) -> bool {
        !matches!(
            self.pattern,
            Pattern::Keys(_) | Pattern::Effect(Effect::None | Effect::Static | Effect::On, _)
        )
    }

    /// `x` ve `y` cihaz üzerinde 0-1 arası konum, `cell` ise tuşun ışık adresidir.
    pub fn at(&self, x: f32, y: f32, cell: (usize, usize)) -> Color32 {
        let Pos2 { x, y } = self.area.lerp_inside(vec2(x, y));
        let time = self.time.unwrap_or(STILL);
        let color = match self.pattern {
            Pattern::Bounce(color, track) => scale(linear(color), bounce(track, x, y, time)),
            Pattern::Keys(keys) => linear(keys.at(cell.0, cell.1)),
            Pattern::Effect(effect, args) => {
                let seed = (cell.0 * 31 + cell.1) as u32;
                simulate(effect, args, x, y, seed, time)
            }
        };
        self.dim(color)
    }

    /// Göz parlaklığı doğrusal algılamaz: düşük yüzdeler ekranda da seçilebilsin.
    fn dim(&self, color: Color) -> Color32 {
        to_color(scale(color, self.brightness.powf(0.6)))
    }
}

type Color = [f32; 3];

fn linear(Rgb(color): Rgb) -> Color {
    color.map(|channel| f32::from(channel) / 255.0)
}

fn to_color([r, g, b]: Color) -> Color32 {
    let byte = |channel: f32| (channel.clamp(0.0, 1.0) * 255.0).round() as u8;
    Color32::from_rgb(byte(r), byte(g), byte(b))
}

/// Tam doygun renk; `turn` 0-1 arası renk çemberidir.
pub fn hue(turn: f32) -> Rgb {
    Rgb(rainbow(turn).map(|channel| (channel * 255.0).round() as u8))
}

fn scale(color: Color, amount: f32) -> Color {
    color.map(|channel| channel * amount)
}

fn rainbow(turn: f32) -> Color {
    let turn = turn.rem_euclid(1.0) * 6.0;
    let channel = |shift: f32| ((turn + shift).rem_euclid(6.0) - 3.0).abs() - 1.0;
    [channel(0.0), channel(4.0), channel(2.0)].map(|value: f32| value.clamp(0.0, 1.0))
}

/// 0-1 arası, aynı girdiye hep aynı sonucu veren sayı.
fn noise(seed: u32) -> f32 {
    let mut value = seed.wrapping_mul(0x9E37_79B9) ^ 0x5BD1_E995;
    value = (value ^ (value >> 15)).wrapping_mul(0x85EB_CA6B);
    value ^= value >> 13;
    (value % 10_000) as f32 / 10_000.0
}

fn simulate(effect: Effect, args: EffectArgs, x: f32, y: f32, seed: u32, time: f32) -> Color {
    let first = linear(args.color);
    let second = linear(args.color2);
    let third = linear(args.color3);
    // 1 sağa ya da saat yönüne, 2 tersine.
    let forward = if args.direction == 1 { 1.0 } else { -1.0 };
    let length = f32::from(args.speed);
    match effect {
        Effect::None => [0.0; 3],
        Effect::Static => first,
        Effect::Spectrum => rainbow(time * 0.08),
        Effect::Wave => rainbow(x * 0.9 - forward * time * 0.25),
        Effect::Wheel => {
            // Klavye enine uzun olduğu için açı basıklaştırılmadan hesaplanır.
            let angle = (y - 0.5).atan2((x - 0.5) * ASPECT);
            rainbow(angle / TAU - forward * time * 0.25)
        }
        Effect::BreathSingle
        | Effect::BreathDual
        | Effect::BreathTriple
        | Effect::BreathRandom
        | Effect::BreathMono => {
            let breath = time / 4.0;
            let cycle = breath.floor() as u32;
            let color = match effect {
                Effect::BreathSingle | Effect::BreathMono => first,
                Effect::BreathDual if cycle.is_multiple_of(2) => first,
                Effect::BreathDual => second,
                Effect::BreathTriple => match cycle % 3 {
                    0 => first,
                    1 => second,
                    _ => third,
                },
                _ => rainbow(noise(cycle + 7)),
            };
            scale(color, (breath.fract() * TAU / 2.0).sin().powi(2))
        }
        Effect::Starlight | Effect::StarlightSingle | Effect::StarlightDual => {
            let (cycle, age) = twinkle(seed, time, 0.8 + length * 0.5);
            let pick = noise(cycle ^ 0xA5A5);
            let color = match effect {
                Effect::StarlightSingle => first,
                Effect::StarlightDual if pick < 0.5 => first,
                Effect::StarlightDual => second,
                _ => rainbow(pick),
            };
            let lit = noise(cycle) < 0.45;
            scale(color, if lit { (age * TAU / 2.0).sin() } else { 0.0 })
        }
        Effect::Reactive => {
            let (cycle, age) = twinkle(seed, time, 0.5 + length * 0.5);
            let pressed = noise(cycle) < 0.16;
            scale(first, if pressed { (1.0 - age).powi(2) } else { 0.0 })
        }
        Effect::Ripple | Effect::RippleRandom => {
            let press = time / 1.6;
            let cycle = press.floor() as u32;
            let center = (0.2 + noise(cycle) * 0.6, 0.25 + noise(cycle + 99) * 0.5);
            let distance = (x - center.0).hypot((y - center.1) / ASPECT);
            let ring = 1.0 - ((distance - press.fract() * 0.75) / 0.09).abs();
            let color = match effect {
                Effect::Ripple => first,
                _ => rainbow(noise(cycle + 5)),
            };
            scale(color, ring.max(0.0) * (1.0 - press.fract() * 0.6))
        }
        Effect::Blinking => {
            let lit = (time / 0.6).fract() < 0.5;
            scale(first, if lit { 1.0 } else { 0.0 })
        }
        Effect::On => first,
        Effect::Pulsate => {
            let pulse = (time / 2.0 * TAU / 2.0).sin().powi(2);
            scale(first, pulse)
        }
    }
}

/// Işığın `x`, `y` noktasındaki parlaklığı: geçerken parlar, ardında sönen bir iz bırakır.
fn bounce(track: Track, x: f32, y: f32, time: f32) -> f32 {
    const EDGE: f32 = 0.05;
    const TRAIL: f32 = 0.11;
    let along = vec2(x, (y - 0.5) / ASPECT).dot(track.axis);
    let place = ((along - track.from) / (track.to - track.from)).clamp(0.0, 1.0);
    // Gidiş 0-1, dönüş 1-2: ışık her noktadan bir turda iki kez geçer.
    let turn = time / CROSSING_SECONDS;
    let passes = [place, 2.0 - place];
    let nearest = |gaps: [f32; 2]| gaps[0].rem_euclid(2.0).min(gaps[1].rem_euclid(2.0));
    let passed = nearest(passes.map(|pass| turn - pass));
    let coming = nearest(passes.map(|pass| pass - turn));
    (-passed / TRAIL).exp().max(1.0 - coming / EDGE)
}

/// Her ışığın kendi temposu: kaçıncı turda ve turun neresinde (0-1) olduğu.
fn twinkle(seed: u32, time: f32, period: f32) -> (u32, f32) {
    let turn = time / period + noise(seed) * 10.0;
    let cycle = (turn.floor() as u32).wrapping_mul(7919).wrapping_add(seed);
    (cycle, turn.fract())
}

/// Efekt karosu: benzetimden örneklenen, bakır gölgeli yatay çubuklar.
///
/// Klavyenin aynı anki görüntüsü bu boyda tanınmaz. Bu yüzden zamana yayılan efektlerde
/// aşağı doğru zaman ilerler: nefes yanıp söner, spektrum renkten renge geçer.
pub fn raster_tile(painter: &Painter, rect: Rect, light: &Light<'_>, ground: Color32) {
    const BARS: usize = 18;
    const COLUMNS: usize = 24;
    let (keys, soft) = match light.pattern {
        // Tek tek tuşları gösteren efektler: karo tuşlara bölünür, gölge hafifler.
        Pattern::Keys(_) => (Some(8.0), true),
        Pattern::Bounce(..) => (None, true),
        Pattern::Effect(effect, _) => match effect {
            Effect::Starlight
            | Effect::StarlightSingle
            | Effect::StarlightDual
            | Effect::Reactive => (Some(8.0), true),
            // Hiç değişmeyen ışık düz görünür, yanıp sönen nefesle karışmaz.
            Effect::Ripple | Effect::RippleRandom | Effect::Static | Effect::None | Effect::On => {
                (None, true)
            }
            _ => (None, false),
        },
    };
    let bar_height = rect.height() / BARS as f32;
    let mut mesh = Mesh::default();
    for bar in 0..BARS {
        let copper = COPPER[bar % COPPER.len()];
        let shade = if soft { 0.7 + copper * 0.3 } else { copper };
        let y = (bar as f32 + 0.5) / BARS as f32;
        let top = rect.top() + bar as f32 * bar_height;
        for column in 0..COLUMNS {
            let left = column as f32 / COLUMNS as f32;
            let right = (column + 1) as f32 / COLUMNS as f32;
            // Tuşlu karolarda hücrenin iki ucu aynı renktir, ötekilerde renk akar.
            let sample = |edge: f32| match keys {
                Some(count) => (((left + right) * 0.5 * count).floor() + 0.5) / count,
                None => edge,
            };
            let index = mesh.vertices.len() as u32;
            for edge in [left, right] {
                let color = metal(tile_color(light, sample(edge), y), shade);
                let x = rect.left() + edge * rect.width();
                mesh.colored_vertex(pos2(x, top), color);
                mesh.colored_vertex(pos2(x, top + bar_height), color);
            }
            mesh.add_triangle(index, index + 1, index + 2);
            mesh.add_triangle(index + 1, index + 2, index + 3);
        }
    }
    painter.add(Shape::mesh(mesh));
    // Köşeler zemin rengiyle yuvarlatılır.
    painter.rect_stroke(rect, 6.0, Stroke::new(3.0, ground), StrokeKind::Outside);
}

/// Işığı bir çubuğun gölgesiyle karıştırır; en parlak çubuk beyaza çalar.
fn metal(color: Color32, shade: f32) -> Color32 {
    let channels = [color.r(), color.g(), color.b()].map(|channel| f32::from(channel) / 255.0);
    let lit = channels.into_iter().fold(0.0, f32::max);
    // Koyu mavi gibi renkler de küçük karoda seçilsin diye taban biraz açılır.
    let lift = (0.16 + (shade - 0.8).max(0.0) * 1.5) * lit;
    let ground = theme::TILE_GROUND;
    let ground = [ground.r(), ground.g(), ground.b()].map(|channel| f32::from(channel) / 255.0);
    let mut mixed = [0.0; 3];
    for ((out, light), ground) in mixed.iter_mut().zip(channels).zip(ground) {
        *out = ((light + lift * (1.0 - light)) * shade).max(ground * (0.5 + shade * 0.5));
    }
    to_color(mixed)
}

fn tile_color(light: &Light<'_>, x: f32, y: f32) -> Color32 {
    let time = light.time.unwrap_or(STILL);
    let at_time = |time: f32| Light {
        time: Some(time),
        ..*light
    };
    let row = (y * 6.0) as usize;
    if let Pattern::Bounce(..) = light.pattern {
        // Bir gidiş geliş aşağı doğru akar: seken ışık zikzak çizer.
        let start = if light.time.is_some() { time } else { 0.0 };
        return at_time(start + y * 2.0 * CROSSING_SECONDS).at(x, 0.5, (0, 0));
    }
    let Pattern::Effect(effect, args) = light.pattern else {
        return light.at(x, y, (row, 1 + (x * 22.0) as usize));
    };
    match effect {
        Effect::None
        | Effect::Static
        | Effect::Wheel
        | Effect::On
        | Effect::Blinking
        | Effect::Pulsate => light.at(x, y, (0, 0)),
        Effect::Wave => light.at(y, 0.5, (0, 0)),
        // Aynı anda tek renk vardır: her çubuk grubu bir sonraki renktir.
        Effect::Spectrum => {
            let group = (y * 3.0).floor();
            at_time(time + group * 4.2).at(x, y, (0, 0))
        }
        // İki nefeslik süre: iki renkli nefeste ikisi de görünür.
        Effect::BreathSingle
        | Effect::BreathDual
        | Effect::BreathTriple
        | Effect::BreathMono
        | Effect::BreathRandom => {
            let start = if light.time.is_some() { time } else { 0.0 };
            at_time(start + y * 8.0).at(x, y, (0, 0))
        }
        Effect::Starlight | Effect::StarlightSingle | Effect::StarlightDual => {
            light.at(x, y, (row, 3 + (x * 8.0) as usize))
        }
        // Her sütun bir tuş: basıldığı an parlar, aşağı doğru söner.
        Effect::Reactive => {
            let column = (x * 8.0) as u32;
            let age = (y - noise(column + 3) * 0.5) / 0.6;
            let pressed = !column.is_multiple_of(3) && (0.0..1.0).contains(&age);
            let glow = if pressed { (1.0 - age).powi(2) } else { 0.0 };
            light.dim(scale(linear(args.color), glow))
        }
        Effect::Ripple | Effect::RippleRandom => {
            // Dururken halkanın tam açıldığı an gösterilir.
            let radius = light.time.map_or(0.34, |time| (time / 1.6).fract() * 0.75);
            let distance = (x - 0.5).hypot((y - 0.5) * 0.9);
            let ring = 1.0 - ((distance - radius) / 0.11).abs();
            let color = if effect == Effect::Ripple {
                linear(args.color)
            } else {
                rainbow(time * 0.2 + distance)
            };
            let center = 1.0 - distance / 0.1;
            light.dim(scale(color, ring.max(center).max(0.0)))
        }
    }
}

/// Sahne ile panel arasındaki şerit: cihazın o anki ışığı boydan boya.
pub fn copper_strip(painter: &Painter, rect: Rect, light: &Light<'_>) {
    const STEPS: usize = 96;
    let bar = rect.height() / COPPER.len() as f32;
    let mut mesh = Mesh::default();
    for (row, shade) in COPPER.iter().enumerate() {
        let top = rect.top() + row as f32 * bar;
        for step in 0..=STEPS {
            let along = step as f32 / STEPS as f32;
            let column = (along * 22.0).round() as usize;
            let color = unlit(light.at(along, 0.5, (2, column)));
            let shaded = Color32::from_rgb(
                (f32::from(color.r()) * shade) as u8,
                (f32::from(color.g()) * shade) as u8,
                (f32::from(color.b()) * shade) as u8,
            );
            let x = rect.left() + along * rect.width();
            let index = mesh.vertices.len() as u32;
            mesh.colored_vertex(pos2(x, top), shaded);
            mesh.colored_vertex(pos2(x, top + bar), shaded);
            if step > 0 {
                mesh.add_triangle(index - 2, index - 1, index);
                mesh.add_triangle(index - 1, index, index + 1);
            }
        }
    }
    painter.add(Shape::mesh(mesh));
}

/// Çizilmiş klavyede tuşların ekrandaki yerleri.
pub struct KeyboardArea {
    pub keys: Vec<Rect>,
    pub underglow: Rect,
}

/// Bundan küçük tuşta yazı okunmaz, çizilmez.
const MIN_LEGEND_UNIT: f32 = 20.0;

pub fn keyboard(
    painter: &Painter,
    area: Rect,
    keyboard: &Keyboard,
    light: &Light<'_>,
    underglow: bool,
) -> KeyboardArea {
    const PADDING: f32 = 0.35;
    let size = vec2(
        keyboard.width + PADDING * 2.0,
        keyboard.height + PADDING * 2.0,
    );
    // Alt şerit de sığsın.
    let unit = (area.width() / size.x).min(area.height() / (size.y + 0.5));
    let body = Rect::from_center_size(area.center() - vec2(0.0, unit * 0.2), size * unit);
    let radius = CornerRadius::same((unit * 0.26) as u8);

    let strip = Rect::from_min_size(
        body.left_bottom() + vec2(unit * 0.5, unit * 0.16),
        vec2(body.width() - unit, unit * 0.16),
    );
    if underglow {
        const STEPS: usize = 40;
        let width = strip.width() / STEPS as f32;
        for step in 0..STEPS {
            let along = (step as f32 + 0.5) / STEPS as f32;
            let piece = Rect::from_min_size(
                strip.min + vec2(step as f32 * width, 0.0),
                vec2(width + 0.5, strip.height()),
            );
            let color = light.at(along, 1.0, (6, step * 22 / STEPS));
            painter.rect_filled(piece, 0.0, unlit(color));
        }
    }
    painter.rect_filled(body, radius, theme::DEVICE_BODY);

    let origin = body.min + Vec2::splat(PADDING * unit);
    let gap = unit * 0.09;
    let keys = keyboard
        .keys
        .iter()
        .map(|key| {
            let rect = Rect::from_min_size(
                origin + vec2(key.x, key.y) * unit,
                vec2(key.width, key.height) * unit,
            )
            .shrink(gap * 0.5);
            let x = (key.x + key.width / 2.0) / keyboard.width;
            let y = (key.y + key.height / 2.0) / keyboard.height;
            let color = light.at(x, y, (key.row, key.column));
            // Işık tuşun altından taşar: önce ışık, üstüne tuş kapağı.
            painter.rect_filled(rect, unit * 0.14, unlit(color));
            let cap = rect.shrink(unit * 0.065);
            painter.rect_filled(cap, unit * 0.1, theme::KEY_CAP);
            let size = if key.label.chars().count() > 1 {
                unit * 0.27
            } else {
                unit * 0.36
            };
            let legend = blend(theme::KEY_LEGEND, color);
            if unit < MIN_LEGEND_UNIT {
                return rect;
            }
            // Renk dizgiye katılırsa her karede bütün yazılar baştan dizilir.
            let galley = painter.layout_no_wrap(
                key.label.to_owned(),
                FontId::new(size, theme::body()),
                Color32::PLACEHOLDER,
            );
            let corner = cap.center() - galley.size() / 2.0;
            painter.galley_with_override_text_color(corner, galley, legend);
            rect
        })
        .collect();
    KeyboardArea {
        keys,
        underglow: strip.expand2(vec2(0.0, unit * 0.12)),
    }
}

/// Yanmayan ışık siyah bir delik değil, sönük bir parça olarak görünür.
fn unlit(color: Color32) -> Color32 {
    let off = theme::LED_OFF;
    Color32::from_rgb(
        color.r().max(off.r()),
        color.g().max(off.g()),
        color.b().max(off.b()),
    )
}

/// Tuş yazısı ışığın açık tonudur; sönük ışıkta bile okunabilsin.
fn blend(dark: Color32, light: Color32) -> Color32 {
    let lit = light.r().max(light.g()).max(light.b());
    let mix = |dark: u8, light: u8| {
        dark.max((u16::from(light) * 3 / 5 + 102 * u16::from(lit) / 255) as u8)
    };
    Color32::from_rgb(
        mix(dark.r(), light.r()),
        mix(dark.g(), light.g()),
        mix(dark.b(), light.b()),
    )
}

/// Çizilen farenin eni boyuna oranı.
pub const MOUSE_ASPECT: f32 = 0.56;

/// Her parçası kendi ışığını gösteren fare.
pub fn mouse(painter: &Painter, area: Rect, device: &Device, selected: Zone, time: Option<f32>) {
    let has = |zone: Zone| device.zones.iter().any(|state| state.zone == zone);
    let color = |zone: Zone, x: f32, y: f32, cell: usize| {
        // "Tüm cihaz" seçiliyken verilen ışık bütün parçalara gider.
        let zone = if selected == Zone::Main || !has(zone) {
            Zone::Main
        } else {
            zone
        };
        let state = device
            .zones
            .iter()
            .find(|state| state.zone == zone)
            .or_else(|| device.zones.first());
        state.map_or(theme::LED_OFF, |state| {
            unlit(Light::of(state, None, time).at(x, y, (3, cell)))
        })
    };
    draw_mouse(painter, area, selected, &color);
}

/// Bütün parçaları tek bir ışığı paylaşan fare.
pub fn lit_mouse(painter: &Painter, area: Rect, light: &Light<'_>) {
    draw_mouse(painter, area, Zone::Main, &|_, x, y, cell| {
        unlit(light.at(x, y, (3, cell)))
    });
}

/// Üstten görünen, belli bir modele benzemeyen fare.
fn draw_mouse(
    painter: &Painter,
    area: Rect,
    selected: Zone,
    color: &dyn Fn(Zone, f32, f32, usize) -> Color32,
) {
    let height = (area.height() * 0.92).min(area.width() * 1.6);
    let width = height * MOUSE_ASPECT;
    let body = Rect::from_center_size(area.center(), vec2(width, height));

    // Kenar ışığı gövdenin çevresinde, gövdenin biraz dışından görünür.
    const POINTS: usize = 96;
    let outline = |grow: f32| -> Vec<Pos2> {
        (0..POINTS)
            .map(|index| mouse_edge(body.expand(grow), index as f32 / POINTS as f32))
            .collect()
    };
    let rim = outline(height * 0.018);
    for index in 0..POINTS {
        let next = (index + 1) % POINTS;
        let at = rim[index];
        let x = (at.x - body.left()) / body.width();
        let y = (at.y - body.top()) / body.height();
        let zone = if x < 0.5 { Zone::Left } else { Zone::Right };
        painter.line_segment(
            [at, rim[next]],
            Stroke::new(height * 0.018, color(zone, x, y, index / 4)),
        );
    }
    fill(painter, body.center(), &outline(0.0), theme::DEVICE_BODY);
    painter.add(Shape::closed_line(
        outline(-1.0),
        Stroke::new(1.5, theme::DEVICE_BODY),
    ));

    // Sol ve sağ düğmeyi ayıran çizgi, düğmelerin bittiği yer.
    let seam = Stroke::new((height * 0.006).max(1.0), theme::KEY_CAP);
    let split = body.top() + height * 0.44;
    painter.line_segment(
        [
            pos2(body.center().x, body.top() + height * 0.02),
            pos2(body.center().x, split),
        ],
        seam,
    );
    let arc: Vec<Pos2> = (0..=24)
        .map(|step| {
            let along = step as f32 / 24.0;
            let x = body.left() + width * (0.045 + along * 0.91);
            pos2(
                x,
                split - (along * TAU / 2.0).sin() * height * 0.03 + height * 0.03,
            )
        })
        .collect();
    painter.line(arc, seam);

    let wheel = Rect::from_center_size(
        pos2(body.center().x, body.top() + height * 0.2),
        vec2(width * 0.13, height * 0.15),
    );
    painter.rect_filled(
        wheel.expand(height * 0.012),
        height * 0.04,
        color(Zone::Scroll, 0.5, 0.2, 9),
    );
    painter.rect_filled(wheel, height * 0.03, theme::KEY_CAP);
    for step in 0..7 {
        let y = wheel.top() + wheel.height() * (step as f32 + 1.0) / 8.0;
        painter.hline(
            wheel.x_range().shrink(3.0),
            y,
            Stroke::new(1.5, theme::DEVICE_BODY),
        );
    }
    let button = Rect::from_center_size(
        pos2(body.center().x, body.top() + height * 0.34),
        vec2(width * 0.09, height * 0.045),
    );
    painter.rect_filled(button, height * 0.01, theme::KEY_CAP);

    // Işıklı logo yeri. Razer logosu bilerek çizilmez.
    let logo = pos2(body.center().x, body.top() + height * 0.74);
    let lit = color(Zone::Logo, 0.5, 0.74, 14);
    painter.circle_stroke(logo, width * 0.11, Stroke::new(height * 0.014, lit));
    painter.circle_filled(logo, width * 0.045, lit);

    if selected != Zone::Main {
        let target = match selected {
            Zone::Scroll => Some(wheel.expand(height * 0.035)),
            Zone::Logo => Some(Rect::from_center_size(logo, Vec2::splat(width * 0.36))),
            _ => None,
        };
        if let Some(target) = target {
            painter.rect_stroke(
                target,
                6.0,
                Stroke::new(2.0, theme::INK),
                StrokeKind::Outside,
            );
        }
    }
}

/// Farenin kenarında `turn` (0-1, saat yönünde) konumundaki nokta.
fn mouse_edge(body: Rect, turn: f32) -> Pos2 {
    let angle = turn * TAU;
    // Süper elips: dairesel uçlar, düz yanlar.
    let squash = |value: f32| value.signum() * value.abs().powf(0.74);
    let (x, y) = (squash(angle.sin()), -squash(angle.cos()));
    // Orta kısım başparmak için içeri çekilir, avuç içi geniştir.
    let waist = 1.0 - 0.08 * (-((y + 0.05) * 2.2).powi(2)).exp();
    let palm = 1.0 + 0.05 * y;
    pos2(
        body.center().x + x * waist * palm * body.width() * 0.48,
        body.center().y + y * body.height() * 0.5,
    )
}

fn fill(painter: &Painter, center: Pos2, edge: &[Pos2], color: Color32) {
    let mut mesh = Mesh::default();
    mesh.colored_vertex(center, color);
    for point in edge {
        mesh.colored_vertex(*point, color);
    }
    let count = edge.len() as u32;
    for index in 0..count {
        mesh.add_triangle(0, 1 + index, 1 + (index + 1) % count);
    }
    painter.add(Shape::mesh(mesh));
}

/// Klavye ve fare dışındaki cihazlar: kenarı ışıklı sade bir levha.
pub fn plate(painter: &Painter, area: Rect, light: &Light<'_>) {
    let size = vec2(area.width().min(area.height() * 1.7), area.height()) * 0.8;
    let body = Rect::from_center_size(area.center(), size);
    const STEPS: usize = 48;
    let width = body.width() / STEPS as f32;
    for step in 0..STEPS {
        let along = (step as f32 + 0.5) / STEPS as f32;
        for (y, edge) in [(0.0, body.top()), (1.0, body.bottom())] {
            painter.rect_filled(
                Rect::from_center_size(
                    pos2(body.left() + along * body.width(), edge),
                    vec2(width + 0.5, 10.0),
                ),
                0.0,
                unlit(light.at(along, y, (2, step / 2))),
            );
        }
    }
    painter.rect_filled(body.shrink2(vec2(0.0, 2.0)), 10.0, theme::DEVICE_BODY);
}

pub fn device_kind(device: &Device) -> Kind {
    match device.kind.as_str() {
        "keyboard" => Kind::Keyboard,
        "mouse" => Kind::Mouse,
        _ => Kind::Other,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Keyboard,
    Mouse,
    Other,
}

pub fn animation_time(tempo: Tempo) -> f32 {
    crate::desk::clock_now(tempo)
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: Rgb = Rgb([255, 0, 0]);
    const BLUE: Rgb = Rgb([0, 0, 255]);

    fn light(effect: Effect, direction: i32, brightness: f32, time: f32) -> Light<'static> {
        let args = EffectArgs {
            color: RED,
            color2: BLUE,
            color3: Rgb([0, 255, 0]),
            speed: 2,
            direction,
        };
        Light {
            pattern: Pattern::Effect(effect, args),
            brightness,
            time: Some(time),
            area: WHOLE,
        }
    }

    #[test]
    fn static_shows_the_chosen_color_and_brightness_dims_it() {
        assert_eq!(
            light(Effect::Static, 1, 1.0, 0.0).at(0.3, 0.3, (0, 0)),
            Color32::RED
        );
        let dim = light(Effect::Static, 1, 0.5, 0.0).at(0.3, 0.3, (0, 0));
        assert!(dim.r() > 0 && dim.r() < 255);
        assert_eq!(
            light(Effect::Static, 1, 0.0, 0.0).at(0.3, 0.3, (0, 0)),
            Color32::BLACK
        );
    }

    #[test]
    fn wave_moves_in_the_chosen_direction() {
        // Sağa giderken bir noktanın rengi bir an sonra onun sağında görünür.
        let now = light(Effect::Wave, 1, 1.0, 1.0).at(0.4, 0.5, (0, 0));
        let shift = 0.25 * 0.2 / 0.9;
        let right = light(Effect::Wave, 1, 1.0, 1.2).at(0.4 + shift, 0.5, (0, 0));
        let left = light(Effect::Wave, 2, 1.0, 1.2).at(0.4 - shift, 0.5, (0, 0));
        let start = light(Effect::Wave, 2, 1.0, 1.0).at(0.4, 0.5, (0, 0));
        let close = |a: Color32, b: Color32| {
            a.r().abs_diff(b.r()) < 4 && a.g().abs_diff(b.g()) < 4 && a.b().abs_diff(b.b()) < 4
        };
        assert!(close(now, right), "{now:?} {right:?}");
        assert!(close(start, left), "{start:?} {left:?}");
    }

    #[test]
    fn a_bouncing_light_reaches_both_ends_and_comes_back() {
        let brightest = |time: f32| {
            (0..=20)
                .map(|step| step as f32 / 20.0)
                .max_by(|a, b| {
                    let glow = |x| bounce(Track::ACROSS, x, 0.5, time);
                    glow(*a).total_cmp(&glow(*b))
                })
                .unwrap()
        };
        for (time, place) in [(0.0, 0.0), (0.9, 0.5), (1.8, 1.0), (2.7, 0.5), (3.6, 0.0)] {
            let found = brightest(time);
            assert!((found - place).abs() < 0.06, "{time} sn: {found}");
        }
    }

    #[test]
    fn single_color_effects_never_invent_another_color() {
        for effect in [
            Effect::BreathSingle,
            Effect::StarlightSingle,
            Effect::Reactive,
            Effect::Ripple,
        ] {
            for step in 0..400 {
                let time = step as f32 * 0.07;
                let color = light(effect, 1, 1.0, time).at(0.5, 0.5, (step % 6, step % 23));
                assert_eq!((color.g(), color.b()), (0, 0), "{effect:?}");
            }
        }
    }

    #[test]
    fn dual_effects_show_both_colors() {
        for effect in [Effect::BreathDual, Effect::StarlightDual] {
            let colors: Vec<_> = (0..400)
                .map(|step| light(effect, 1, 1.0, step as f32 * 0.07).at(0.5, 0.5, (1, step % 23)))
                .collect();
            assert!(colors.iter().any(|color| color.r() > 100), "{effect:?}");
            assert!(colors.iter().any(|color| color.b() > 100), "{effect:?}");
        }
    }
}
