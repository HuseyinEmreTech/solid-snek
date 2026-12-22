//! egui penceresi. D-Bus çağrıları ayrı iş parçacığında yapılır ki pencere donmasın.

mod performance;
mod pictures;
pub(crate) mod service;
mod settings;
mod widgets;
mod window;

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError, channel};
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow};
use eframe::egui::{
    self, Frame, Id, Margin, Panel, Rect, RichText, ScrollArea, Sense, Slider, TextureHandle, Ui,
    vec2,
};

use crate::audio::{self, Audio, Channel, Control, HeadsetAudio, Microphone};
use crate::daemon::{
    Battery, Client, Command, DaemonMissing, Device, Effect, EffectArgs, Rgb, ServiceInfo,
    Snapshot, Zone, ZoneState, run_without_client,
};
use crate::desk::{self, Desk, Item, Scene, Show, Tempo, effect_command};
use crate::driver::{self, DriverState, GroupState, RepairOutcome, Setup};
use crate::images::Source;
use crate::keys::{KeyColors, Keyboard};
use crate::lang::{fill, set as set_lang, t};
use crate::pairing::{self, Headset};
use crate::preferences::Preferences;
use crate::preview::{self, Kind, Light, Pattern, Track, WHOLE};
use crate::theme;
use crate::tray::{self, Host};
use widgets::{
    chip, color_field, focus_ring, heading, hint, primary, rail_item, slider, switch, tab, tile,
};

const REFRESH_INTERVAL: Duration = Duration::from_secs(30);
const AUDIO_REFRESH: Duration = Duration::from_secs(2);
const FRAME: Duration = Duration::from_millis(33);
/// Pencere kapanırken arka plan sürecinin ışığı devralması için tanınan süre.
// shortcut: sabit süre; uyuyan fareyle devralma ~2 sn sürüyor, daha yavaş cihazda ışık kısa süre donar.
const HANDOVER: Duration = Duration::from_secs(4);
const MARGIN: i8 = 40;
const SECTION_GAP: f32 = 30.0;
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
    /// Yalnızca ses okunduysa `None`; cihazların son bilinen durumu geçerlidir.
    state: Option<Result<Snapshot, Trouble>>,
    /// Yalnızca ses okunduysa `None`; önceki kurulum durumu geçerlidir.
    setup: Option<Setup>,
    /// Alıcı takılıysa kulaklık; okunamadıysa bilinmeyen durum.
    headset: Option<Headset>,
    /// Okunamadıysa `None`; önceki ses durumu geçerlidir.
    audio: Option<Audio>,
    host: Host,
    /// Yalnızca ses okunduysa `None`.
    service: Option<service::Status>,
    /// Bu güncellemeden önce çalıştırılan komutların sayısı ve varsa ilk hata.
    commands: usize,
    error: Option<String>,
}

pub fn run(preferences: Preferences) -> Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_app_id("solid-snek")
            .with_decorations(false)
            .with_inner_size([1180.0, 782.0])
            .with_min_inner_size([900.0, 642.0]),
        ..Default::default()
    };
    set_lang(preferences.language);
    if (preferences.tray || preferences.background)
        && let Err(error) = tray::start_background()
    {
        eprintln!("{error:#}");
    }
    let window = zbus::blocking::Connection::session().ok();
    let (stream, shows) = channel();
    let streamer = std::thread::spawn(move || desk::play(&shows));
    let result = eframe::run_native(
        "Solid Snek",
        options,
        Box::new(move |cc| {
            let (command_tx, command_rx) = channel();
            let (update_tx, update_rx) = channel();
            let ctx = cc.egui_ctx.clone();
            std::thread::spawn(move || worker(&command_rx, &update_tx, &ctx));
            let motion = Client::connect().map_or(true, |client| client.animations_enabled());
            let mut app = App::new(
                &cc.egui_ctx,
                command_tx,
                update_rx,
                stream,
                motion,
                preferences,
            );
            app.desk = Desk::load();
            app.window = window;
            Ok(Box::new(app))
        }),
    )
    .map_err(|error| {
        anyhow!(
            "{}: {error}",
            t("pencere açılamadı", "could not open window")
        )
    });
    // Son ışık komutları cihaza ulaşsın; servis yanıt vermiyorsa sonsuza dek beklenmez.
    let start = Instant::now();
    while !streamer.is_finished() && start.elapsed() < HANDOVER + Duration::from_secs(2) {
        std::thread::sleep(Duration::from_millis(10));
    }
    result
}

fn trouble(error: &anyhow::Error) -> Trouble {
    if error.is::<DaemonMissing>() {
        Trouble::NoDaemon
    } else {
        Trouble::Other(format!("{error:#}"))
    }
}

