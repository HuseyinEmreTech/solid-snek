//! Klavye ile farenin masadaki yerleri ve ikisine birden yayılan ışık.
//!
//! Ekrandaki çizim ile cihaza giden kareler aynı `Scene` üzerinden hesaplanır.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use eframe::egui::{Pos2, Rect, Vec2, pos2, vec2};
use serde::{Deserialize, Serialize};

use crate::daemon::{Client, Command, Device, Effect, EffectArgs, Snapshot, Zone, ZoneState};
use crate::keys::{FIRST_UNDERGLOW_ROW, Keyboard, config_dir, show, write_file};
use crate::lang::t;
use crate::preview::{ASPECT, Light, MOUSE_ASPECT, Pattern, Track};

/// Masanın en yakından görünen boyu; bütün ölçüler normal bir tuşun eni (19 mm) cinsindendir.
const SIZE: Vec2 = vec2(36.0, 14.6);
/// En uzaktan bakınca masa bunun iki katıdır.
const FARTHEST: u8 = 4;
/// Çizimin kenar payıyla birlikte klavyenin kapladığı yer.
const KEYBOARD: Vec2 = vec2(24.5, 7.5);
const MOUSE: Vec2 = vec2(4.1, 6.85);
const MOUSE_LENGTH: f32 = 6.3;
const FRAME: Duration = Duration::from_millis(33);
/// Yanıt vermeyen (örneğin uyuyan) cihaz bu süre boyunca yeniden denenmez. Her deneme öteki
/// cihazın ışığını da yarım saniye durdurduğu için aralık başarısızlıkta ikiye katlanır.
const RETRY: Duration = Duration::from_secs(2);
const LONGEST_RETRY: Duration = Duration::from_secs(16);

/// Işıkların faredeki yeri, donanımdaki sırayla: logo, tekerlek, sonra alt şerit.
/// shortcut: alt şeridin sol önden arkaya, oradan sağ öne gittiği Basilisk V3'ten alındı;
/// başka fare eklenirken modele göre ayrılmalı.
const MOUSE_LIGHTS: [Pos2; 11] = [
    pos2(0.5, 0.74),
    pos2(0.5, 0.2),
    pos2(0.08, 0.2),
    pos2(0.02, 0.4),
    pos2(0.03, 0.62),
    pos2(0.15, 0.88),
    pos2(0.5, 1.0),
    pos2(0.85, 0.88),
    pos2(0.97, 0.62),
    pos2(0.98, 0.4),
    pos2(0.92, 0.2),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Item {
    Keyboard,
    Mouse,
}

/// Ortak ışığın oynama hızı.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tempo {
    Slowest,
    Slow,
    #[default]
    Normal,
    Fast,
    Fastest,
}

impl Tempo {
    /// Saat kaç kat hızlı ilerler.
    pub fn factor(self) -> f64 {
        match self {
            Self::Slowest => 0.25,
            Self::Slow => 0.5,
            Self::Normal => 1.0,
            Self::Fast => 2.0,
            Self::Fastest => 4.0,
        }
    }
}

/// Cihazların orta noktaları.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Desk {
    keyboard: [f32; 2],
    mouse: [f32; 2],
    /// Sabit ışığın yerine seken ışık gösterilir.
    pub bounce: bool,
    /// Masaya ne kadar uzaktan bakıldığı; uzaklaştıkça cihazların çevresinde yer açılır.
    #[serde(default)]
    distance: u8,
    /// Işığın oynama hızı.
    #[serde(default)]
    pub tempo: Tempo,
}

impl Default for Desk {
    /// Fare klavyenin hemen sağında.
    fn default() -> Self {
        Self {
            keyboard: [15.4, 7.3],
            mouse: [30.8, 7.3],
            bounce: false,
            distance: 0,
            tempo: Tempo::Normal,
        }
    }
}

impl Desk {
    fn path() -> Result<PathBuf> {
        Ok(config_dir()?.join("desk.toml"))
    }

