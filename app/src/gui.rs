//! egui penceresi. D-Bus çağrıları ayrı iş parçacığında yapılır ki pencere donmasın.

use std::collections::HashMap;
use std::ops::RangeInclusive;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError, channel};
use std::time::Duration;

use anyhow::{Result, anyhow};
use eframe::egui::{self, Color32, RichText, Slider};

use crate::daemon::{
    Battery, Client, Command, Device, DpiStages, Effect, EffectArgs, IDLE_MINUTES,
    LOW_BATTERY_PERCENT, MAX_DPI_STAGES, Setting, Settings, Snapshot, Zone, ZoneState,
};
use crate::pairing;

const GREEN: Color32 = Color32::from_rgb(0x44, 0xD6, 0x2C);
const WARNING: Color32 = Color32::from_rgb(0xFF, 0x7A, 0x5C);
/// Cihazlar eşleşmeyi bildirmez; bilinen tek şey komutların kabul edildiğidir.
pub const PAIR_SENT: &str = "Komutlar gönderildi. Kabloyu çıkar, kulaklığı kapatıp aç: \
    bağlanırsa eşleştirme tamamdır.";
const LIGHT_OFF: &str = "Parlaklık 0: ışık kapalı, seçtiğin renk görünmez.";
const REFRESH_INTERVAL: Duration = Duration::from_secs(30);

struct Update {
    snapshot: Result<Snapshot, String>,
    /// Bu güncellemeyi bir komut tetiklediyse onun sonucu.
    command: Option<Result<(), String>>,
}

pub fn run() -> Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_app_id("rustyrazer")
            .with_inner_size([860.0, 600.0])
            .with_min_inner_size([560.0, 360.0]),
        ..Default::default()
    };
    eframe::run_native(
        "RustyRazer",
        options,
        Box::new(|cc| {
            let (command_tx, command_rx) = channel();
            let (update_tx, update_rx) = channel();
            let ctx = cc.egui_ctx.clone();
            std::thread::spawn(move || worker(&command_rx, &update_tx, &ctx));
            Ok(Box::new(App::new(&cc.egui_ctx, command_tx, update_rx)))
        }),
    )
    .map_err(|error| anyhow!("pencere açılamadı: {error}"))
}

