//! egui penceresi. D-Bus çağrıları ayrı iş parçacığında yapılır ki pencere donmasın.

mod performance;
mod widgets;

use std::collections::HashMap;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError, channel};
use std::time::Duration;

use anyhow::{Result, anyhow};
use eframe::egui::{self, Frame, Id, Margin, Panel, Rect, RichText, Sense, Slider, Ui, vec2};

use crate::daemon::{
    Battery, Client, Command, DaemonMissing, Device, Effect, EffectArgs, Rgb, Settings, Snapshot,
    Zone, ZoneState,
};
use crate::keys::{KeyColors, Keyboard};
use crate::lang::t;
use crate::preview::{self, Kind, Light, Pattern};
use crate::{pairing, theme};
use widgets::{chip, color_field, focus_ring, primary, rail_item, slider, switch, tab, tile};

const REFRESH_INTERVAL: Duration = Duration::from_secs(30);
const FRAME: Duration = Duration::from_millis(33);
const MARGIN: i8 = 40;
const TILE_GAP: f32 = 10.0;
const TILE_WIDTH: std::ops::RangeInclusive<f32> = 68.0..=132.0;

/// Cihazlar eşleşmeyi bildirmez; bilinen tek şey komutların kabul edildiğidir.
pub fn pair_sent() -> &'static str {
    t(
        "Komutlar gönderildi. Kabloyu çıkar, kulaklığı kapatıp aç: bağlanırsa eşleştirme tamamdır.",
        "Commands sent. Unplug the cable and turn the headset off and on: if it connects, pairing worked.",
    )
}

#[derive(Debug, Clone)]
enum Trouble {
    NoDaemon,
    Other(String),
}

struct Update {
    state: Result<Snapshot, Trouble>,
    /// Nari alıcısı takılı mı.
    nari: bool,
    /// Bu güncellemeden önce çalıştırılan komutların sayısı ve varsa ilk hata.
    commands: usize,
    error: Option<String>,
}

pub fn run() -> Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_app_id("solid-snek")
            .with_inner_size([1180.0, 760.0])
            .with_min_inner_size([900.0, 620.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Solid Snek",
        options,
        Box::new(|cc| {
            let (command_tx, command_rx) = channel();
            let (update_tx, update_rx) = channel();
            let ctx = cc.egui_ctx.clone();
            std::thread::spawn(move || worker(&command_rx, &update_tx, &ctx));
            let motion = Client::connect().map_or(true, |client| client.animations_enabled());
            Ok(Box::new(App::new(
                &cc.egui_ctx,
                command_tx,
                update_rx,
                motion,
            )))
        }),
    )
    .map_err(|error| {
        anyhow!(
            "{}: {error}",
            t("pencere açılamadı", "could not open window")
        )
    })
}