    /// Okunamayan ya da masaya sığmayan kayıt yerine varsayılan yerler kullanılır.
    pub fn load() -> Self {
        Self::path()
            .and_then(|path| Ok(std::fs::read_to_string(path)?))
            .map(|text| Self::parse(&text))
            .unwrap_or_default()
    }

    fn parse(text: &str) -> Self {
        toml::from_str(text)
            .ok()
            .filter(Self::fits)
            .unwrap_or_default()
    }

    pub fn save(&self) -> Result<()> {
        let path = Self::path()?;
        write_file(&path, self).with_context(|| {
            t(
                "cihazların yeri kaydedilemedi: ",
                "could not save device positions: ",
            )
            .to_owned()
                + &show(&path)
        })
    }

    pub fn size(&self) -> Vec2 {
        SIZE * (1.0 + f32::from(self.distance) / f32::from(FARTHEST))
    }

    /// Bir adım uzaktan bakılan masa; daha uzağı yoksa boş.
    pub fn farther(&self) -> Option<Self> {
        (self.distance < FARTHEST).then(|| self.seen_from(self.distance + 1))?
    }

    /// Bir adım yakından bakılan masa; cihazlar aralarındaki uzaklıkla sığmıyorsa boş.
    pub fn closer(&self) -> Option<Self> {
        self.seen_from(self.distance.checked_sub(1)?)
    }

    /// Cihazlar birbirine göre yerini korur, gerekirse birlikte içeri kayar.
    fn seen_from(&self, distance: u8) -> Option<Self> {
        let mut desk = Self { distance, ..*self };
        let both = self.rect(Item::Keyboard).union(self.rect(Item::Mouse));
        let least = -both.min.to_vec2();
        let most = desk.size() - both.max.to_vec2();
        let by = ((desk.size() - self.size()) / 2.0).max(least).min(most);
        for place in [&mut desk.keyboard, &mut desk.mouse] {
            place[0] += by.x;
            place[1] += by.y;
        }
        desk.fits().then_some(desk)
    }

    /// Cihazın çizimiyle birlikte kapladığı alan.
    pub fn rect(&self, item: Item) -> Rect {
        let ([x, y], size) = match item {
            Item::Keyboard => (self.keyboard, KEYBOARD),
            Item::Mouse => (self.mouse, MOUSE),
        };
        Rect::from_center_size(pos2(x, y), size)
    }

    fn fits(&self) -> bool {
        let [keyboard, mouse] = [Item::Keyboard, Item::Mouse].map(|item| self.rect(item));
        let desk = Rect::from_min_size(Pos2::ZERO, self.size());
        // Kayan nokta payı: kenara dayanmış cihaz da sığmış sayılır.
        let inside = |rect: Rect| desk.expand(0.01).contains_rect(rect);
        self.distance <= FARTHEST
            && inside(keyboard)
            && inside(mouse)
            && !keyboard.shrink(0.01).intersects(mouse.shrink(0.01))
    }

    /// Cihazı kaydırır. Masadan çıkmaz, ötekinin üstüne binmez: varılacak yer boşsa oraya geçer,
    /// doluysa engelin yanından kayar.
    pub fn shift(&mut self, item: Item, by: Vec2) {
        let rect = self.rect(item);
        let least = -rect.min.to_vec2();
        let most = self.size() - rect.max.to_vec2();
        let by = by.clamp(least.min(Vec2::ZERO), most.max(Vec2::ZERO));
        for step in [by, vec2(by.x, 0.0), vec2(0.0, by.y)] {
            let mut moved = *self;
            let place = match item {
                Item::Keyboard => &mut moved.keyboard,
                Item::Mouse => &mut moved.mouse,
            };
            place[0] += step.x;
            place[1] += step.y;
            if moved.fits() {
                *self = moved;
                if step == by {
                    return;
                }
            }
        }
    }
}