fn worker(commands: &Receiver<Command>, updates: &Sender<Update>, ctx: &egui::Context) {
    let mut result = None;
    loop {
        let client = Client::connect();
        let snapshot = client
            .as_ref()
            .map_err(|error| format!("{error:#}"))
            .and_then(|client| client.snapshot().map_err(|error| format!("{error:#}")));
        let update = Update {
            snapshot,
            command: result.take(),
        };
        if updates.send(update).is_err() {
            return;
        }
        ctx.request_repaint();

        match commands.recv_timeout(REFRESH_INTERVAL) {
            Ok(command) => {
                result = Some(
                    client
                        .and_then(|client| client.run(&command))
                        .map_err(|error| format!("{error:#}")),
                );
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

enum Pairing {
    Idle,
    Running(Receiver<Result<(), String>>),
    Finished(Result<(), String>),
}

struct App {
    commands: Sender<Command>,
    updates: Receiver<Update>,
    /// İlk yanıt gelene kadar `None`.
    snapshot: Option<Result<Snapshot, String>>,
    command_error: Option<String>,
    selected: Option<String>,
    /// Daemon'a henüz gönderilmemiş efekt seçimleri.
    drafts: HashMap<(String, Zone), (Effect, EffectArgs)>,
    pairing: Pairing,
    pairing_open: bool,
}

impl App {
    fn new(ctx: &egui::Context, commands: Sender<Command>, updates: Receiver<Update>) -> Self {
        ctx.set_theme(egui::Theme::Dark);
        ctx.all_styles_mut(|style| {
            style.visuals.selection.bg_fill = Color32::from_rgb(0x1F, 0x5C, 0x17);
            style.visuals.selection.stroke.color = Color32::WHITE;
            style.visuals.hyperlink_color = GREEN;
            style.spacing.item_spacing = egui::vec2(8.0, 8.0);
            style.spacing.slider_width = 260.0;
        });
        Self {
            commands,
            updates,
            snapshot: None,
            command_error: None,
            selected: None,
            drafts: HashMap::new(),
            pairing: Pairing::Idle,
            pairing_open: false,
        }
    }

    fn receive(&mut self, ctx: &egui::Context) {
        // Sürüklenen kaydırıcının değeri altından değişmesin.
        if ctx.input(|input| input.pointer.any_down()) {
            return;
        }
        for update in self.updates.try_iter() {
            if let Some(result) = update.command {
                self.command_error = result.err();
            }
            self.snapshot = Some(update.snapshot);
        }
    }

    fn send(&mut self, command: Command) {
        if self.commands.send(command).is_err() {
            self.command_error = Some("arka plan iş parçacığı durdu, uygulamayı yeniden aç".into());
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.receive(ui.ctx());
        let mut commands = Vec::new();

        egui::Panel::left("devices")
            .default_size(240.0)
            .show(ui, |ui| self.sidebar(ui, &mut commands));
        egui::CentralPanel::default().show(ui, |ui| {
            if let Some(error) = &self.command_error {
                ui.colored_label(WARNING, format!("Komut uygulanamadı: {error}"));
            }
            egui::ScrollArea::vertical()
                .auto_shrink(false)
                .show(ui, |ui| self.content(ui, &mut commands));
        });

        self.pairing_window(ui.ctx());

        for command in commands {
            self.send(command);
        }
    }
}

impl App {
    fn sidebar(&mut self, ui: &mut egui::Ui, commands: &mut Vec<Command>) {
        ui.add_space(8.0);
        ui.heading(RichText::new("RustyRazer").color(GREEN).strong());
        ui.separator();
        if let Some(Ok(snapshot)) = &mut self.snapshot {
            for device in &snapshot.devices {
                let selected = self.selected.as_ref() == Some(&device.serial);
                let mut text = device.name.clone();
                if let Some(battery) = device.battery {
                    text = format!("{text}\nPil {}", battery_text(battery));
                }
                if ui.selectable_label(selected, text).clicked() {
                    self.selected = Some(device.serial.clone());
                }
            }
            ui.separator();
            if ui
                .checkbox(
                    &mut snapshot.sync_effects,
                    "Efekt ve parlaklığı tüm cihazlara uygula",
                )
                .changed()
            {
                commands.push(Command::SyncEffects(snapshot.sync_effects));
            }
        }
        if ui.button("Yenile").clicked() {
            commands.push(Command::Refresh);
        }
        if ui.button("Nari eşleştir").clicked() {
            self.pairing_open = true;
        }
    }

    fn pairing_window(&mut self, ctx: &egui::Context) {
        if let Pairing::Running(result) = &self.pairing {
            match result.try_recv() {
                Ok(result) => self.pairing = Pairing::Finished(result),
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => {
                    self.pairing = Pairing::Finished(Err("eşleştirme yarıda kesildi".into()));
                }
            }
        }
        let mut start = false;
        egui::Window::new("Nari eşleştirme")
            .open(&mut self.pairing_open)
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.label("1. USB alıcısını tak.");
                ui.label("2. Kulaklığı şarj kablosuyla bilgisayara bağla ve aç.");
                match &self.pairing {
                    Pairing::Idle => {}
                    Pairing::Running(_) => {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label("Eşleştiriliyor, kabloyu çıkarma.");
                        });
                        return;
                    }
                    Pairing::Finished(Ok(())) => {
                        ui.colored_label(GREEN, PAIR_SENT);
                    }
                    Pairing::Finished(Err(error)) => {
                        ui.colored_label(WARNING, error.as_str());
                    }
                }
                start = ui.button("Eşleştir").clicked();
            });
        if start {
            let (tx, rx) = channel();
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                let result = pairing::pair_nari().map_err(|error| format!("{error:#}"));
                // Pencere kapandıysa sonucu bekleyen kimse yoktur.
                tx.send(result).ok();
                ctx.request_repaint();
            });
            self.pairing = Pairing::Running(rx);
        }
    }

    fn content(&mut self, ui: &mut egui::Ui, commands: &mut Vec<Command>) {
        let snapshot = match &mut self.snapshot {
            None => {
                ui.spinner();
                return;
            }
            Some(Err(error)) => {
                ui.colored_label(WARNING, error.as_str());
                return;
            }
            Some(Ok(snapshot)) => snapshot,
        };
        let index = snapshot
            .devices
            .iter()
            .position(|device| Some(&device.serial) == self.selected.as_ref())
            .unwrap_or(0);
        let Some(device) = snapshot.devices.get_mut(index) else {
            ui.label("Cihaz bulunamadı.");
            return;
        };
        self.selected = Some(device.serial.clone());

        ui.heading(device.name.as_str());
        ui.weak(match &device.firmware {
            Some(firmware) => format!("Seri no {} · yazılım {firmware}", device.serial),
            None => format!("Seri no {}", device.serial),
        });
        dpi_section(ui, device, commands);
        settings_section(ui, device, commands);
        for state in &mut device.zones {
            let draft = self
                .drafts
                .entry((device.serial.clone(), state.zone))
                .or_insert_with(|| {
                    let first = if state.effects.contains(&Effect::Static) {
                        Effect::Static
                    } else {
                        state.effects.first().copied().unwrap_or(Effect::None)
                    };
                    (first, EffectArgs::default())
                });
            zone_section(ui, &device.serial, state, draft, commands);
        }
    }
}