fn worker(commands: &Receiver<Command>, updates: &Sender<Update>, ctx: &egui::Context) {
    let mut done = 0;
    let mut error = None;
    loop {
        let client = Client::connect();
        let state = match &client {
            Ok(client) => client.snapshot(),
            Err(error) => Err(anyhow!("{error:#}")),
        }
        .map_err(|error| {
            if error.is::<DaemonMissing>() {
                Trouble::NoDaemon
            } else {
                Trouble::Other(format!("{error:#}"))
            }
        });
        let update = Update {
            state,
            nari: pairing::dongle_present(),
            commands: std::mem::take(&mut done),
            error: error.take(),
        };
        if updates.send(update).is_err() {
            return;
        }
        ctx.request_repaint();

        let first = match commands.recv_timeout(REFRESH_INTERVAL) {
            Ok(command) => command,
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        // Arka arkaya gelen komutlar tek yenilemeyle biter.
        for command in std::iter::once(first).chain(commands.try_iter()) {
            done += 1;
            let result = match &client {
                Ok(client) => client.run(&command).map_err(|error| format!("{error:#}")),
                Err(error) => Err(format!("{error:#}")),
            };
            if let Err(message) = result {
                error.get_or_insert(message);
            }
        }
    }
}

enum Pairing {
    Idle,
    Running(Receiver<Result<(), String>>),
    Finished(Result<(), String>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Light,
    Performance,
}

/// Kullanıcının gördüğü efekt; renk sayısı gibi türevleri tek karoda toplanır.
struct Family {
    name: (&'static str, &'static str),
    /// İlki, karoya basılınca seçilendir.
    effects: &'static [Effect],
}

const FAMILIES: [Family; 9] = [
    Family {
        name: ("Sabit", "Static"),
        effects: &[Effect::Static],
    },
    Family {
        name: ("Dalga", "Wave"),
        effects: &[Effect::Wave],
    },
    Family {
        name: ("Çark", "Wheel"),
        effects: &[Effect::Wheel],
    },
    Family {
        name: ("Spektrum", "Spectrum"),
        effects: &[Effect::Spectrum],
    },
    Family {
        name: ("Nefes", "Breathing"),
        effects: &[
            Effect::BreathSingle,
            Effect::BreathDual,
            Effect::BreathRandom,
        ],
    },
    Family {
        name: ("Yıldız", "Starlight"),
        effects: &[
            Effect::StarlightSingle,
            Effect::StarlightDual,
            Effect::Starlight,
        ],
    },
    Family {
        name: ("Tepkili", "Reactive"),
        effects: &[Effect::Reactive],
    },
    Family {
        name: ("Dalgacık", "Ripple"),
        effects: &[Effect::Ripple, Effect::RippleRandom],
    },
    Family {
        name: ("Kapalı", "Off"),
        effects: &[Effect::None],
    },
];

struct App {
    commands: Sender<Command>,
    updates: Receiver<Update>,
    /// İlk yanıt gelene kadar `None`.
    state: Option<Result<Snapshot, Trouble>>,
    nari: bool,
    /// Yanıtı beklenen komut sayısı. Beklerken gelen eski durum ekrandakini ezmez.
    waiting: usize,
    /// Fare düğmesi bırakılınca gönderilecekler.
    pending: Vec<Command>,
    command_error: Option<String>,
    selected: Option<String>,
    zones: HashMap<String, Zone>,
    tab: Tab,
    brush: Rgb,
    pairing: Pairing,
    pairing_open: bool,
    motion: bool,
    focused: bool,
    /// Daemon unuttuğu için tuş renkleri açılışta bir kez geri gönderilir.
    keys_restored: bool,
}

impl App {
    fn new(
        ctx: &egui::Context,
        commands: Sender<Command>,
        updates: Receiver<Update>,
        motion: bool,
    ) -> Self {
        theme::install(ctx);
        Self {
            commands,
            updates,
            state: None,
            nari: false,
            waiting: 0,
            pending: Vec::new(),
            command_error: None,
            selected: None,
            zones: HashMap::new(),
            tab: Tab::Light,
            brush: Rgb([0xFF, 0x2E, 0x63]),
            pairing: Pairing::Idle,
            pairing_open: false,
            motion,
            focused: true,
            keys_restored: false,
        }
    }

    fn receive(&mut self, ctx: &egui::Context) {
        for update in self.updates.try_iter() {
            self.waiting = self.waiting.saturating_sub(update.commands);
            self.nari = update.nari;
            if update.commands > 0 {
                self.command_error = update.error;
            }
            // Sürüklenen ya da henüz gönderilen değer altından değişmesin.
            let busy = self.waiting > 0
                || !self.pending.is_empty()
                || ctx.input(|input| input.pointer.any_down());
            if !busy || self.state.is_none() || update.state.is_err() {
                self.state = Some(update.state);
            }
        }
        if !self.keys_restored
            && let Some(Ok(snapshot)) = &self.state
        {
            self.keys_restored = true;
            for device in &snapshot.devices {
                if let Some(colors) = device.keys.as_ref().filter(|keys| keys.active) {
                    self.pending.push(Command::Keys {
                        serial: device.serial.clone(),
                        colors: colors.clone(),
                    });
                }
            }
        }
        let focused = ctx.input(|input| input.focused);
        if focused && !self.focused {
            self.pending.push(Command::Refresh);
        }
        self.focused = focused;
    }

    /// Kaydırıcı ya da renk sürüklenirken yalnızca son hâli gönderilir.
    fn flush(&mut self, ctx: &egui::Context) {
        if ctx.input(|input| input.pointer.any_down()) {
            return;
        }
        for command in self.pending.drain(..) {
            if self.commands.send(command).is_err() {
                self.command_error = Some(
                    t(
                        "arka plan işi durdu, uygulamayı yeniden aç",
                        "the background task stopped, restart the app",
                    )
                    .into(),
                );
                break;
            }
            self.waiting += 1;
        }
    }

    fn queue(&mut self, command: Command) {
        let same = std::mem::discriminant(&command);
        self.pending
            .retain(|waiting| std::mem::discriminant(waiting) != same);
        self.pending.push(command);
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.receive(&ctx);
        self.receive_pairing();
        // Sayfalar hem duruma hem uygulamaya yazdığı için durum geçici olarak dışarı alınır.
        let mut state = self.state.take();

        Panel::left("rail")
            .exact_size(if ui.available_width() < 1000.0 {
                212.0
            } else {
                248.0
            })
            .resizable(false)
            .show_separator_line(false)
            .frame(
                Frame::new()
                    .fill(theme::RAIL)
                    .inner_margin(Margin::symmetric(16, 24)),
            )
            .show(ui, |ui| self.rail(ui, &mut state));

        egui::CentralPanel::default()
            .frame(Frame::new().fill(theme::GROUND))
            .show(ui, |ui| match &mut state {
                _ if self.pairing_open => self.pairing_page(ui),
                None => message_page(
                    ui,
                    t("Cihazlar okunuyor", "Reading devices"),
                    t(
                        "Işık servisinden yanıt bekleniyor.",
                        "Waiting for the lighting service.",
                    ),
                    |_| {},
                ),
                Some(Err(trouble)) => self.trouble_page(ui, trouble),
                Some(Ok(snapshot)) => self.device_page(ui, snapshot),
            });

        if self.state.is_none() {
            self.state = state;
        }
        self.flush(&ctx);
    }
}

impl App {
    fn rail(&mut self, ui: &mut Ui, state: &mut Option<Result<Snapshot, Trouble>>) {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.add_space(12.0);
            ui.label(RichText::new("Solid Snek").font(theme::display(23.0)));
        });
        ui.add_space(22.0);
        ui.spacing_mut().item_spacing.y = 6.0;

        let mut sync = None;
        if let Some(Ok(snapshot)) = state {
            if !snapshot
                .devices
                .iter()
                .any(|device| Some(&device.serial) == self.selected.as_ref())
            {
                self.selected = snapshot.devices.first().map(|device| device.serial.clone());
            }
            for device in &snapshot.devices {
                let selected = !self.pairing_open && self.selected.as_ref() == Some(&device.serial);
                if rail_item(ui, selected, short_name(&device.name), &subtitle(device)).clicked() {
                    self.selected = Some(device.serial.clone());
                    self.pairing_open = false;
                }
            }
            // Tek cihazda eşitlenecek bir şey yoktur.
            sync = (snapshot.devices.len() > 1).then_some(&mut snapshot.sync_effects);
        }
        if self.nari {
            let hint = t("Kulaklığı eşleştir", "Pair the headset");
            if rail_item(ui, self.pairing_open, "Nari", hint).clicked() {
                self.pairing_open = true;
            }
        }
        if let Some(sync) = sync {
            ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                ui.set_width(ui.available_width());
                let hint = t(
                    "Bir cihaza verdiğin ışık ve parlaklık hepsine gider.",
                    "Light and brightness set on one device go to all of them.",
                );
                if switch(ui, sync, t("Işıkları eşitle", "Sync lights"), hint).changed() {
                    let enabled = *sync;
                    self.queue(Command::SyncEffects(enabled));
                }
            });
        }
    }

    fn trouble_page(&mut self, ui: &mut Ui, trouble: &Trouble) {
        let (title, body) = match trouble {
            Trouble::NoDaemon => (
                t(
                    "Işık servisi çalışmıyor",
                    "The lighting service is not running",
                ),
                t(
                    "Cihazlarla OpenRazer servisi konuşur. Başlat düğmesi onu açar. \
                     Açılmazsa oturumu kapatıp yeniden gir.",
                    "The OpenRazer service talks to your devices. Start turns it on. \
                     If it does not start, log out and back in.",
                )
                .to_owned(),
            ),
            Trouble::Other(message) => (
                t("Cihazlar okunamadı", "Could not read the devices"),
                message.clone(),
            ),
        };
        let offer_start = matches!(trouble, Trouble::NoDaemon);
        let error = self.command_error.clone();
        let mut commands = Vec::new();
        message_page(ui, title, &body, |ui| {
            if let Some(error) = error {
                ui.colored_label(theme::WARNING, error);
            }
            ui.horizontal(|ui| {
                if offer_start && primary(ui, t("Başlat", "Start")) {
                    commands.push(Command::StartDaemon);
                }
                if ui.button(t("Yeniden dene", "Try again")).clicked() {
                    commands.push(Command::Refresh);
                }
            });
        });
        for command in commands {
            self.queue(command);
        }
    }

    fn device_page(&mut self, ui: &mut Ui, snapshot: &mut Snapshot) {
        let Some(device) = snapshot
            .devices
            .iter_mut()
            .find(|device| Some(&device.serial) == self.selected.as_ref())
        else {
            let mut retry = false;
            message_page(
                ui,
                t("Razer cihazı bulunamadı", "No Razer device found"),
                t(
                    "Kabloyu ya da USB alıcısını kontrol et. Uygulamayı yeni kurduysan oturumu \
                     kapatıp yeniden gir: cihaz izni o zaman etkinleşir.",
                    "Check the cable or USB receiver. If you just installed the app, log out and \
                     back in: device permission starts working then.",
                ),
                |ui| retry = primary(ui, t("Yeniden ara", "Search again")),
            );
            if retry {
                self.queue(Command::Refresh);
            }
            return;
        };

        let has_performance = device.dpi.is_some() || device.settings != Settings::default();
        let has_light = !device.zones.is_empty();
        let shown = match self.tab {
            Tab::Performance if has_performance => Tab::Performance,
            _ if !has_light && has_performance => Tab::Performance,
            _ => Tab::Light,
        };
        Panel::top("header")
            .show_separator_line(false)
            .frame(Frame::new().inner_margin(Margin {
                left: MARGIN,
                right: MARGIN,
                top: 24,
                bottom: 6,
            }))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(short_name(&device.name)).font(theme::display(30.0)));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 26.0;
                        if has_performance
                            && tab(
                                ui,
                                shown == Tab::Performance,
                                t("Performans", "Performance"),
                            )
                        {
                            self.tab = Tab::Performance;
                        }
                        if has_light && tab(ui, shown == Tab::Light, t("Işık", "Light")) {
                            self.tab = Tab::Light;
                        }
                    });
                });
                if let Some(error) = &self.command_error {
                    let prefix = t("Uygulanamadı", "Not applied");
                    ui.colored_label(theme::WARNING, format!("{prefix}: {error}"));
                }
            });
        match shown {
            Tab::Light => self.light_page(ui, device),
            Tab::Performance => {
                for command in performance::page(ui, device) {
                    self.queue(command);
                }
            }
        }
    }

    fn light_page(&mut self, ui: &mut Ui, device: &mut Device) {
        let zone = self
            .zones
            .get(&device.serial)
            .copied()
            .filter(|zone| device.zones.iter().any(|state| state.zone == *zone))
            .or_else(|| device.zones.first().map(|state| state.zone));
        let Some(mut zone) = zone else { return };
        let time = self.motion.then(|| preview::animation_time(ui.ctx()));

        Panel::bottom("controls")
            .show_separator_line(false)
            .resizable(false)
            .frame(Frame::new().fill(theme::PANEL).inner_margin(Margin {
                left: MARGIN,
                right: MARGIN,
                top: 20,
                bottom: 22,
            }))
            .show(ui, |ui| self.controls(ui, device, zone, time));

        let Some(state) = device.zones.iter().find(|state| state.zone == zone) else {
            return;
        };
        let light = Light::of(state, device.keys.as_ref(), time);
        if self.motion && self.focused && light.moves() {
            ui.ctx().request_repaint_after(FRAME);
        }
        Panel::bottom("copper")
            .exact_size(24.0)
            .show_separator_line(false)
            .resizable(false)
            .frame(Frame::new())
            .show(ui, |ui| {
                let rect = ui.max_rect();
                preview::copper_strip(ui.painter(), rect, &light);
            });

        egui::CentralPanel::default()
            .frame(Frame::new().inner_margin(Margin::symmetric(MARGIN, 14)))
            .show(ui, |ui| {
                if device.zones.len() > 1 {
                    ui.horizontal(|ui| {
                        for state in &device.zones {
                            if chip(ui, state.zone == zone, state.zone.label()) {
                                zone = state.zone;
                            }
                        }
                    });
                }
                self.stage(ui, device, zone, time);
            });
        self.zones.insert(device.serial.clone(), zone);
    }

    fn stage(&mut self, ui: &mut Ui, device: &mut Device, zone: Zone, time: Option<f32>) {
        let area = ui.available_rect_before_wrap();
        let Some(state) = device.zones.iter().find(|state| state.zone == zone) else {
            return;
        };
        let light = Light::of(state, device.keys.as_ref(), time);
        match preview::device_kind(device) {
            Kind::Keyboard => {
                let full = device.keys.is_some();
                let keyboard = Keyboard::new(device.layout.as_deref(), full);
                let drawn = preview::keyboard(ui.painter(), area, &keyboard, &light, full);
                if let Some(keys) = device.keys.as_mut().filter(|keys| keys.active)
                    && paint_keys(ui, &keyboard, &drawn, keys, self.brush)
                {
                    let command = Command::Keys {
                        serial: device.serial.clone(),
                        colors: keys.clone(),
                    };
                    self.queue(command);
                }
            }
            Kind::Mouse => preview::mouse(ui.painter(), area, device, zone, time),
            Kind::Other => preview::plate(ui.painter(), area, &light),
        }
    }

    fn controls(&mut self, ui: &mut Ui, device: &mut Device, zone: Zone, time: Option<f32>) {
        let serial = device.serial.clone();
        let Some(state) = device.zones.iter_mut().find(|state| state.zone == zone) else {
            return;
        };
        // Tuş tuş renk bütün klavyeyi kaplar, tek bir bölgeye verilmez.
        let mut keys = device.keys.as_mut().filter(|_| zone == Zone::Main);

        if !state.effects.is_empty() {
            let picked = tiles(ui, state, keys.as_deref(), time);
            match picked {
                Some(Picked::Effect(effect)) => {
                    if let Some(keys) = &mut keys {
                        keys.active = false;
                    }
                    state.current = Some(effect);
                    self.queue(effect_command(&serial, state));
                }
                Some(Picked::Keys) => {
                    if let Some(keys) = &mut keys {
                        keys.active = true;
                        self.queue(Command::Keys {
                            serial: serial.clone(),
                            colors: (**keys).clone(),
                        });
                    }
                }
                None => {}
            }
            ui.add_space(12.0);
            ui.horizontal_wrapped(|ui| {
                ui.set_min_height(34.0);
                match keys.filter(|keys| keys.active) {
                    Some(keys) => {
                        if self.key_controls(ui, keys) {
                            self.queue(Command::Keys {
                                serial: serial.clone(),
                                colors: keys.clone(),
                            });
                        }
                    }
                    None => {
                        if effect_controls(ui, state) {
                            self.queue(effect_command(&serial, state));
                        }
                    }
                }
            });
            ui.add_space(4.0);
        }
        if let Some(percent) = &mut state.brightness {
            let changed = ui.horizontal(|ui| brightness_row(ui, percent)).inner;
            if changed {
                let percent = *percent;
                self.queue(Command::Brightness {
                    serial,
                    zone,
                    percent,
                });
            }
        }
    }

    fn key_controls(&mut self, ui: &mut Ui, keys: &mut KeyColors) -> bool {
        color_field(ui, t("Fırça", "Brush"), &mut self.brush.0);
        if chip(ui, self.brush == Rgb([0; 3]), t("Silgi", "Eraser")) {
            self.brush = Rgb([0; 3]);
        }
        ui.add_space(14.0);
        let mut changed = false;
        if ui.button(t("Hepsini boya", "Paint all")).clicked() {
            keys.fill(self.brush);
            changed = true;
        }
        if ui.button(t("Hepsini söndür", "Turn all off")).clicked() {
            keys.fill(Rgb([0; 3]));
            changed = true;
        }
        ui.label(
            RichText::new(t(
                "Tuşlara tıkla ya da sürükle.",
                "Click or drag across keys.",
            ))
            .color(theme::MUTED),
        );
        changed
    }
}