/// Işığı birlikte gösterebilen ilk klavye ve ilk farenin `devices` içindeki yerleri.
/// shortcut: ikinci bir klavye ya da fare masaya girmez, çoklu kurulum istenirse genişletilir.
pub fn pair(snapshot: &Snapshot) -> Option<(usize, usize)> {
    if !snapshot.sync_effects {
        return None;
    }
    let find = |wanted: &dyn Fn(&Device) -> bool| snapshot.devices.iter().position(wanted);
    let lit = |device: &Device| {
        device.frames && device.zones.iter().any(|state| state.zone == Zone::Main)
    };
    let keyboard = find(&|device| {
        // Elle boyanan tuşlar yalnızca klavyeye aittir.
        lit(device) && device.keys.as_ref().is_some_and(|keys| !keys.active)
    })?;
    let mouse = find(&|device| lit(device) && device.name.starts_with("Razer Cobra Pro"))?;
    Some((keyboard, mouse))
}

/// İki cihaza birden yayılan ışığın bir andan bağımsız tanımı.
#[derive(Debug, Clone, PartialEq)]
pub struct Scene {
    pub keyboard: String,
    pub mouse: String,
    layout: Option<String>,
    /// Klavyenin ışık tablosunun satır ve sütun sayısı.
    size: (usize, usize),
    effect: Effect,
    args: EffectArgs,
    desk: Desk,
}

impl Scene {
    pub fn new(snapshot: &Snapshot, desk: Desk) -> Option<Self> {
        let (keyboard, mouse) = pair(snapshot)?;
        let (keyboard, mouse) = (&snapshot.devices[keyboard], &snapshot.devices[mouse]);
        let state = keyboard.zones.iter().find(|s| s.zone == Zone::Main)?;
        let rows = &keyboard.keys.as_ref()?.rows;
        Some(Self {
            keyboard: keyboard.serial.clone(),
            mouse: mouse.serial.clone(),
            layout: keyboard.layout.clone(),
            size: (rows.len(), rows.first()?.len()),
            effect: state.current?,
            args: state.args,
            desk,
        })
    }

    pub fn bounces(&self) -> bool {
        self.desk.bounce && self.effect == Effect::Static
    }

    /// Durağan ışık zaten iki cihazda aynıdır. Tepkili efektler tuşa basılınca çalıştığı için
    /// donanıma bırakılır.
    pub fn needs_frames(&self) -> bool {
        self.bounces()
            || !matches!(
                self.effect,
                Effect::None
                    | Effect::Static
                    | Effect::On
                    | Effect::Reactive
                    | Effect::Ripple
                    | Effect::RippleRandom
            )
    }

    /// Klavyenin ve farenin payına düşen ışık.
    pub fn lights(&self, brightness: f32, time: Option<f32>) -> [Light<'static>; 2] {
        let keyboard = Rect::from_center_size(self.desk.keyboard.into(), KEYBOARD);
        let mouse = Rect::from_center_size(
            self.desk.mouse.into(),
            vec2(MOUSE_LENGTH * MOUSE_ASPECT, MOUSE_LENGTH),
        );
        // Efekt en soldaki ışıktan en sağdakine uzanır; dikeyde ölçek aynı kalır.
        let all = keyboard.union(mouse);
        let place = |point: Pos2| {
            pos2(
                (point.x - all.left()) / all.width(),
                (point.y - all.center().y) / all.width() * ASPECT + 0.5,
            )
        };
        let axis = (mouse.center() - keyboard.center()).normalized();
        let ends = [keyboard, mouse].map(|rect| {
            let middle = (rect.center() - pos2(all.left(), all.center().y)).dot(axis);
            let reach = (rect.size() * axis.abs()).dot(Vec2::splat(0.5));
            [middle - reach, middle + reach].map(|end| end / all.width())
        });
        let pattern = if self.bounces() {
            let track = Track {
                axis,
                from: ends[0][0].min(ends[1][0]),
                to: ends[0][1].max(ends[1][1]),
            };
            Pattern::Bounce(self.args.color, track)
        } else {
            Pattern::Effect(self.effect, self.args)
        };
        [keyboard, mouse].map(|rect| Light {
            pattern,
            brightness,
            time,
            area: Rect::from_min_max(place(rect.min), place(rect.max)),
        })
    }
}