fn dpi_section(ui: &mut egui::Ui, device: &mut Device, commands: &mut Vec<Command>) {
    let Some(dpi) = &mut device.dpi else { return };
    ui.group(|ui| {
        ui.set_width(ui.available_width());
        let range = dpi.range();
        let mut committed = false;
        if dpi.single_axis || dpi.x == dpi.y {
            let slider = Slider::new(&mut dpi.x, range)
                .step_by(50.0)
                .logarithmic(true)
                .text("DPI");
            committed |= is_committed(&ui.add(slider));
            dpi.y = if dpi.single_axis { 0 } else { dpi.x };
        } else {
            for (axis, value) in [("X", &mut dpi.x), ("Y", &mut dpi.y)] {
                let slider = Slider::new(value, range.clone())
                    .step_by(50.0)
                    .logarithmic(true)
                    .text(axis);
                committed |= is_committed(&ui.add(slider));
            }
        }
        if committed {
            commands.push(Command::Dpi {
                serial: device.serial.clone(),
                x: dpi.x,
                y: dpi.y,
            });
        }
    });
}

fn settings_section(ui: &mut egui::Ui, device: &mut Device, commands: &mut Vec<Command>) {
    let range = device.dpi.map(crate::daemon::Dpi::range);
    let settings = &mut device.settings;
    if *settings == Settings::default() {
        return;
    }
    let mut changed = Vec::new();
    ui.group(|ui| {
        ui.set_width(ui.available_width());
        ui.strong("Ayarlar");
        if let (Some(stages), Some(range)) = (&mut settings.dpi_stages, range)
            && stages_row(ui, stages, range)
        {
            changed.push(Setting::DpiStages(stages.clone()));
        }
        if let Some(rate) = &mut settings.poll_rate {
            egui::ComboBox::new((&device.serial, "poll"), "Tepki hızı")
                .selected_text(format!("{} Hz", rate.hz))
                .show_ui(ui, |ui| {
                    for hz in &rate.supported {
                        if ui
                            .selectable_value(&mut rate.hz, *hz, format!("{hz} Hz"))
                            .changed()
                        {
                            changed.push(Setting::PollRate(*hz));
                        }
                    }
                });
        }
        if let Some(enabled) = &mut settings.game_mode
            && ui
                .checkbox(enabled, "Oyun modu (Super, Alt+Tab, Alt+F4 kapalı)")
                .changed()
        {
            changed.push(Setting::GameMode(*enabled));
        }
        if let Some(minutes) = &mut settings.idle_minutes {
            let slider = Slider::new(minutes, IDLE_MINUTES)
                .suffix(" dk")
                .text("Uyku süresi");
            if is_committed(&ui.add(slider)) {
                changed.push(Setting::IdleMinutes(*minutes));
            }
        }
        if let Some(percent) = &mut settings.low_battery {
            let slider = Slider::new(percent, LOW_BATTERY_PERCENT)
                .suffix("%")
                .text("Düşük pil eşiği");
            if is_committed(&ui.add(slider)) {
                changed.push(Setting::LowBattery(*percent));
            }
        }
    });
    commands.extend(changed.into_iter().map(|setting| Command::Setting {
        serial: device.serial.clone(),
        setting,
    }));
}