enum Picked {
    Effect(Effect),
    Keys,
}

/// Efekt karoları; tıklananı döndürür.
fn tiles(
    ui: &mut Ui,
    state: &ZoneState,
    keys: Option<&KeyColors>,
    time: Option<f32>,
) -> Option<Picked> {
    let families: Vec<(&Family, Effect)> = FAMILIES
        .iter()
        .filter_map(|family| {
            let available = |effect: &&Effect| state.effects.contains(effect);
            // Karo, ailenin seçili türevini gösterir.
            let current = state.current.filter(|now| family.effects.contains(now));
            let effect = current.or_else(|| family.effects.iter().find(available).copied())?;
            Some((family, effect))
        })
        .collect();
    let count = families.len() + usize::from(keys.is_some());
    let width_for =
        |columns: usize| (ui.available_width() - TILE_GAP * (columns - 1) as f32) / columns as f32;
    // Dar pencerede karolar ezilmek yerine iki satıra bölünür.
    let columns = if width_for(count) < *TILE_WIDTH.start() {
        count.div_ceil(2)
    } else {
        count
    };
    let height = if columns < count { 46.0 } else { 68.0 };
    let size = vec2(width_for(columns).min(*TILE_WIDTH.end()), height);
    let keys_shown = keys.is_some_and(|keys| keys.active);
    let brightness = state
        .brightness
        .map_or(1.0, |percent| percent as f32 / 100.0);
    let light = |pattern| Light {
        pattern,
        // Işık kısıkken de karolar tanınabilsin.
        brightness: brightness.max(0.3),
        time,
    };

    let mut picked = None;
    egui::Grid::new("effects")
        .num_columns(columns)
        .spacing([TILE_GAP, 12.0])
        .min_col_width(size.x)
        .show(ui, |ui| {
            let mut column = 0;
            let mut next = |ui: &mut Ui| {
                column += 1;
                if column % columns == 0 {
                    ui.end_row();
                }
            };
            for (family, effect) in families {
                // "Kapalı" en sonda durur; tuş tuş ondan önce gelir.
                if effect == Effect::None
                    && let Some(keys) = keys
                {
                    let light = light(Pattern::Keys(keys));
                    let label = t("Tuş tuş", "Per key");
                    if tile(ui, size, keys_shown, label, &light).clicked() {
                        picked = Some(Picked::Keys);
                    }
                    next(ui);
                }
                let selected = !keys_shown && state.current == Some(effect);
                let light = light(Pattern::Effect(effect, state.args));
                let label = t(family.name.0, family.name.1);
                if tile(ui, size, selected, label, &light).clicked() {
                    picked = Some(Picked::Effect(effect));
                }
                next(ui);
            }
        });
    picked
}