/// Bir sahnenin cihazlara gönderilen kareleri.
struct Frames {
    scene: Scene,
    keyboard: Keyboard,
}

impl Frames {
    fn new(scene: Scene) -> Self {
        let keyboard = Keyboard::new(scene.layout.as_deref(), true);
        Self { scene, keyboard }
    }

    /// Klavyenin ve farenin `setKeyRow` verisi. Parlaklığı donanım kendisi uygular.
    fn at(&self, time: f32) -> [Vec<u8>; 2] {
        let [keyboard, mouse] = self.scene.lights(1.0, Some(time));
        let (rows, columns) = self.scene.size;
        let mut cells = vec![vec![[0; 3]; columns]; rows];
        let color = |light: &Light<'_>, x: f32, y: f32, cell: (usize, usize)| {
            let [r, g, b, _] = light.at(x, y, cell).to_array();
            [r, g, b]
        };
        for key in &self.keyboard.keys {
            if let Some(cell) = cells.get_mut(key.row).and_then(|r| r.get_mut(key.column)) {
                let x = (key.x + key.width / 2.0) / self.keyboard.width;
                let y = (key.y + key.height / 2.0) / self.keyboard.height;
                *cell = color(&keyboard, x, y, (key.row, key.column));
            }
        }
        for (row, cells) in cells.iter_mut().enumerate().skip(FIRST_UNDERGLOW_ROW) {
            for (column, cell) in cells.iter_mut().enumerate() {
                let along = column as f32 / (columns - 1).max(1) as f32;
                *cell = color(&keyboard, along, 1.0, (row, column));
            }
        }
        let mouse_row: Vec<_> = MOUSE_LIGHTS
            .iter()
            .enumerate()
            .map(|(index, place)| color(&mouse, place.x, place.y, (3, index)))
            .collect();
        [payload(&cells), payload(&[mouse_row])]
    }
}

/// Satır numarası, ilk ve son sütun, sonra renkler; satırlar art arda.
fn payload(rows: &[Vec<[u8; 3]>]) -> Vec<u8> {
    let mut bytes = Vec::new();
    for (row, cells) in rows.iter().enumerate() {
        // Işık tabloları en çok 8 satır, 23 sütundur.
        bytes.extend([row as u8, 0, cells.len().saturating_sub(1) as u8]);
        bytes.extend(cells.iter().flatten());
    }
    bytes
}

pub enum Show {
    /// Oynat; saat mutlak olduğu için iki süreç aynı anda aynı kareyi gösterir.
    Play { scene: Box<Scene> },
    /// Kareleri kes; cihazlara dokunma.
    Stop,
    /// Kanal kapansa da bu süre kadar oynat; arka plan süreci o sırada devralır.
    Linger(Duration),
    /// Dur ve cihazların kendi efektlerini geri ver.
    Rest(Vec<Command>),
}

/// Saat mutlak: Unix zamanının hıza göre ölçeklenip saatte bir başa dönen saniyesi.
pub fn clock_now(tempo: Tempo) -> f32 {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |elapsed| elapsed.as_secs_f64());
    clock(seconds * tempo.factor())
}

/// `f32` uzun sürede de akıcı kalsın diye saatte bir başa döner.
pub fn clock(seconds: f64) -> f32 {
    (seconds % 3600.0) as f32
}

/// Oynayan ortak ışık durunca cihazları kendi efektlerine döndüren komutlar.
pub fn own_effects(scene: &Scene, snapshot: &Snapshot) -> Vec<Command> {
    // Eşitleme açıksa son komut ötekine de gider: belirleyici olan klavye sonda.
    [&scene.mouse, &scene.keyboard]
        .into_iter()
        .filter_map(|serial| snapshot.devices.iter().find(|d| &d.serial == serial))
        .filter_map(|device| match &device.keys {
            Some(keys) if keys.active => Some(Command::Keys {
                serial: device.serial.clone(),
                colors: keys.clone(),
            }),
            _ => {
                let state = device.zones.iter().find(|s| s.zone == Zone::Main)?;
                state.current.map(|_| effect_command(&device.serial, state))
            }
        })
        .collect()
}