/// Kademeler değiştiyse doğru döner.
fn stages_row(ui: &mut egui::Ui, stages: &mut DpiStages, range: RangeInclusive<u16>) -> bool {
    let mut changed = false;
    ui.horizontal_wrapped(|ui| {
        ui.label("DPI kademeleri");
        for (number, (x, y)) in (1..).zip(&mut stages.values) {
            let label = ui.selectable_value(&mut stages.active, number, format!("{number}."));
            changed |= label.changed();
            // Eksenleri farklı kademe pencereden değiştirilmez, yoksa Y değeri kaybolur.
            if x != y {
                ui.label(format!("{x}×{y}"));
                continue;
            }
            let value = egui::DragValue::new(x).range(range.clone()).speed(50);
            changed |= is_committed(&ui.add(value).labelled_by(label.id));
            *y = *x;
        }
        if stages.values.len() < MAX_DPI_STAGES
            && ui.button("Kademe ekle").clicked()
            && let Some(last) = stages.values.last().copied()
        {
            stages.values.push(last);
            changed = true;
        }
        if stages.values.len() > 1 && ui.button("Sonuncuyu sil").clicked() {
            stages.values.pop();
            stages.active = stages.active.min(stages.values.len() as u8);
            changed = true;
        }
    });
    changed
}

fn zone_section(
    ui: &mut egui::Ui,
    serial: &str,
    state: &mut ZoneState,
    (effect, args): &mut (Effect, EffectArgs),
    commands: &mut Vec<Command>,
) {
    let zone = state.zone;
    ui.group(|ui| {
        ui.set_width(ui.available_width());
        ui.strong(zone.label());
        if let Some(percent) = &mut state.brightness {
            let slider = Slider::new(percent, 0.0..=100.0)
                .fixed_decimals(0)
                .suffix("%")
                .text("Parlaklık");
            if is_committed(&ui.add(slider)) {
                commands.push(Command::Brightness {
                    serial: serial.to_owned(),
                    zone,
                    percent: *percent,
                });
            }
        }
        if state.effects.is_empty() {
            return;
        }
        if state.brightness == Some(0.0) {
            ui.colored_label(WARNING, LIGHT_OFF);
        }
        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::new((serial, zone), "Efekt")
                .selected_text(effect.label())
                .show_ui(ui, |ui| {
                    for option in &state.effects {
                        ui.selectable_value(effect, *option, option.label());
                    }
                });
            if effect.color_count() >= 1 {
                ui.color_edit_button_srgb(&mut args.color.0);
            }
            if effect.color_count() >= 2 {
                ui.color_edit_button_srgb(&mut args.color2.0);
            }
            if effect.has_speed() {
                ui.add(
                    egui::DragValue::new(&mut args.speed)
                        .range(1..=4)
                        .prefix("Süre "),
                );
            }
            if effect.has_direction() {
                ui.selectable_value(&mut args.direction, 1, "Yön 1");
                ui.selectable_value(&mut args.direction, 2, "Yön 2");
            }
            if ui.button("Uygula").clicked() {
                commands.push(Command::Effect {
                    serial: serial.to_owned(),
                    zone,
                    effect: *effect,
                    args: *args,
                });
            }
        });
    });
}

/// Sürükleme bitince ya da klavyeyle değişince doğru olur; her piksel için komut gönderilmez.
fn is_committed(response: &egui::Response) -> bool {
    response.drag_stopped() || (response.changed() && !response.dragged())
}

pub fn battery_text(battery: Battery) -> String {
    let level = battery.percent.map_or_else(
        || "okunamadı".to_owned(),
        |percent| format!("%{percent:.0}"),
    );
    if battery.charging {
        format!("{level} (şarj oluyor)")
    } else {
        level
    }
}

#[cfg(test)]
mod tests {
    use egui_kittest::{Harness, kittest::Queryable};

    use super::*;
    use crate::daemon::{Dpi, PollRate};