/// Seçili efektin renk, süre ve yön ayarları. Değiştiyse doğru döner.
fn effect_controls(ui: &mut Ui, state: &mut ZoneState) -> bool {
    let Some(mut effect) = state.current else {
        ui.label(
            RichText::new(t(
                "Bu cihazın şu anki efekti bilinmiyor. Bir efekt seç.",
                "The current effect of this device is unknown. Pick one.",
            ))
            .color(theme::MUTED),
        );
        return false;
    };
    let mut changed = false;
    let variants = FAMILIES
        .iter()
        .find(|family| family.effects.contains(&effect))
        .map_or(&[][..], |family| family.effects);
    if variants.len() > 1 {
        for variant in variants {
            if !state.effects.contains(variant) {
                continue;
            }
            let label = match variant.color_count() {
                0 => t("Rastgele", "Random"),
                1 => t("Tek renk", "One color"),
                _ => t("İki renk", "Two colors"),
            };
            if chip(ui, *variant == effect, label) {
                effect = *variant;
                changed = true;
            }
        }
        ui.add_space(14.0);
    }
    state.current = Some(effect);
    let args = &mut state.args;
    if effect.has_speed() {
        ui.label(if effect == Effect::Reactive {
            t("Sönme süresi", "Fade time")
        } else {
            t("Hız", "Speed")
        });
        for (speed, label) in speeds(effect) {
            if chip(ui, args.speed == *speed, t(label.0, label.1)) {
                args.speed = *speed;
                changed = true;
            }
        }
        ui.add_space(14.0);
    }
    if effect.has_direction() {
        ui.label(t("Yön", "Direction"));
        let labels = if effect == Effect::Wave {
            [t("Sağa", "Right"), t("Sola", "Left")]
        } else {
            [
                t("Saat yönünde", "Clockwise"),
                t("Ters yönde", "Counterclockwise"),
            ]
        };
        for (direction, label) in (1..).zip(labels) {
            if chip(ui, args.direction == direction, label) {
                args.direction = direction;
                changed = true;
            }
        }
    }
    // Renkler tek parça kalsın: sığmayacaksa hazır renkler ortadan bölünmek yerine alta iner.
    let width = ui.max_rect().width();
    if effect.color_count() == 2 || (effect.color_count() == 1 && width < 800.0) {
        ui.end_row();
    }
    match effect.color_count() {
        0 => {}
        1 => changed |= color_field(ui, t("Renk", "Color"), &mut args.color.0),
        _ => {
            changed |= color_field(ui, t("1. renk", "Color 1"), &mut args.color.0);
            if width < 640.0 {
                ui.end_row();
            } else {
                ui.add_space(14.0);
            }
            changed |= color_field(ui, t("2. renk", "Color 2"), &mut args.color2.0);
        }
    }
    let note = match effect {
        Effect::Reactive | Effect::Ripple | Effect::RippleRandom => t(
            "Klavyede ışık sen tuşa basınca yanar.",
            "On the keyboard, keys light up when you press them.",
        ),
        Effect::Spectrum => t(
            "Bütün renkler sırayla geçer.",
            "Cycles through every color.",
        ),
        Effect::None => t("Işık kapalı.", "The light is off."),
        _ => "",
    };
    if !note.is_empty() {
        ui.add_space(6.0);
        ui.label(RichText::new(note).color(theme::MUTED));
    }
    changed
}