fn worker(commands: &Receiver<Command>, updates: &Sender<Update>, ctx: &egui::Context) {
    let mut done = 0;
    let mut error = None;
    let mut headset = None;
    let mut headset_read: Option<Instant> = None;
    let mut read_headset = true;
    let mut devices_read: Option<Instant> = None;
    let mut only_audio = false;
    let due = |read: Option<Instant>| read.is_none_or(|at| at.elapsed() >= REFRESH_INTERVAL);
    loop {
        let client = Client::connect();
        let mut setup = None;
        let mut audio = audio::read().ok();
        // Ses sık okunur; kablosuz cihazları her seferinde uyandırmak pillerini harcar.
        let read_devices = !only_audio || due(devices_read);
        // Cihazları okumak saniyeler sürebilir; mikrofon onları beklemeden görünsün.
        if read_devices {
            let update = Update {
                state: None,
                setup: None,
                headset: headset.clone(),
                audio: audio.take(),
                host: tray::host(),
                service: None,
                commands: 0,
                error: None,
            };
            if updates.send(update).is_err() {
                return;
            }
            ctx.request_repaint();
        }
        let state = read_devices.then(|| {
            devices_read = Some(Instant::now());
            setup = Some(driver::check());
            match &client {
                Ok(client) => client.snapshot().map_err(|error| trouble(&error)),
                Err(error) => Err(trouble(error)),
            }
        });
        if read_headset || due(headset_read) {
            headset = pairing::headset_status();
            headset_read = Some(Instant::now());
            read_headset = false;
        }
        let service = read_devices.then(|| {
            let info = match &client {
                Ok(client) => client.service_info(),
                Err(_) => ServiceInfo::default(),
            };
            service::Status {
                screensaver: info.screensaver,
                version: info.version,
                startup: crate::service::read_startup(),
            }
        });
        let update = Update {
            state,
            setup,
            headset: headset.clone(),
            audio,
            host: tray::host(),
            service,
            commands: std::mem::take(&mut done),
            error: error.take(),
        };
        if updates.send(update).is_err() {
            return;
        }
        ctx.request_repaint();

        // Takılan ya da çıkarılan mikrofon hemen fark edilsin; cihazların süresini `due` tutar.
        only_audio = true;
        let first = match commands.recv_timeout(AUDIO_REFRESH) {
            Ok(command) => command,
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        // Arka arkaya gelen komutlar tek yenilemeyle biter.
        for command in std::iter::once(first).chain(commands.try_iter()) {
            done += 1;
            only_audio &= matches!(
                command,
                Command::RefreshAudio | Command::AudioMute { .. } | Command::AudioVolume { .. }
            );
            if matches!(command, Command::RefreshHeadset) {
                read_headset = true;
            }
            let result = match run_without_client(&command) {
                Some(result) => result,
                None => match &client {
                    Ok(client) => client.run(&command),
                    Err(error) => Err(anyhow!("{error:#}")),
                },
            }
            .map_err(|error| format!("{error:#}"));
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

enum RepairState {
    Idle,
    Running(Receiver<RepairOutcome>),
    Finished(RepairOutcome),
}

enum JoinState {
    Idle,
    Running(Receiver<Result<(), String>>),
    Failed(String),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Device,
    Headset,
    Microphone,
    Settings,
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

const FAMILIES: [Family; 12] = [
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
            Effect::BreathTriple,
            Effect::BreathMono,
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
        name: ("Yanıp sönen", "Blinking"),
        effects: &[Effect::Blinking],
    },
    Family {
        name: ("Sürekli açık", "Always on"),
        effects: &[Effect::On],
    },
    Family {
        name: ("Nabız", "Pulsate"),
        effects: &[Effect::Pulsate],
    },
    Family {
        name: ("Kapalı", "Off"),
        effects: &[Effect::None],
    },
];

/// Aile içindeki türev düğmesinin adı.
fn variant_label(effect: Effect) -> (&'static str, &'static str) {
    match effect {
        Effect::BreathTriple => ("Üç renk", "Three colors"),
        Effect::BreathMono => ("Varsayılan", "Default"),
        Effect::BreathRandom | Effect::Starlight | Effect::RippleRandom => ("Rastgele", "Random"),
        effect if effect.color_count() == 1 => ("Tek renk", "One color"),
        _ => ("İki renk", "Two colors"),
    }
}

#[cfg(test)]
fn default_picture_loader() -> pictures::Loader {
    Arc::new(|_| None)
}

#[cfg(not(test))]
fn default_picture_loader() -> pictures::Loader {
    Arc::new(crate::images::load)
}

fn device_source(device: &Device) -> Option<Source> {
    device
        .image_url
        .as_ref()
        .map(|url| Source::Url(url.clone()))
}

fn headset_source(headset: &Headset) -> Option<Source> {
    headset.product.map(Source::Nari)
}

fn microphone_source(microphone: &Microphone) -> Option<Source> {
    microphone.product.map(Source::Seiren)
}

fn picture_sources(
    snapshot: Option<&Snapshot>,
    headset: Option<&Headset>,
    microphone: Option<&Microphone>,
) -> Vec<Source> {
    let mut sources = Vec::new();
    if let Some(snapshot) = snapshot {
        sources.extend(snapshot.devices.iter().filter_map(device_source));
    }
    if let Some(source) = headset.and_then(headset_source) {
        sources.push(source);
    }
    if let Some(source) = microphone.and_then(microphone_source) {
        sources.push(source);
    }
    sources
}

struct App {
    commands: Sender<Command>,
    updates: Receiver<Update>,
    /// İlk yanıt gelene kadar `None`.
    state: Option<Result<Snapshot, Trouble>>,
    setup: Option<Setup>,
    headset: Option<Headset>,
    audio: Option<HeadsetAudio>,
    microphone: Option<Microphone>,
    /// Kulaklık ya da mikrofon sayfası açıkken ses aygıtının son okunduğu an.
    audio_check: Instant,
    host: Host,
    /// Yanıtı beklenen komut sayısı. Beklerken gelen eski durum ekrandakini ezmez.
    waiting: usize,
    /// Gelen son durum ekrana alınmadan atıldı.
    missed: bool,
    /// Fare düğmesi bırakılınca gönderilecekler.
    pending: Vec<Command>,
    command_error: Option<String>,
    selected: Option<String>,
    zones: HashMap<String, Zone>,
    tab: Tab,
    brush: Rgb,
    pairing: Pairing,
    repair: RepairState,
    join: JoinState,
    /// Testler komut çalıştırmadan sonucu belirleyebilsin diye; üretimde gerçek komutlar.
    run_repair: fn() -> RepairOutcome,
    run_join: fn() -> Result<(), String>,
    pictures: pictures::Pictures,
    /// Testler ağı kullanmadan resim verebilsin diye; üretimde `images::load`.
    load_picture: pictures::Loader,
    page: Page,
    preferences: Preferences,
    tray_action: settings::Action,
    service: service::State,
    charge_effect: HashMap<String, bool>,
    charge_colour: Rgb,
    pair_choice: HashMap<String, u16>,
    motion: bool,
    focused: bool,
    /// Daemon unuttuğu için tuş renkleri açılışta bir kez geri gönderilir.
    keys_restored: bool,
    desk: Desk,
    /// Sürüklenen cihazın ortasından tutulduğu noktaya.
    grab: egui::Vec2,
    stream: Sender<Show>,
    /// Cihazlarda şu an oynayan ortak ışık.
    playing: Option<Scene>,
    /// Arka plan sürecine pencerenin açık olduğunu bildiren D-Bus bağlantısı.
    window: Option<zbus::blocking::Connection>,
}

impl App {
    fn new(
        ctx: &egui::Context,
        commands: Sender<Command>,
        updates: Receiver<Update>,
        stream: Sender<Show>,
        motion: bool,
        preferences: Preferences,
    ) -> Self {
        theme::install(ctx);
        set_lang(preferences.language);
        Self {
            commands,
            updates,
            state: None,
            setup: None,
            headset: None,
            audio: None,
            microphone: None,
            audio_check: Instant::now(),
            host: Host::Present,
            waiting: 0,
            missed: false,
            pending: Vec::new(),
            command_error: None,
            selected: None,
            zones: HashMap::new(),
            tab: Tab::Light,
            brush: Rgb([0xFF, 0x2E, 0x63]),
            pairing: Pairing::Idle,
            repair: RepairState::Idle,
            join: JoinState::Idle,
            run_repair: driver::repair,
            run_join: driver::add_to_group,
            pictures: pictures::Pictures::default(),
            load_picture: default_picture_loader(),
            page: Page::Device,
            preferences,
            tray_action: settings::Action::Idle,
            service: service::State::default(),
            charge_effect: HashMap::new(),
            charge_colour: EffectArgs::default().color,
            pair_choice: HashMap::new(),
            motion,
            focused: true,
            keys_restored: false,
            desk: Desk::default(),
            grab: egui::Vec2::ZERO,
            stream,
            playing: None,
            window: None,
        }
    }

    fn picture(&self, source: Option<Source>) -> Option<TextureHandle> {
        if !self.preferences.pictures {
            return None;
        }
        self.pictures.texture(&source?)
    }

    fn receive(&mut self, ctx: &egui::Context) {
        for update in self.updates.try_iter() {
            // Işığı ancak cihazlar okununca devralabilir; o ana kadar arka plan süreci sürdürür.
            if self.state.is_none()
                && update.state.is_some()
                && let Some(window) = &self.window
            {
                tray::claim_window(window);
            }
            self.waiting = self.waiting.saturating_sub(update.commands);
            self.headset = update.headset;
            self.host = update.host;
            if let Some(setup) = update.setup {
                self.setup = Some(setup);
            }
            if self.page == Page::Headset && self.headset.is_none() {
                self.page = Page::Device;
            }
            if update.commands > 0 {
                self.command_error = update.error;
            }
            // Sürüklenen ya da henüz gönderilen değer altından değişmesin.
            let busy = self.waiting > 0
                || !self.pending.is_empty()
                || ctx.input(|input| input.pointer.any_down());
            if let Some(service) = update.service.filter(|_| !busy) {
                self.service.status = service;
            }
            if let Some(audio) = update.audio {
                if !busy || audio.headset.is_none() {
                    self.audio = audio.headset;
                }
                if !busy || audio.microphone.is_none() {
                    self.microphone = audio.microphone;
                }
            }
            if self.page == Page::Microphone && self.microphone.is_none() {
                self.page = Page::Device;
            }
            let Some(state) = update.state else {
                continue;
            };
            if !busy || self.state.is_none() || state.is_err() {
                self.state = Some(state);
                self.missed = false;
            } else {
                self.missed = true;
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
        // Fare basılıyken gelen durum atıldı; yoldaki komut yenisini getirmeyecekse istenir.
        if self.missed && self.waiting == 0 && self.pending.is_empty() {
            self.pending.push(Command::Refresh);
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

    /// Ortak ışık değiştiyse cihazlara giden kareleri başlatır, değiştirir ya da durdurur.
    fn direct(&mut self) {
        let snapshot = match &self.state {
            Some(Ok(snapshot)) => Some(snapshot),
            _ => None,
        };
        let scene = snapshot
            .and_then(|snapshot| Scene::new(snapshot, self.desk))
            .filter(Scene::needs_frames);
        if scene == self.playing {
            return;
        }
        let show = match &scene {
            Some(scene) => Show::Play {
                scene: Box::new(scene.clone()),
            },
            None => Show::Rest(match (&self.playing, &self.state) {
                (Some(scene), Some(Ok(snapshot))) => desk::own_effects(scene, snapshot),
                _ => Vec::new(),
            }),
        };
        // İş parçacığı yoksa oynatacak kimse de yoktur; ışık cihazın kendi efektinde kalır.
        self.stream.send(show).ok();
        self.playing = scene;
    }

    fn queue(&mut self, command: Command) {
        self.pending.retain(|waiting| !command.replaces(waiting));
        self.pending.push(command);
    }
}

impl eframe::App for App {
    /// Pencere başka bir pencerenin arkasındayken yalnızca burası çalışır; cihazlara giden ışık
    /// o sırada da güncel kalmalı.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.receive(ctx);
        self.direct();
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.receive_pairing();
        self.receive_setup();
        self.receive_tray_action();
        self.receive_service_action();
        // Sayfalar hem duruma hem uygulamaya yazdığı için durum geçici olarak dışarı alınır.
        let mut state = self.state.take();
        if self.preferences.pictures {
            let snapshot = match &state {
                Some(Ok(snapshot)) => Some(snapshot),
                _ => None,
            };
            let sources =
                picture_sources(snapshot, self.headset.as_ref(), self.microphone.as_ref());
            let load = Arc::clone(&self.load_picture);
            self.pictures.update(&ctx, &load, sources);
        }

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
        window::title_bar(ui);

        let mut queued = Vec::new();
        match self.page {
            Page::Settings => {
                let devices = match &state {
                    Some(Ok(snapshot)) => snapshot.devices.as_slice(),
                    _ => &[],
                };
                egui::CentralPanel::default()
                    .frame(Frame::new().fill(theme::GROUND))
                    .show(ui, |ui| {
                        queued = settings::page(
                            ui,
                            &mut self.preferences,
                            self.host,
                            devices,
                            self.headset.as_ref(),
                            settings::Context {
                                pairing: &mut self.pairing,
                                action: &mut self.tray_action,
                                service: &mut self.service,
                                error: self.command_error.as_deref(),
                            },
                        );
                    });
            }
            Page::Headset => {
                egui::CentralPanel::default()
                    .frame(Frame::new().fill(theme::GROUND))
                    .show(ui, |ui| self.headset_page(ui));
            }
            Page::Microphone => {
                egui::CentralPanel::default()
                    .frame(Frame::new().fill(theme::GROUND))
                    .show(ui, |ui| self.microphone_page(ui));
            }
            Page::Device => {
                egui::CentralPanel::default()
                    .frame(Frame::new().fill(theme::GROUND))
                    .show(ui, |ui| match &mut state {
                        None => message_page(
                            ui,
                            t("Cihazlar okunuyor", "Reading devices"),
                            t(
                                "Işık servisinden yanıt bekleniyor.",
                                "Waiting for the lighting service.",
                            ),
                            |_| {},
                        ),
                        Some(result) => {
                            if self.setup_needed(result) {
                                self.setup_page(ui);
                            } else {
                                match result {
                                    Err(trouble) => self.trouble_page(ui, trouble),
                                    Ok(snapshot) => self.device_page(ui, snapshot),
                                }
                            }
                        }
                    });
            }
        }
        for command in queued {
            self.queue(command);
        }

        if self.state.is_none() {
            self.state = state;
        }
        self.flush(&ctx);
        self.direct();
        window::resize_edges(&ctx);
    }

    /// Kareler kesilince cihaz son karede donar; kapanmadan kendi efekti geri verilir.
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if self.playing.is_some() {
            let background = self.preferences.background
                && self.window.as_ref().is_some_and(tray::background_running);
            let show = if background {
                Show::Linger(HANDOVER)
            } else {
                let commands = match (&self.playing, &self.state) {
                    (Some(scene), Some(Ok(snapshot))) => desk::own_effects(scene, snapshot),
                    _ => Vec::new(),
                };
                Show::Rest(commands)
            };
            self.stream.send(show).ok();
            self.playing = None;
        }
        self.stream = channel().0;
        self.window = None;
    }
}

impl App {
    fn rail(&mut self, ui: &mut Ui, state: &mut Option<Result<Snapshot, Trouble>>) {
        let mut top = ui.max_rect().expand2(vec2(16.0, 24.0));
        top.set_height(68.0);
        window::drag_area(ui, top, "rail-top");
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
            let shared = self.shared(snapshot);
            for (index, device) in snapshot.devices.iter().enumerate() {
                // Ortak ışık sayfası iki cihazı birden yönetir.
                let selected = self.page == Page::Device
                    && match shared {
                        Some((keyboard, mouse)) => index == keyboard || index == mouse,
                        None => self.selected.as_ref() == Some(&device.serial),
                    };
                let bounces = self
                    .playing
                    .as_ref()
                    .is_some_and(|scene| scene.bounces() && scene.keyboard == device.serial);
                let hint = if bounces {
                    t("Sekme", "Bounce").to_owned()
                } else {
                    subtitle(device)
                };
                let picture = self.picture(device_source(device));
                if rail_item(
                    ui,
                    selected,
                    short_name(&device.name),
                    &hint,
                    picture.as_ref(),
                )
                .clicked()
                {
                    self.selected = Some(device.serial.clone());
                    self.page = Page::Device;
                }
            }
            // Tek cihazda eşitlenecek bir şey yoktur.
            sync = (snapshot.devices.len() > 1).then_some(&mut snapshot.sync_effects);
        }
        let headset_row = self.headset.as_ref().map(|headset| {
            (
                short_name(&headset.name).to_owned(),
                headset_hint(headset),
                self.picture(headset_source(headset)),
            )
        });
        if let Some((title, hint, picture)) = headset_row
            && rail_item(
                ui,
                self.page == Page::Headset,
                &title,
                &hint,
                picture.as_ref(),
            )
            .clicked()
        {
            self.page = Page::Headset;
            self.audio_check = Instant::now();
        }
        let microphone_row = self.microphone.as_ref().map(|microphone| {
            (
                short_name(&microphone.name).to_owned(),
                microphone_hint(microphone),
                self.picture(microphone_source(microphone)),
            )
        });
        if let Some((title, hint, picture)) = microphone_row
            && rail_item(
                ui,
                self.page == Page::Microphone,
                &title,
                hint,
                picture.as_ref(),
            )
            .clicked()
        {
            self.page = Page::Microphone;
            self.audio_check = Instant::now();
        }
        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
            ui.set_width(ui.available_width());
            if rail_item(
                ui,
                self.page == Page::Settings,
                t("Ayarlar", "Settings"),
                "",
                None,
            )
            .clicked()
            {
                self.page = Page::Settings;
            }
            if let Some(sync) = sync {
                let hint = t(
                    "Bir cihaza verdiğin ışık ve parlaklık hepsine gider.",
                    "Light and brightness set on one device go to all of them.",
                );
                if switch(ui, sync, t("Işıkları eşitle", "Sync lights"), hint).changed() {
                    let enabled = *sync;
                    self.queue(Command::SyncEffects(enabled));
                }
            }
        });
    }

    fn setup_needed(&self, state: &Result<Snapshot, Trouble>) -> bool {
        let Some(setup) = &self.setup else {
            return false;
        };
        if matches!(
            &self.repair,
            RepairState::Finished(outcome) if *outcome != RepairOutcome::Fixed
        ) {
            return true;
        }
        if setup.driver != DriverState::Ready {
            return true;
        }
        matches!(state, Err(Trouble::NoDaemon)) && setup.group != GroupState::Fine
    }

    fn receive_setup(&mut self) {
        if let RepairState::Running(receiver) = &self.repair {
            match receiver.try_recv() {
                Ok(outcome) => {
                    if outcome == RepairOutcome::Fixed
                        && let Some(setup) = &mut self.setup
                    {
                        setup.driver = DriverState::Ready;
                    }
                    self.repair = RepairState::Finished(outcome);
                    self.queue(Command::Refresh);
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => {
                    let message = t("tamir yarıda kesildi", "repair was interrupted");
                    self.repair = RepairState::Finished(RepairOutcome::Failed(message.into()));
                }
            }
        }
        if let JoinState::Running(receiver) = &self.join {
            match receiver.try_recv() {
                Ok(result) => {
                    match result {
                        Ok(()) => {
                            if let Some(setup) = &mut self.setup {
                                setup.group = GroupState::NeedsLogin;
                            }
                            self.join = JoinState::Idle;
                        }
                        Err(message) => self.join = JoinState::Failed(message),
                    }
                    self.queue(Command::Refresh);
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => {
                    let message = t("grup işlemi yarıda kesildi", "group action was interrupted");
                    self.join = JoinState::Failed(message.into());
                }
            }
        }
    }

    fn setup_page(&mut self, ui: &mut Ui) {
        let Some(setup) = self.setup.clone() else {
            return;
        };
        if matches!(
            &self.repair,
            RepairState::Finished(RepairOutcome::SecureBoot)
        ) {
            self.secure_boot_page(ui);
            return;
        }
        match setup.driver {
            DriverState::Missing => self.missing_page(ui, &setup),
            DriverState::NotBuilt { .. } => self.not_built_page(ui, &setup),
            DriverState::Ready => match setup.group {
                GroupState::NotInGroup => self.not_in_group_page(ui, &setup),
                GroupState::NeedsLogin => self.needs_login_page(ui),
                GroupState::Fine => self.not_built_page(ui, &setup),
            },
        }
    }

    fn missing_page(&mut self, ui: &mut Ui, setup: &Setup) {
        let mut commands = Vec::new();
        let steps = [
            t(
                "1. Sürücüyü sayfadaki adımlarla kur.",
                "1. Install the driver with the steps on that page.",
            ),
            t("2. Bilgisayarı yeniden başlat.", "2. Restart the computer."),
            t("3. Solid Snek'i yeniden aç.", "3. Open Solid Snek again."),
        ];
        let link = setup.distro.download_link();
        message_page(
            ui,
            t(
                "Önce Razer sürücüsünü kur",
                "Install the Razer driver first",
            ),
            t(
                "Solid Snek cihazlarla OpenRazer'in ücretsiz sürücüsü üzerinden konuşur. Sürücü bu bilgisayarda yok.",
                "Solid Snek talks to devices through OpenRazer's free driver, and it is not on this computer.",
            ),
            |ui| {
                for step in steps {
                    ui.label(step);
                }
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if primary(ui, t("Kurulum sayfasını aç", "Open install page")) {
                        open_link(link);
                    }
                    if ui.button(t("Yeniden dene", "Try again")).clicked() {
                        commands.push(Command::Refresh);
                    }
                });
            },
        );
        for command in commands {
            self.queue(command);
        }
    }

    fn not_built_page(&mut self, ui: &mut Ui, setup: &Setup) {
        let mut commands = Vec::new();
        let mut start_repair = false;
        let mut reset_repair = false;
        let running = matches!(self.repair, RepairState::Running(_));
        let outcome = match &self.repair {
            RepairState::Finished(outcome) => Some(outcome.clone()),
            _ => None,
        };
        let pkexec = setup.pkexec;
        let headers = setup.distro.headers_command();
        let ctx = ui.ctx().clone();
        message_page(
            ui,
            t(
                "Sürücü yeni çekirdek için yeniden derlenmeli",
                "The driver must be rebuilt for the new kernel",
            ),
            t(
                "Sürücü kurulu ama çalışan çekirdek için derlenmemiş. Onar düğmesi onu yeniden derler.",
                "The driver is installed but not built for the running kernel. Repair rebuilds it.",
            ),
            |ui| {
                if running {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(t(
                            "Parola penceresi açılacak.",
                            "A password window will open.",
                        ));
                    });
                }
                match &outcome {
                    Some(RepairOutcome::NotAuthorised) => hint(
                        ui,
                        t(
                            "Onarılmadı: parola verilmedi.",
                            "Not repaired: the password was not given.",
                        ),
                    ),
                    Some(RepairOutcome::HeadersMissing) => {
                        ui.label(t(
                            "Çekirdek başlıkları eksik olabilir. Önce şunu kur:",
                            "The kernel headers are probably missing. Install them first:",
                        ));
                        if let Some(command) = headers {
                            copy_command(ui, command);
                        }
                    }
                    Some(RepairOutcome::Failed(error)) if !error.is_empty() => {
                        ui.colored_label(theme::WARNING, error);
                    }
                    _ => {}
                }
                if !running {
                    if pkexec {
                        ui.horizontal(|ui| {
                            if primary(ui, t("Onar", "Repair")) {
                                start_repair = true;
                            }
                            if ui.button(t("Yeniden dene", "Try again")).clicked() {
                                reset_repair = true;
                                commands.push(Command::Refresh);
                            }
                        });
                    } else {
                        ui.label(t(
                            "Bu komutları uçbirimde çalıştır:",
                            "Run these commands in a terminal:",
                        ));
                        copy_command(ui, driver::REPAIR_SUDO);
                        copy_command(ui, driver::RESTART_TEXT);
                        if ui.button(t("Yeniden dene", "Try again")).clicked() {
                            commands.push(Command::Refresh);
                        }
                    }
                }
            },
        );
        if start_repair {
            let (tx, rx) = channel();
            let run = self.run_repair;
            std::thread::spawn(move || {
                let outcome = run();
                tx.send(outcome).ok();
                ctx.request_repaint();
            });
            self.repair = RepairState::Running(rx);
        }
        if reset_repair {
            self.repair = RepairState::Idle;
        }
        for command in commands {
            self.queue(command);
        }
    }

    fn secure_boot_page(&mut self, ui: &mut Ui) {
        let mut reset_repair = false;
        message_page(
            ui,
            t(
                "Secure Boot sürücüyü engelliyor",
                "Secure Boot blocks the driver",
            ),
            t(
                "Secure Boot imzasız sürücünün yüklenmesini engelliyor. Sürücüyü imzala ya da bellenim ayarlarından Secure Boot'u kapat.",
                "Secure Boot stops the unsigned driver from loading. Sign the driver or turn Secure Boot off in the firmware settings.",
            ),
            |ui| {
                ui.hyperlink_to(
                    t("Sürücüyü imzala", "Sign the driver"),
                    driver::SIGNING_PAGE,
                );
                ui.add_space(6.0);
                ui.label(t(
                    "Secure Boot'u kapatmak için bilgisayarı yeniden başlatıp bellenim ayarlarına gir.",
                    "To turn Secure Boot off, restart into the firmware settings.",
                ));
                ui.add_space(8.0);
                if ui.button(t("Yeniden dene", "Try again")).clicked() {
                    reset_repair = true;
                }
            },
        );
        if reset_repair {
            self.repair = RepairState::Idle;
            self.queue(Command::Refresh);
        }
    }

    fn not_in_group_page(&mut self, ui: &mut Ui, setup: &Setup) {
        let mut commands = Vec::new();
        let mut start_join = false;
        let running = matches!(self.join, JoinState::Running(_));
        let failed = match &self.join {
            JoinState::Failed(error) => Some(error.clone()),
            _ => None,
        };
        let pkexec = setup.pkexec;
        let ctx = ui.ctx().clone();
        message_page(
            ui,
            t(
                "Kullanıcın Razer cihazlarını henüz kullanamaz",
                "Your user may not use Razer devices yet",
            ),
            t(
                "Cihaz izni için kullanıcının plugdev grubunda olması gerekir.",
                "Devices need your user to be in the plugdev group.",
            ),
            |ui| {
                if let Some(error) = &failed
                    && !error.is_empty()
                {
                    ui.colored_label(theme::WARNING, error);
                }
                if running {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(t(
                            "Parola penceresi açılacak.",
                            "A password window will open.",
                        ));
                    });
                }
                if !running {
                    if pkexec {
                        ui.horizontal(|ui| {
                            if primary(ui, t("Gruba ekle", "Add to group")) {
                                start_join = true;
                            }
                            if ui.button(t("Yeniden dene", "Try again")).clicked() {
                                commands.push(Command::Refresh);
                            }
                        });
                    } else {
                        ui.label(t(
                            "Bu komutu uçbirimde çalıştır:",
                            "Run this command in a terminal:",
                        ));
                        copy_command(ui, driver::GROUP_SUDO);
                        if ui.button(t("Yeniden dene", "Try again")).clicked() {
                            commands.push(Command::Refresh);
                        }
                    }
                }
            },
        );
        if start_join {
            let (tx, rx) = channel();
            let run = self.run_join;
            std::thread::spawn(move || {
                let result = run();
                tx.send(result).ok();
                ctx.request_repaint();
            });
            self.join = JoinState::Running(rx);
        }
        for command in commands {
            self.queue(command);
        }
    }

    fn needs_login_page(&mut self, ui: &mut Ui) {
        message_page(
            ui,
            t("Bir kez yeniden başlat", "Restart once"),
            t(
                "Bilgisayarı bir kez yeniden başlat (ya da oturumu kapatıp yeniden aç).",
                "Restart the computer (or log out and in) once.",
            ),
            |_| {},
        );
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

    /// Seçili cihazın ışığı ötekiyle ortaksa klavye ile farenin `devices` içindeki yerleri.
    fn shared(&self, snapshot: &Snapshot) -> Option<(usize, usize)> {
        let (keyboard, mouse) = desk::pair(snapshot)?;
        let chosen = [keyboard, mouse]
            .iter()
            .any(|index| Some(&snapshot.devices[*index].serial) == self.selected.as_ref());
        (chosen && self.tab == Tab::Light).then_some((keyboard, mouse))
    }

    fn device_page(&mut self, ui: &mut Ui, snapshot: &mut Snapshot) {
        let shared = self.shared(snapshot);
        let names = shared.map(|(keyboard, mouse)| {
            // "(Wireless)" gibi ekler iki adı yan yana sığdırmaz.
            let name = |index: usize| {
                let name = short_name(&snapshot.devices[index].name);
                name.split_once(" (").map_or(name, |(name, _)| name)
            };
            format!("{} + {}", name(keyboard), name(mouse))
        });
        let Some(device) = snapshot
            .devices
            .iter()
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

        // Cihaz sayfasında her zaman "Bu cihaz" bilgisi var.
        let has_performance = true;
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
                top: 12,
                bottom: 6,
            }))
            .show(ui, |ui| {
                let name = names.as_deref().unwrap_or(short_name(&device.name));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 26.0;
                    ui.set_height(40.0);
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
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        // İki cihazın adı dar pencerede sekmelerin altına girmesin.
                        let full = ui
                            .painter()
                            .layout_no_wrap(name.to_owned(), theme::display(30.0), theme::INK)
                            .size()
                            .x;
                        let size = 30.0 * (ui.available_width() / full).min(1.0);
                        ui.label(RichText::new(name).font(theme::display(size.floor())));
                    });
                });
                if let Some(error) = &self.command_error {
                    let prefix = t("Uygulanamadı", "Not applied");
                    ui.colored_label(theme::WARNING, format!("{prefix}: {error}"));
                }
            });
        match shown {
            Tab::Light => match shared {
                Some((keyboard, mouse)) => self.shared_page(ui, snapshot, keyboard, mouse),
                None => self.light_page(ui, snapshot),
            },
            Tab::Performance => {
                let Some(device) = selected_device(snapshot, self.selected.as_deref()) else {
                    return;
                };
                let picture = self.picture(device_source(device));
                for command in
                    performance::page(ui, device, &mut self.pair_choice, picture.as_ref())
                {
                    self.queue(command);
                }
            }
        }
    }

    /// Klavye ile fare yerlerinde durur, ışık birinden ötekine geçer.
    fn shared_page(&mut self, ui: &mut Ui, snapshot: &mut Snapshot, keyboard: usize, mouse: usize) {
        let time = self
            .motion
            .then(|| preview::animation_time(self.desk.tempo));
        let streamed = Scene::new(snapshot, self.desk).is_some_and(|scene| scene.needs_frames());
        let device = &mut snapshot.devices[keyboard];
        let main = |device: &Device| {
            let state = device.zones.iter().find(|state| state.zone == Zone::Main);
            state.cloned()
        };
        let before = main(device).and_then(|state| state.brightness);
        controls_panel(ui, |ui| {
            self.controls(ui, device, Zone::Main, time, true, streamed)
        });

        // Ayarlar klavyenindir; fare de aynı efekti gösteriyor sayılır.
        let Some(shown) = main(device) else { return };
        // Farenin logosu ve tekerleği ayrı kısılır; burada ayrı ayarları olmadığı için onlar da uyar.
        if let Some(percent) = shown.brightness.filter(|_| shown.brightness != before) {
            let mouse = &mut snapshot.devices[mouse];
            for state in &mut mouse.zones {
                if state.zone.shows_charge() {
                    continue;
                }
                if let Some(brightness) = &mut state.brightness {
                    *brightness = percent;
                    self.queue(Command::Brightness {
                        serial: mouse.serial.clone(),
                        zone: state.zone,
                        percent,
                    });
                }
            }
            // Eşitleme her değeri ötekine de yazar: belirleyici olan klavye sonda.
            self.queue(Command::Brightness {
                serial: snapshot.devices[keyboard].serial.clone(),
                zone: Zone::Main,
                percent,
            });
        }
        let twin = snapshot.devices[mouse]
            .zones
            .iter_mut()
            .find(|state| state.zone == Zone::Main);
        if let Some(twin) = twin
            && shown.current.is_some_and(|now| twin.effects.contains(&now))
        {
            twin.current = shown.current;
            twin.args = shown.args;
        }
        // "Tuş tuş" seçildiyse ortak ışık biter; sıradaki karede klavyenin sayfası açılır.
        let Some(scene) = Scene::new(snapshot, self.desk) else {
            ui.ctx().request_repaint();
            return;
        };
        let brightness = Light::of(&shown, None, None).brightness;
        let [on_keyboard, on_mouse] = scene.lights(brightness, time);
        if self.motion && self.focused && on_keyboard.moves() {
            ui.ctx().request_repaint_after(FRAME);
        }
        copper_panel(
            ui,
            &Light {
                area: WHOLE,
                ..on_keyboard
            },
        );
        egui::CentralPanel::default()
            .frame(Frame::new().inner_margin(Margin::symmetric(MARGIN, 14)))
            .show(ui, |ui| {
                let hint = t(
                    "Klavyeyi ve fareyi masandaki yerlerine sürükle.",
                    "Drag the keyboard and mouse to where they sit on your desk.",
                );
                ui.horizontal(|ui| {
                    ui.label(RichText::new(hint).color(theme::MUTED));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        self.zoom_buttons(ui);
                    });
                });
                self.desk_stage(ui, &snapshot.devices[keyboard], &on_keyboard, &on_mouse);
            });
    }

    fn zoom_buttons(&mut self, ui: &mut Ui) {
        for (sign, label, desk) in [
            ("+", t("Yakınlaştır", "Zoom in"), self.desk.closer()),
            ("−", t("Uzaklaştır", "Zoom out"), self.desk.farther()),
        ] {
            let button = egui::Button::new(sign).min_size(vec2(34.0, 0.0));
            let enabled = desk.is_some();
            let response = ui.add_enabled(enabled, button).on_hover_text(label);
            response.widget_info(|| {
                egui::WidgetInfo::labeled(egui::accesskit::Role::Button, enabled, label)
            });
            if let Some(desk) = desk.filter(|_| response.clicked()) {
                self.desk = desk;
                self.queue(Command::SaveDesk(desk));
            }
        }
    }

    fn desk_stage(
        &mut self,
        ui: &mut Ui,
        keyboard: &Device,
        on_keyboard: &Light<'_>,
        on_mouse: &Light<'_>,
    ) {
        let area = ui.available_rect_before_wrap();
        let size = self.desk.size();
        let unit = (area.size() / size).min_elem();
        let origin = area.center() - size * unit / 2.0;
        let items = [
            (Item::Keyboard, t("Klavyenin yeri", "Keyboard position")),
            (Item::Mouse, t("Farenin yeri", "Mouse position")),
        ];
        for (item, label) in items {
            let on_screen = |desk: &Desk| {
                let rect = desk.rect(item);
                Rect::from_min_size(origin + rect.min.to_vec2() * unit, rect.size() * unit)
            };
            let id = Id::unique(("desk", label));
            let response = ui.interact(on_screen(&self.desk), id, Sense::click_and_drag());
            response.widget_info(|| {
                egui::WidgetInfo::labeled(egui::accesskit::Role::Button, true, label)
            });
            let center = on_screen(&self.desk).center();
            let mut by = egui::Vec2::ZERO;
            if let Some(pointer) = response
                .interact_pointer_pos()
                .filter(|_| response.dragged())
            {
                if response.drag_started() {
                    let pressed = ui.input(|input| input.pointer.press_origin());
                    self.grab = pressed.unwrap_or(pointer) - center;
                }
                // Cihaz engele takılsa da imleci izler, imleç öbür yana geçince o da geçer.
                by = (pointer - self.grab - center) / unit;
            }
            if response.has_focus() {
                // Ok tuşları odağı gezdirmek yerine cihazı kaydırır.
                let filter = egui::EventFilter {
                    horizontal_arrows: true,
                    vertical_arrows: true,
                    ..Default::default()
                };
                ui.memory_mut(|memory| memory.set_focus_lock_filter(id, filter));
                by += ui.input(|input| {
                    let pressed = |key| f32::from(input.num_presses(key) as u8);
                    vec2(
                        pressed(egui::Key::ArrowRight) - pressed(egui::Key::ArrowLeft),
                        pressed(egui::Key::ArrowDown) - pressed(egui::Key::ArrowUp),
                    ) * 0.5
                });
            }
            if by != egui::Vec2::ZERO {
                self.desk.shift(item, by);
                if !response.dragged() {
                    self.queue(Command::SaveDesk(self.desk));
                }
            }
            if response.drag_stopped() {
                self.queue(Command::SaveDesk(self.desk));
            }
            if response.dragged() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            } else if response.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
            }
            let rect = on_screen(&self.desk);
            if response.hovered() || response.dragged() {
                ui.painter().rect_filled(rect, 10.0, theme::PANEL);
            }
            focus_ring(ui, &response, rect, 10);
            match item {
                Item::Keyboard => {
                    let keys = Keyboard::new(keyboard.layout.as_deref(), true);
                    preview::keyboard(ui.painter(), rect, &keys, on_keyboard, true);
                }
                Item::Mouse => preview::lit_mouse(ui.painter(), rect, on_mouse),
            }
        }
    }

    fn light_page(&mut self, ui: &mut Ui, snapshot: &mut Snapshot) {
        let Some(device) = selected_device(snapshot, self.selected.as_deref()) else {
            return;
        };
        let zone = self
            .zones
            .get(&device.serial)
            .copied()
            .filter(|zone| device.zones.iter().any(|state| state.zone == *zone))
            .or_else(|| device.zones.first().map(|state| state.zone));
        let Some(mut zone) = zone else { return };
        let time = self.motion.then(|| preview::animation_time(Tempo::Normal));

        controls_panel(ui, |ui| self.controls(ui, device, zone, time, false, false));

        let Some(state) = device.zones.iter().find(|state| state.zone == zone) else {
            return;
        };
        let light = Light::of(state, device.keys.as_ref(), time);
        if self.motion && self.focused && light.moves() {
            ui.ctx().request_repaint_after(FRAME);
        }
        copper_panel(ui, &light);

        egui::CentralPanel::default()
            .frame(Frame::new().inner_margin(Margin::symmetric(MARGIN, 14)))
            .show(ui, |ui| {
                if device.zones.len() > 1 {
                    ui.horizontal_wrapped(|ui| {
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

    /// `shared` ise ayarlar iki cihaza birden gider ve seken ışık da sunulur.
    fn controls(
        &mut self,
        ui: &mut Ui,
        device: &mut Device,
        zone: Zone,
        time: Option<f32>,
        shared: bool,
        streamed: bool,
    ) {
        let serial = device.serial.clone();
        let Some(state) = device.zones.iter_mut().find(|state| state.zone == zone) else {
            return;
        };
        // Tuş tuş renk bütün klavyeyi kaplar, tek bir bölgeye verilmez.
        let mut keys = device.keys.as_mut().filter(|_| zone == Zone::Main);

        if !state.effects.is_empty() {
            let can_bounce = shared && state.effects.contains(&Effect::Static);
            let picked = tiles(
                ui,
                state,
                keys.as_deref(),
                can_bounce.then_some(self.desk.bounce),
                time,
            );
            if can_bounce && let Some(picked) = &picked {
                let bounce = matches!(picked, Picked::Bounce);
                if self.desk.bounce != bounce {
                    self.desk.bounce = bounce;
                    self.queue(Command::SaveDesk(self.desk));
                }
            }
            match picked {
                // Pencere kapanınca cihazlar aynı renkte sabit yanar.
                Some(Picked::Bounce) => {
                    state.current = Some(Effect::Static);
                    self.queue(effect_command(&serial, state));
                }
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
        if streamed {
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(t("Hız", "Speed"));
                for (tempo, label) in [
                    (Tempo::Slowest, t("Çok yavaş", "Very slow")),
                    (Tempo::Slow, t("Yavaş", "Slow")),
                    (Tempo::Normal, t("Normal", "Normal")),
                    (Tempo::Fast, t("Hızlı", "Fast")),
                    (Tempo::Fastest, t("Çok hızlı", "Very fast")),
                ] {
                    if chip(ui, self.desk.tempo == tempo, label) && self.desk.tempo != tempo {
                        self.desk.tempo = tempo;
                        self.queue(Command::SaveDesk(self.desk));
                    }
                }
            });
            if self.desk.tempo != Tempo::Normal && !self.preferences.background {
                ui.add_space(4.0);
                hint(
                    ui,
                    t(
                        "Pencere kapanınca cihazlar kendi hızına döner. Sürmesi için Ayarlar'dan \"Arka planda açık tut\"u aç.",
                        "When the window closes, the devices return to their own speed. To keep it, turn on \"Keep running in the background\" in Settings.",
                    ),
                );
            }
        }
        if let Some(percent) = &mut state.brightness {
            let changed = ui.horizontal(|ui| brightness_row(ui, percent)).inner;
            if changed {
                let percent = *percent;
                self.queue(Command::Brightness {
                    serial: serial.clone(),
                    zone,
                    percent,
                });
            }
        }
        if zone == Zone::Main && (device.charge_effect || device.charge_colour) {
            ui.add_space(8.0);
            if device.charge_effect {
                ui.horizontal_wrapped(|ui| {
                    ui.label(t("Şarj ışığı", "Charging light"));
                    let selected = self.charge_effect.get(&serial).copied();
                    for (value, label) in [
                        (false, t("Cihaz efekti", "Device effect")),
                        (true, t("Şarj rengi", "Charge color")),
                    ] {
                        if chip(ui, selected == Some(value), label) {
                            self.charge_effect.insert(serial.clone(), value);
                            self.queue(Command::ChargeEffect {
                                serial: serial.clone(),
                                colour: value,
                            });
                        }
                    }
                });
            }
            if device.charge_colour {
                if device.charge_effect {
                    ui.add_space(4.0);
                }
                ui.horizontal_wrapped(|ui| {
                    if color_field(
                        ui,
                        t("Şarj rengini seç", "Pick charge color"),
                        &mut self.charge_colour.0,
                    ) {
                        self.queue(Command::ChargeColour {
                            serial: serial.clone(),
                            colour: self.charge_colour,
                        });
                    }
                });
            }
        }
        let has_logo_zone = device.zones.iter().any(|state| state.zone == Zone::Logo);
        if (zone == Zone::Logo || !has_logo_zone)
            && let Some(active) = &mut device.logo_active
        {
            ui.add_space(8.0);
            let changed = switch_row(
                ui,
                active,
                t("Logo ışığı", "Logo light"),
                t(
                    "Kapalıyken logo yanmaz.",
                    "The logo stays dark when this is off.",
                ),
            )
            .changed();
            if changed {
                self.queue(Command::LogoActive {
                    serial,
                    active: *active,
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

fn selected_device<'a>(
    snapshot: &'a mut Snapshot,
    selected: Option<&str>,
) -> Option<&'a mut Device> {
    snapshot
        .devices
        .iter_mut()
        .find(|device| Some(device.serial.as_str()) == selected)
}

fn controls_panel(ui: &mut Ui, controls: impl FnOnce(&mut Ui)) {
    Panel::bottom("controls")
        .show_separator_line(false)
        .resizable(false)
        .frame(Frame::new().fill(theme::PANEL).inner_margin(Margin {
            left: MARGIN,
            right: MARGIN,
            top: 20,
            bottom: 22,
        }))
        .show(ui, controls);
}

fn copper_panel(ui: &mut Ui, light: &Light<'_>) {
    Panel::bottom("copper")
        .exact_size(24.0)
        .show_separator_line(false)
        .resizable(false)
        .frame(Frame::new())
        .show(ui, |ui| {
            let rect = ui.max_rect();
            preview::copper_strip(ui.painter(), rect, light);
        });
}

enum Picked {
    Effect(Effect),
    Bounce,
    Keys,
}

/// Efekt karoları; tıklananı döndürür.
fn tiles(
    ui: &mut Ui,
    state: &ZoneState,
    keys: Option<&KeyColors>,
    bounce: Option<bool>,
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
    let count = families.len() + usize::from(keys.is_some()) + usize::from(bounce.is_some());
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
    let bounce_shown = bounce == Some(true) && state.current == Some(Effect::Static);
    let brightness = state
        .brightness
        .map_or(1.0, |percent| percent as f32 / 100.0);
    let light = |pattern| Light {
        pattern,
        // Işık kısıkken de karolar tanınabilsin.
        brightness: brightness.max(0.3),
        time,
        area: WHOLE,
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
                let selected = !keys_shown && !bounce_shown && state.current == Some(effect);
                let shown = light(Pattern::Effect(effect, state.args));
                let label = t(family.name.0, family.name.1);
                if tile(ui, size, selected, label, &shown).clicked() {
                    picked = Some(Picked::Effect(effect));
                }
                next(ui);
                if effect == Effect::Static && bounce.is_some() {
                    let light = light(Pattern::Bounce(state.args.color, Track::ACROSS));
                    let label = t("Sekme", "Bounce");
                    if tile(ui, size, bounce_shown, label, &light).clicked() {
                        picked = Some(Picked::Bounce);
                    }
                    next(ui);
                }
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
            let (turkish, english) = variant_label(*variant);
            if chip(ui, *variant == effect, t(turkish, english)) {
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
            t("Parıltı hızı", "Twinkle speed")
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
            [t("Sağa", "To the right"), t("Sola", "To the left")]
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
        2 => {
            changed |= color_field(ui, t("1. renk", "Color 1"), &mut args.color.0);
            if width < 640.0 {
                ui.end_row();
            } else {
                ui.add_space(14.0);
            }
            changed |= color_field(ui, t("2. renk", "Color 2"), &mut args.color2.0);
        }
        _ => {
            changed |= color_field(ui, t("1. renk", "Color 1"), &mut args.color.0);
            if width < 700.0 {
                ui.end_row();
            } else {
                ui.add_space(14.0);
            }
            changed |= color_field(ui, t("2. renk", "Color 2"), &mut args.color2.0);
            ui.end_row();
            changed |= color_field(ui, t("3. renk", "Color 3"), &mut args.color3.0);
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
        (1, ("Hızlı parıltı", "Fast twinkle")),
        (2, ("Orta parıltı", "Medium twinkle")),
        (3, ("Yavaş parıltı", "Slow twinkle")),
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
        let twins = keyboard
            .keys
            .iter()
            .filter(|other| other.label == key.label);
        let label = if key.label.is_empty() {
            t("Boşluk", "Space").to_owned()
        } else if twins.count() > 1 {
            // Ekran okuyucuda iki Shift birbirinden ayrılsın.
            let (row, column) = (key.row + 1, key.column);
            let place = fill(
                t("{}. satır {}. sütun", "row {} column {}"),
                &[&row.to_string(), &column.to_string()],
            );
            format!("{}, {place}", key.label)
        } else {
            key.label.to_owned()
        };
        if item(*rect, id.with(index), &label) {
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

fn open_link(url: &'static str) {
    let Ok(mut child) = std::process::Command::new("xdg-open")
        .arg(url)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
    else {
        return;
    };
    // Çocuk kapanınca zombi kalmasın.
    std::thread::spawn(move || {
        let _ = child.wait();
    });
}

fn copy_command(ui: &mut Ui, command: &str) {
    ui.horizontal_wrapped(|ui| {
        ui.add(egui::Label::new(RichText::new(command).monospace()).wrap());
        if ui.button(t("Kopyala", "Copy")).clicked() {
            ui.ctx().copy_text(command.to_owned());
        }
    });
}

/// Sayfa başlığı ve durumu; resim varsa sağ üstte yanlarında durur.
fn page_header(ui: &mut Ui, title: &str, status: &str, picture: Option<&TextureHandle>) {
    const GAP: f32 = 24.0;
    const MIN_TEXT: f32 = 260.0;
    // Kısa pencerede resim küçülür ki alttaki denetimler görünümde kalsın.
    let max_height = (ui.ctx().content_rect().height() - 520.0).clamp(110.0, 180.0);
    let shown = picture.and_then(|texture| {
        let size = pictures::fit(texture, vec2(260.0, max_height));
        (ui.available_width() >= size.x + GAP + MIN_TEXT).then_some((texture, size))
    });
    if let Some((texture, size)) = shown {
        let text_width = ui.available_width() - size.x - GAP;
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            ui.vertical(|ui| {
                ui.set_width(text_width);
                ui.label(RichText::new(title).font(theme::display(30.0)));
                ui.add_space(8.0);
                ui.label(RichText::new(status).color(theme::MUTED));
            });
            let (_, rect) = ui.allocate_space(size);
            pictures::paint(ui, rect, texture, 12);
        });
    } else {
        ui.label(RichText::new(title).font(theme::display(30.0)));
        ui.add_space(8.0);
        ui.label(RichText::new(status).color(theme::MUTED));
    }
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
        area: WHOLE,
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
                Ok(result) => {
                    if result.is_ok() {
                        self.queue(Command::RefreshHeadset);
                    }
                    self.pairing = Pairing::Finished(result);
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => {
                    let message = t("eşleştirme yarıda kesildi", "pairing was interrupted");
                    self.pairing = Pairing::Finished(Err(message.into()));
                }
            }
        }
    }

    fn receive_service_action(&mut self) {
        if let service::Action::Running(receiver) = &self.service.action {
            match receiver.try_recv() {
                Ok(result) => {
                    self.service.action = service::Action::Finished(result);
                    self.queue(Command::Refresh);
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => {
                    let message = t(
                        "servis işlemi yarıda kesildi",
                        "the service action was interrupted",
                    );
                    self.service.action = service::Action::Finished(Err(message.to_owned()));
                    self.queue(Command::Refresh);
                }
            }
        }
    }

    fn receive_tray_action(&mut self) {
        if let settings::Action::Running(result) = &self.tray_action {
            match result.try_recv() {
                Ok(result) => {
                    self.tray_action = settings::Action::Finished(result);
                    self.queue(Command::Refresh);
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => {
                    let message = t(
                        "eklenti işlemi yarıda kesildi",
                        "the extension action was interrupted",
                    );
                    self.tray_action = settings::Action::Finished(Err(message.into()));
                    self.queue(Command::Refresh);
                }
            }
        }
    }

    fn headset_page(&mut self, ui: &mut Ui) {
        let Some(headset) = self.headset.as_ref() else {
            return;
        };
        let title = short_name(&headset.name).to_owned();
        let status = headset_status(headset);
        let picture = self.picture(headset_source(headset));
        let mut commands = Vec::new();
        let mut open_settings = false;
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            Frame::new()
                .inner_margin(Margin::symmetric(MARGIN, 20))
                .show(ui, |ui| {
                    ui.set_max_width(ui.available_width().min(720.0));
                    page_header(ui, &title, &status, picture.as_ref());
                    ui.add_space(22.0);
                    if let Some(audio) = self.audio.as_mut() {
                        audio_section(ui, Channel::Microphone, &mut audio.microphone, &mut commands);
                        ui.add_space(SECTION_GAP);
                        audio_section(ui, Channel::Sound, &mut audio.sound, &mut commands);
                    } else {
                        hint(
                            ui,
                            t(
                                "Kulaklığın ses aygıtı yok: alıcıyı yeni taktıysan bekle ya da pactl kur.",
                                "The headset's sound device is missing: wait if the receiver was just plugged in, or install pactl.",
                            ),
                        );
                    }
                    ui.add_space(SECTION_GAP);
                    ui.horizontal(|ui| {
                        hint(
                            ui,
                            t("Eşleştirme Ayarlar'da.", "Pairing is in Settings."),
                        );
                        if ui.button(t("Ayarlar'ı aç", "Open Settings")).clicked() {
                            open_settings = true;
                        }
                    });
                });
        });
        for command in commands {
            self.queue(command);
        }
        if open_settings {
            self.page = Page::Settings;
        }
        self.refresh_audio(ui);
    }

    fn microphone_page(&mut self, ui: &mut Ui) {
        let source = self.microphone.as_ref().and_then(microphone_source);
        let picture = self.picture(source);
        let Some(microphone) = self.microphone.as_mut() else {
            return;
        };
        let title = short_name(&microphone.name).to_owned();
        let mut commands = Vec::new();
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            Frame::new()
                .inner_margin(Margin::symmetric(MARGIN, 20))
                .show(ui, |ui| {
                    ui.set_max_width(ui.available_width().min(720.0));
                    page_header(
                        ui,
                        &title,
                        t("USB mikrofon", "USB microphone"),
                        picture.as_ref(),
                    );
                    ui.add_space(22.0);
                    audio_section(ui, Channel::Seiren, &mut microphone.control, &mut commands);
                });
        });
        for command in commands {
            self.queue(command);
        }
        self.refresh_audio(ui);
    }

    /// Açık ses sayfası aygıt durumunu sık sık yoklar; sayfa kapanınca bu durur.
    fn refresh_audio(&mut self, ui: &Ui) {
        if self.audio_check.elapsed() >= AUDIO_REFRESH {
            self.audio_check = Instant::now();
            self.queue(Command::RefreshAudio);
        }
        ui.ctx().request_repaint_after(AUDIO_REFRESH);
    }
}

/// Ses düzeni: başlık, açma/kapama anahtarı (sessize alma) ve düzey kaydırıcısı.
fn audio_section(
    ui: &mut Ui,
    channel: Channel,
    control: &mut Control,
    commands: &mut Vec<Command>,
) {
    let (title, switch_label, switch_hint, slider_name) = match channel {
        Channel::Microphone | Channel::Seiren => (
            t("Mikrofon", "Microphone"),
            t("Mikrofon açık", "Microphone on"),
            t(
                "Kapalıyken seni kimse duymaz.",
                "When off, no one can hear you.",
            ),
            t("Mikrofon düzeyi", "Microphone level"),
        ),
        Channel::Sound => (
            t("Ses", "Sound"),
            t("Ses açık", "Sound on"),
            t(
                "Kapalıyken kulaklık ses çıkarmaz.",
                "When off, the headset makes no sound.",
            ),
            t("Ses düzeyi", "Volume"),
        ),
    };
    heading(ui, title);
    ui.add_space(4.0);
    let mut on = !control.muted;
    if switch_row(ui, &mut on, switch_label, switch_hint).changed() {
        control.muted = !on;
        commands.push(Command::AudioMute {
            channel,
            muted: control.muted,
        });
    }
    ui.add_space(4.0);
    let level =
        Slider::new(&mut control.volume, 0..=100).custom_formatter(|value, _| percent_text(value));
    if slider(ui, level, slider_name) {
        commands.push(Command::AudioVolume {
            channel,
            percent: control.volume,
        });
    }
}

/// Ayarlar sayfasındaki anahtarlar gibi yazısı başlıklarla aynı hizada başlar.
fn switch_row(ui: &mut Ui, on: &mut bool, label: &str, hint: &str) -> egui::Response {
    Frame::new()
        .outer_margin(Margin::symmetric(-12, 0))
        .show(ui, |ui| switch(ui, on, label, hint))
        .inner
}

fn short_name(name: &str) -> &str {
    name.strip_prefix("Razer ").unwrap_or(name)
}

fn microphone_hint(microphone: &Microphone) -> &'static str {
    if microphone.control.muted {
        t("Sessizde", "Muted")
    } else {
        t("Açık", "On")
    }
}

fn headset_hint(headset: &Headset) -> String {
    match &headset.battery {
        Some(battery) if battery.percent.is_some() => {
            fill(t("Pil {}", "Battery {}"), &[&battery_text(*battery)])
        }
        Some(_) => t("okunamadı", "unknown").to_owned(),
        None => t("Kapalı", "Off").to_owned(),
    }
}

fn headset_status(headset: &Headset) -> String {
    match &headset.battery {
        Some(battery) if battery.percent.is_some() => fill(
            t("Pil yaklaşık {}", "Battery about {}"),
            &[&battery_text(*battery)],
        ),
        Some(_) => t(
            "Kulaklığın durumu okunamadı",
            "Could not read the headset status",
        )
        .to_owned(),
        None => t(
            "Kulaklık kapalı ya da menzil dışında.",
            "The headset is off or out of range.",
        )
        .to_owned(),
    }
}

fn subtitle(device: &Device) -> String {
    if let Some(battery) = device.battery {
        return fill(t("Pil {}", "Battery {}"), &[&battery_text(battery)]);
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
    fill(t("%{}", "{}%"), &[&format!("{percent:.0}")])
}

pub fn battery_text(battery: Battery) -> String {
    let level = battery
        .percent
        .map_or_else(|| t("okunamadı", "unknown").to_owned(), percent_text);
    if battery.charging {
        fill(t("{} (şarj oluyor)", "{} (charging)"), &[&level])
    } else {
        level
    }
}

#[cfg(test)]
mod tests;