    fn cobra() -> Device {
        Device {
            serial: "PM1".into(),
            name: "Razer Cobra Pro (Wireless)".into(),
            kind: "mouse".into(),
            firmware: Some("v1.0".into()),
            battery: Some(Battery {
                percent: Some(72.0),
                charging: false,
            }),
            dpi: Some(Dpi {
                x: 1600,
                y: 1600,
                max: 30000,
                single_axis: false,
            }),
            settings: Settings {
                poll_rate: Some(PollRate {
                    hz: 1000,
                    supported: vec![125, 500, 1000],
                }),
                game_mode: Some(false),
                dpi_stages: Some(DpiStages {
                    active: 2,
                    values: vec![(800, 800), (1600, 1600)],
                }),
                idle_minutes: Some(5),
                low_battery: Some(15),
            },
            zones: vec![ZoneState {
                zone: Zone::Main,
                effects: vec![Effect::None, Effect::Static, Effect::Wave],
                brightness: Some(80.0),
            }],
        }
    }

    fn harness(snapshot: Result<Snapshot, String>) -> (Harness<'static, App>, Receiver<Command>) {
        let (command_tx, command_rx) = channel();
        let (update_tx, update_rx) = channel();
        update_tx
            .send(Update {
                snapshot,
                command: None,
            })
            .unwrap();
        let mut harness = Harness::builder()
            .with_size([860.0, 600.0])
            .build_eframe(|cc| App::new(&cc.egui_ctx, command_tx, update_rx));
        harness.run();
        (harness, command_rx)
    }

    fn with_cobra() -> Result<Snapshot, String> {
        Ok(Snapshot {
            devices: vec![cobra()],
            sync_effects: false,
        })
    }

    #[test]
    fn apply_button_sends_the_drafted_effect() {
        let (mut harness, commands) = harness(with_cobra());
        harness.get_by_label("Uygula").click();
        harness.run();
        assert_eq!(
            commands.try_iter().collect::<Vec<_>>(),
            [Command::Effect {
                serial: "PM1".into(),
                zone: Zone::Main,
                effect: Effect::Static,
                args: EffectArgs::default(),
            }]
        );
    }

    #[test]
    fn removing_the_active_stage_selects_the_new_last_one() {
        let (mut harness, commands) = harness(with_cobra());
        harness.get_by_label("Sonuncuyu sil").click();
        harness.run();
        assert_eq!(
            commands.try_iter().collect::<Vec<_>>(),
            [Command::Setting {
                serial: "PM1".into(),
                setting: Setting::DpiStages(DpiStages {
                    active: 1,
                    values: vec![(800, 800)],
                }),
            }]
        );
    }

    #[test]
    fn opening_the_window_sends_no_command() {
        let (_harness, commands) = harness(with_cobra());
        assert_eq!(commands.try_iter().count(), 0);
    }

    #[test]
    fn zero_brightness_warns_that_colors_are_invisible() {
        let mut device = cobra();
        device.zones[0].brightness = Some(0.0);
        let (harness, _commands) = harness(Ok(Snapshot {
            devices: vec![device],
            sync_effects: false,
        }));
        harness.get_by_label(LIGHT_OFF);
    }

    #[test]
    fn daemon_error_is_shown() {
        let (harness, _commands) = harness(Err("daemon çalışmıyor".into()));
        harness.get_by_label("daemon çalışmıyor");
    }

    #[test]
    fn pairing_error_is_shown_and_can_be_retried() {
        let (mut harness, _commands) = harness(with_cobra());
        harness.state_mut().pairing_open = true;
        harness.state_mut().pairing = Pairing::Finished(Err("alıcı yok".into()));
        harness.run();
        harness.get_by_label("alıcı yok");
        harness.get_by_label("Eşleştir");
    }

    #[test]
    fn battery_text_reports_unreadable_level() {
        let battery = Battery {
            percent: None,
            charging: false,
        };
        assert_eq!(battery_text(battery), "okunamadı");
    }

    /// Görünümü elle kontrol etmek için: `cargo test screenshot -- --ignored`
    #[test]
    #[ignore = "GPU gerektirir, target/screenshot.png yazar"]
    fn screenshot() {
        let (mut harness, _commands) = harness(with_cobra());
        harness.state_mut().pairing_open = true;
        harness.run();
        harness
            .render()
            .unwrap()
            .save("target/screenshot.png")
            .unwrap();
    }
}