type SpeedLabel = (u8, (&'static str, &'static str));

/// Yıldız ışığında donanım üç, tepkilide dört kademe tanır.
fn speeds(effect: Effect) -> &'static [SpeedLabel] {
    const FADE: [SpeedLabel; 4] = [
        (1, ("0,5 sn", "0.5 s")),
        (2, ("1 sn", "1 s")),
        (3, ("1,5 sn", "1.5 s")),
        (4, ("2 sn", "2 s")),
    ];
    const TWINKLE: [SpeedLabel; 3] = [
        (1, ("Hızlı", "Fast")),
        (2, ("Orta", "Medium")),
        (3, ("Yavaş", "Slow")),
    ];
    if effect == Effect::Reactive {
        &FADE
    } else {
        &TWINKLE
    }
}

fn brightness_row(ui: &mut Ui, percent: &mut f64) -> bool {
    ui.label(t("Parlaklık", "Brightness"));
    let control = Slider::new(percent, 0.0..=100.0)
        .fixed_decimals(0)
        .custom_formatter(|value, _| percent_text(value));
    let mut changed = slider(ui, control, t("Parlaklık", "Brightness"));
    if *percent == 0.0 {
        ui.colored_label(
            theme::WARNING,
            t(
                "Işık kapalı, seçtiğin renk görünmez.",
                "The light is off, your color will not show.",
            ),
        );
        if primary(ui, t("Işığı aç", "Turn on")) {
            *percent = 100.0;
            changed = true;
        }
    }
    changed
}