pub fn effect_command(serial: &str, state: &ZoneState) -> Command {
    Command::Effect {
        serial: serial.to_owned(),
        zone: state.zone,
        effect: state.current.unwrap_or(Effect::Static),
        args: state.args,
    }
}

struct Lane {
    /// Uygulama komutu kablosuz farede kare hızını yarıya indirir; orada her kareyle gitmez.
    always_apply: bool,
    retry_at: Instant,
    retry: Duration,
    sent: u32,
}

impl Lane {
    fn new(always_apply: bool) -> Self {
        Self {
            always_apply,
            retry_at: Instant::now(),
            retry: RETRY,
            sent: 0,
        }
    }

    fn send(&mut self, client: &Client, serial: &str, rows: &Vec<u8>) {
        if Instant::now() < self.retry_at {
            return;
        }
        // Efekt yeni değişmişken ve arada bir (cihaz uyanmış olabilir) yine de gönderilir.
        let apply = self.always_apply || self.sent < 20 || self.sent.is_multiple_of(40);
        match client.frame(serial, rows, apply) {
            // Uyuyan cihaz uygulama komutu olmayan kareyi kabul eder; uyanık sayılmaz.
            Ok(()) => {
                self.sent = self.sent.wrapping_add(1);
                if apply {
                    self.retry = RETRY;
                }
            }
            Err(_) => {
                self.retry_at = Instant::now() + self.retry;
                self.retry = (self.retry * 2).min(LONGEST_RETRY);
                self.sent = 0;
            }
        }
    }
}