/// Tıklanan ya da üzerinden sürüklenen tuşları boyar. Değiştiyse doğru döner.
fn paint_keys(
    ui: &mut Ui,
    keyboard: &Keyboard,
    drawn: &preview::KeyboardArea,
    keys: &mut KeyColors,
    brush: Rgb,
) -> bool {
    let before = keys.clone();
    let id = Id::unique("keys");
    // Basma başka yerde başladıysa (örneğin renk seçicide) klavye boyanmaz.
    let pointer = ui.input(|input| {
        let origin = input.pointer.press_origin()?;
        let inside = |pos| drawn.keys.iter().any(|key| key.contains(pos));
        let started = inside(origin) || drawn.underglow.contains(origin);
        (input.pointer.primary_down() && started)
            .then(|| input.pointer.interact_pos())
            .flatten()
    });
    let item = |rect: Rect, id: Id, label: &str| {
        let response = ui.interact(rect, id, Sense::click_and_drag());
        response
            .widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::Button, true, label));
        focus_ring(ui, &response, rect, 4);
        if response.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
        }
        // Tıklama aynı zamanda klavyeden Enter ve Boşluk demektir.
        response.clicked() || pointer.is_some_and(|pos| rect.contains(pos) && response.enabled())
    };
    for (index, (key, rect)) in keyboard.keys.iter().zip(&drawn.keys).enumerate() {
        let label = if key.label.is_empty() {
            t("Boşluk", "Space")
        } else {
            key.label
        };
        if item(*rect, id.with(index), label) {
            keys.set(key.row, key.column, brush);
        }
    }
    if item(
        drawn.underglow,
        id.with("underglow"),
        t("Alt şerit", "Underglow"),
    ) {
        keys.set_underglow(brush);
    }
    *keys != before
}