/// Işık karelerini gönderen iş parçacığı. Kanal kapanınca biter.
pub fn play(shows: &Receiver<Show>) {
    // Servis pencere açıldıktan sonra kurulabilir ya da onarılabilir.
    let mut pending = Vec::new();
    let client = loop {
        match Client::connect() {
            Ok(client) => break client,
            Err(_) => match shows.recv() {
                Ok(show) => pending.push(show),
                Err(_) => return,
            },
        }
    };
    let mut playing: Option<Frames> = None;
    let mut until: Option<Instant> = None;
    let mut lanes = [Lane::new(true), Lane::new(false)];
    loop {
        let next = if !pending.is_empty() {
            None
        } else if playing.is_some() {
            match shows.try_recv() {
                Ok(show) => Some(show),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected)
                    if until.is_some_and(|end| Instant::now() < end) =>
                {
                    None
                }
                Err(TryRecvError::Disconnected) => return,
            }
        } else {
            match shows.recv() {
                Ok(show) => Some(show),
                Err(_) => return,
            }
        };
        for show in pending.drain(..).chain(next).chain(shows.try_iter()) {
            match show {
                Show::Play { scene } => {
                    playing = Some(Frames::new(*scene));
                    lanes = [Lane::new(true), Lane::new(false)];
                }
                Show::Stop => playing = None,
                Show::Linger(time) => until = Some(Instant::now() + time),
                Show::Rest(commands) => {
                    playing = None;
                    for command in commands {
                        if let Err(error) = client.run(&command) {
                            eprintln!("{error:#}");
                        }
                    }
                }
            }
        }
        if let Some(frames) = &playing {
            let start = Instant::now();
            let rows = frames.at(clock_now(frames.scene.desk.tempo));
            let serials = [&frames.scene.keyboard, &frames.scene.mouse];
            for ((lane, serial), rows) in lanes.iter_mut().zip(serials).zip(&rows) {
                lane.send(&client, serial, rows);
            }
            std::thread::sleep(FRAME.saturating_sub(start.elapsed()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::daemon::Rgb;

    const RED: Rgb = Rgb([255, 0, 0]);

    fn scene(effect: Effect, desk: Desk) -> Scene {
        Scene {
            keyboard: "KB1".into(),
            mouse: "PM1".into(),
            layout: Some("tr_TR".into()),
            size: (8, 23),
            effect,
            args: EffectArgs {
                color: RED,
                ..EffectArgs::default()
            },
            desk,
        }
    }

    /// Bir karedeki en parlak ışığın kırmızısı.
    fn brightest(rows: &[u8]) -> u8 {
        rows.chunks(3).skip(1).map(|c| c[0]).max().unwrap()
    }

    #[test]
    fn a_device_stays_on_the_desk_and_off_the_other_one() {
        let mut desk = Desk::default();
        desk.shift(Item::Mouse, vec2(100.0, -100.0));
        assert!((desk.rect(Item::Mouse).right() - SIZE.x).abs() < 0.01);
        assert!(desk.rect(Item::Mouse).top().abs() < 0.01);
        // Klavyenin üstüne gitmez ama yukarı kaymaya devam eder.
        let before = desk;
        desk.shift(Item::Mouse, vec2(-10.0, 1.0));
        assert_eq!(desk.mouse[0], before.mouse[0]);
        assert!(desk.mouse[1] > before.mouse[1]);
        assert!(desk.fits());
    }

    #[test]
    fn a_device_dragged_past_the_other_one_lands_on_its_far_side() {
        let mut desk = Desk::default().farther().unwrap();
        desk.shift(Item::Keyboard, vec2(3.0, 0.0));
        let keyboard = desk.rect(Item::Keyboard);
        // Klavyenin ortası dolu, solu boş.
        let mouse = desk.rect(Item::Mouse).center().x;
        desk.shift(Item::Mouse, vec2(keyboard.center().x - mouse, 0.0));
        assert!(desk.rect(Item::Mouse).left() > keyboard.center().x);
        desk.shift(Item::Mouse, vec2(-100.0, 0.0));
        assert!(desk.rect(Item::Mouse).right() < keyboard.left());
    }

    #[test]
    fn looking_from_farther_makes_room_and_keeps_the_devices_together() {
        let gap =
            |desk: &Desk| desk.rect(Item::Mouse).center() - desk.rect(Item::Keyboard).center();
        let near = Desk::default();
        assert!(near.closer().is_none());
        let mut far = near;
        while let Some(next) = far.farther() {
            assert!((gap(&next) - gap(&near)).length() < 0.01);
            far = next;
        }
        assert_eq!(far.size(), SIZE * 2.0);
        // Köşeye itilen cihazlar yaklaşınca içeri kayar.
        far.shift(Item::Mouse, vec2(20.0, 10.0));
        far.shift(Item::Keyboard, vec2(20.0, 10.0));
        assert!((gap(&far) - gap(&near)).length() < 0.01);
        while let Some(next) = far.closer() {
            assert!(next.fits());
            far = next;
        }
        assert_eq!(far.size(), SIZE);
        // Aralarındaki uzaklık yakından sığmıyorsa yaklaşılmaz.
        let mut apart = Desk::default().farther().unwrap();
        apart.shift(Item::Keyboard, vec2(-100.0, 0.0));
        apart.shift(Item::Mouse, vec2(100.0, 0.0));
        assert!(apart.closer().is_none());
    }

    #[test]
    fn a_broken_file_falls_back_to_the_default_places() {
        for bad in [
            "",
            "keyboard = 3",
            "keyboard = [nan, 7.0]\nmouse = [30.0, 7.0]\nbounce = false",
            // Üst üste.
            "keyboard = [15.0, 7.3]\nmouse = [15.0, 7.3]\nbounce = false",
        ] {
            assert_eq!(Desk::parse(bad), Desk::default(), "{bad}");
        }
        let moved = Desk {
            mouse: [33.0, 5.0],
            ..Desk::default()
        };
        assert_eq!(Desk::parse(&toml::to_string(&moved).unwrap()), moved);
    }

    #[test]
    fn frames_carry_every_row_in_the_format_the_driver_reads() {
        let [keyboard, mouse] = Frames::new(scene(Effect::Wave, Desk::default())).at(1.0);
        assert_eq!(keyboard.len(), 8 * (3 + 23 * 3));
        for row in 0..8 {
            assert_eq!(keyboard[row * 72..][..3], [row as u8, 0, 22]);
        }
        assert_eq!(mouse.len(), 3 + 11 * 3);
        assert_eq!(mouse[..3], [0, 0, 10]);
    }

    #[test]
    fn a_bounce_leaves_one_device_and_arrives_at_the_other() {
        for (keyboard, mouse) in [([15.4, 7.3], [33.0, 7.3]), ([20.0, 7.3], [2.2, 7.3])] {
            let desk = Desk {
                keyboard,
                mouse,
                bounce: true,
                ..Desk::default()
            };
            assert!(desk.fits(), "{desk:?}");
            let frames = Frames::new(scene(Effect::Static, desk));
            let [keyboard, mouse] = frames.at(0.0).map(|rows| brightest(&rows));
            assert!(keyboard > 150 && mouse < 40, "{keyboard} {mouse}");
            let [keyboard, mouse] = frames.at(1.8).map(|rows| brightest(&rows));
            assert!(mouse > 150 && keyboard < 100, "{keyboard} {mouse}");
        }
    }

    #[test]
    fn a_wave_continues_from_the_keyboard_to_the_mouse() {
        let hue_at = |light: &Light<'_>, x| light.at(x, 0.5, (0, 0));
        let [keyboard, mouse] = scene(Effect::Wave, Desk::default()).lights(1.0, Some(0.0));
        assert!(keyboard.area.right() < mouse.area.left());
        assert_ne!(hue_at(&keyboard, 1.0), hue_at(&mouse, 0.5));
        // Fare klavyenin altındaysa aynı hizadaki ışıklar aynı renktir.
        let below = Desk {
            keyboard: [15.4, 3.75],
            mouse: [15.4, 11.0],
            ..Desk::default()
        };
        assert!(below.fits());
        let [keyboard, mouse] = scene(Effect::Wave, below).lights(1.0, Some(0.0));
        assert_eq!(hue_at(&keyboard, 0.5), hue_at(&mouse, 0.5));
    }

    #[test]
    fn an_old_file_has_normal_tempo_and_fast_survives_a_round_trip() {
        let old = "keyboard = [15.4, 7.3]\nmouse = [30.8, 7.3]\nbounce = false";
        assert_eq!(Desk::parse(old).tempo, Tempo::Normal);
        let fast = Desk {
            tempo: Tempo::Fast,
            ..Desk::default()
        };
        let saved = toml::to_string(&fast).unwrap();
        assert!(saved.contains("tempo = \"fast\""), "{saved}");
        assert_eq!(Desk::parse(&saved), fast);
    }

    #[test]
    fn tempo_scales_the_clock_before_the_hourly_wrap() {
        let at = |seconds: f64, tempo: Tempo| clock(seconds * tempo.factor());
        let now = 12345.678;
        assert_eq!(at(now, Tempo::Normal), clock(now));
        let start = 1234.5;
        let elapsed = 10.0;
        let normal = at(start + elapsed, Tempo::Normal) - at(start, Tempo::Normal);
        let fast = at(start + elapsed, Tempo::Fast) - at(start, Tempo::Fast);
        assert!((fast - 2.0 * normal).abs() < 1e-3, "{normal} {fast}");
        // Hız, saatte bir başa dönmeden önce uygulanır.
        let wrapped = at(3600.0 / 0.25 - 1.0, Tempo::Slowest);
        assert!(wrapped > 3599.0, "{wrapped}");
    }

    #[test]
    fn only_moving_light_is_streamed() {
        let still = Desk::default();
        let bounce = Desk {
            bounce: true,
            ..still
        };
        assert!(scene(Effect::Wave, still).needs_frames());
        assert!(!scene(Effect::Static, still).needs_frames());
        assert!(scene(Effect::Static, bounce).needs_frames());
        assert!(!scene(Effect::None, bounce).needs_frames());
        assert!(!scene(Effect::Reactive, bounce).needs_frames());
    }
}