/// Cihaz sayfasıyla aynı düzen: üstte sönük klavye, altta açıklama.
fn message_page(ui: &mut Ui, title: &str, body: &str, actions: impl FnOnce(&mut Ui)) {
    Panel::bottom("message")
        .show_separator_line(false)
        .resizable(false)
        .frame(Frame::new().fill(theme::PANEL).inner_margin(Margin {
            left: MARGIN,
            right: MARGIN,
            top: 28,
            bottom: 34,
        }))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(title).font(theme::display(26.0)));
            ui.add_space(4.0);
            ui.scope(|ui| {
                ui.set_max_width(620.0);
                ui.label(RichText::new(body).color(theme::MUTED));
            });
            ui.add_space(10.0);
            actions(ui);
        });
    let dark = Light {
        pattern: Pattern::Effect(Effect::None, EffectArgs::default()),
        brightness: 1.0,
        time: None,
    };
    egui::CentralPanel::default()
        .frame(Frame::new().inner_margin(Margin::symmetric(MARGIN, 30)))
        .show(ui, |ui| {
            let area = ui.available_rect_before_wrap();
            preview::keyboard(
                ui.painter(),
                area,
                &Keyboard::new(None, false),
                &dark,
                false,
            );
        });
}

impl App {
    fn receive_pairing(&mut self) {
        if let Pairing::Running(result) = &self.pairing {
            match result.try_recv() {
                Ok(result) => self.pairing = Pairing::Finished(result),
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => {
                    let message = t("eşleştirme yarıda kesildi", "pairing was interrupted");
                    self.pairing = Pairing::Finished(Err(message.into()));
                }
            }
        }
    }

    fn pairing_page(&mut self, ui: &mut Ui) {
        let mut start = false;
        Frame::new()
            .inner_margin(Margin::symmetric(MARGIN, 24))
            .show(ui, |ui| {
                ui.set_max_width(620.0);
                ui.label(
                    RichText::new(t("Nari kulaklığı eşleştir", "Pair a Nari headset"))
                        .font(theme::display(30.0)),
                );
                ui.add_space(14.0);
                for step in [
                    t(
                        "1. USB alıcısını bilgisayara tak.",
                        "1. Plug the USB receiver into the computer.",
                    ),
                    t(
                        "2. Kulaklığı şarj kablosuyla aynı bilgisayara bağla ve aç.",
                        "2. Connect the headset to the same computer with its charging cable and turn it on.",
                    ),
                    t(
                        "3. Eşleştir'e bas ve bitene kadar kabloyu çıkarma. Yaklaşık 6 saniye sürer.",
                        "3. Press Pair and keep the cable in until it finishes. It takes about 6 seconds.",
                    ),
                ] {
                    ui.label(step);
                }
                ui.add_space(14.0);
                match &self.pairing {
                    Pairing::Idle => {}
                    Pairing::Running(_) => {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(t(
                                "Eşleştiriliyor, kabloyu çıkarma.",
                                "Pairing, keep the cable in.",
                            ));
                        });
                        return;
                    }
                    Pairing::Finished(Ok(())) => {
                        ui.label(RichText::new(pair_sent()).font(theme::bold(15.0)));
                    }
                    Pairing::Finished(Err(error)) => {
                        ui.colored_label(theme::WARNING, error.as_str());
                    }
                }
                ui.add_space(6.0);
                start = primary(ui, t("Eşleştir", "Pair"));
            });
        if start {
            let (tx, rx) = channel();
            let ctx = ui.ctx().clone();
            std::thread::spawn(move || {
                let result = pairing::pair_nari().map_err(|error| format!("{error:#}"));
                // Pencere kapandıysa sonucu bekleyen kimse yoktur.
                tx.send(result).ok();
                ctx.request_repaint();
            });
            self.pairing = Pairing::Running(rx);
        }
    }
}

fn effect_command(serial: &str, state: &ZoneState) -> Command {
    Command::Effect {
        serial: serial.to_owned(),
        zone: state.zone,
        effect: state.current.unwrap_or(Effect::Static),
        args: state.args,
    }
}

fn short_name(name: &str) -> &str {
    name.strip_prefix("Razer ").unwrap_or(name)
}

fn subtitle(device: &Device) -> String {
    if let Some(battery) = device.battery {
        return format!("{} {}", t("Pil", "Battery"), battery_text(battery));
    }
    if device.keys.as_ref().is_some_and(|keys| keys.active) {
        return t("Tuş tuş", "Per key").to_owned();
    }
    let effect = device.zones.first().and_then(|state| state.current);
    FAMILIES
        .iter()
        .find(|family| effect.is_some_and(|effect| family.effects.contains(&effect)))
        .map_or_else(String::new, |family| t(family.name.0, family.name.1).into())
}

pub fn percent_text(percent: f64) -> String {
    t(format!("%{percent:.0}"), format!("{percent:.0}%"))
}

pub fn battery_text(battery: Battery) -> String {
    let level = battery
        .percent
        .map_or_else(|| t("okunamadı", "unknown").to_owned(), percent_text);
    if battery.charging {
        format!("{level} ({})", t("şarj oluyor", "charging"))
    } else {
        level
    }
}

#[cfg(test)]
mod tests;
