//! "Ayarlar" sayfası: dil, arka plan, tepsi simgesi ve hakkında.

use std::sync::mpsc::{Receiver, channel};
use std::thread;

use eframe::egui::{Frame, Margin, Response, RichText, ScrollArea, Ui};

use super::service;
use super::widgets::{self, chip, heading, hint, primary};
use super::{MARGIN, Pairing, pair_sent};
use crate::daemon::{Command, Device};
use crate::lang::{Language, fill, set as set_lang, t};
use crate::pairing::{HEADSET_ID, Headset};
use crate::preferences::Preferences;
use crate::theme;
use crate::tray::{self, Host};

const SECTION_GAP: f32 = 30.0;

pub enum Action {
    Idle,
    Running(Receiver<Result<(), String>>),
    Finished(Result<(), String>),
}

pub struct Context<'a> {
    pub pairing: &'a mut Pairing,
    pub action: &'a mut Action,
    pub service: &'a mut service::State,
    pub error: Option<&'a str>,
}

pub fn page(
    ui: &mut Ui,
    preferences: &mut Preferences,
    host: Host,
    devices: &[Device],
    headset: Option<&Headset>,
    context: Context<'_>,
) -> Vec<Command> {
    let mut commands = Vec::new();
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        Frame::new()
            .inner_margin(Margin::symmetric(MARGIN, 20))
            .show(ui, |ui| {
                ui.set_max_width(ui.available_width().min(720.0));
                sections(
                    ui,
                    preferences,
                    host,
                    devices,
                    headset,
                    context,
                    &mut commands,
                );
            });
    });
    commands
}

fn sections(
    ui: &mut Ui,
    preferences: &mut Preferences,
    host: Host,
    devices: &[Device],
    headset: Option<&Headset>,
    context: Context<'_>,
    commands: &mut Vec<Command>,
) {
    let Context {
        pairing,
        action,
        service,
        error,
    } = context;
    heading(ui, t("Dil", "Language"));
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        if chip(
            ui,
            preferences.language.is_none(),
            t("Sistem dili", "System language"),
        ) && preferences.language.is_some()
        {
            preferences.language = None;
            set_lang(None);
            ui.ctx().request_repaint();
            commands.push(Command::SavePreferences(preferences.clone()));
        }
        for language in Language::ALL {
            if chip(ui, preferences.language == Some(language), language.name())
                && preferences.language != Some(language)
            {
                preferences.language = Some(language);
                set_lang(Some(language));
                ui.ctx().request_repaint();
                commands.push(Command::SavePreferences(preferences.clone()));
            }
        }
    });
    ui.add_space(SECTION_GAP);

    let background_hint = t(
        "Klavye ile fare arasında akan ışığı uygulama çizer. Kapalıyken pencere kapanınca \
         cihazlar kendi efektine döner: hız değişir, ışık birinden ötekine geçmez. Açıkken ışık \
         aynı şekilde sürer; biraz işlemci ve kablosuz farenin pilini kullanır.",
        "The app draws the light that flows between keyboard and mouse. When this is off, closing \
         the window returns the devices to their own effects: the speed changes and light no \
         longer crosses over. When on, the light continues unchanged, using a little CPU and the \
         wireless mouse's battery.",
    );
    if switch(
        ui,
        &mut preferences.background,
        t("Arka planda açık tut", "Keep running in the background"),
        background_hint,
    )
    .changed()
    {
        commands.push(Command::SavePreferences(preferences.clone()));
    }
    let pictures_hint = t(
        "Resimler ilk seferde Razer'ın sitesinden indirilir ve saklanır.",
        "Pictures are downloaded from Razer's site once and kept.",
    );
    if switch(
        ui,
        &mut preferences.pictures,
        t("Cihaz resimlerini göster", "Show device pictures"),
        pictures_hint,
    )
    .changed()
    {
        commands.push(Command::SavePreferences(preferences.clone()));
    }
    ui.add_space(SECTION_GAP);

    service::section(ui, service, commands);
    if let Some(error) = error {
        ui.colored_label(theme::WARNING, error);
        ui.add_space(SECTION_GAP);
    }

    let mut start: Option<Host> = None;
    if host != Host::Present {
        match host {
            Host::ExtensionMissing => {
                ui.colored_label(
                    theme::WARNING,
                    t(
                        "GNOME tepsi simgelerini kendisi göstermez, bunun için bir eklenti gerekir.",
                        "GNOME does not show tray icons by itself, it needs an extension.",
                    ),
                );
            }
            Host::ExtensionOff => {
                ui.colored_label(
                    theme::WARNING,
                    t(
                        "Tepsi eklentisi kurulu ama kapalı.",
                        "The tray extension is installed but turned off.",
                    ),
                );
            }
            Host::Missing => {
                ui.colored_label(
                    theme::WARNING,
                    t(
                        "Bu masaüstünde tepsi alanı bulunamadı.",
                        "No tray area was found on this desktop.",
                    ),
                );
            }
            Host::Present => {}
        }
        if host != Host::Missing {
            match action {
                Action::Running(_) => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(if host == Host::ExtensionMissing {
                            t("Eklenti kuruluyor", "Installing extension")
                        } else {
                            t("Eklenti açılıyor", "Turning on extension")
                        });
                    });
                }
                Action::Finished(Err(error)) => {
                    ui.colored_label(theme::WARNING, error.as_str());
                }
                _ => {}
            }
            if !matches!(action, Action::Running(_)) {
                let label = if host == Host::ExtensionMissing {
                    t("Eklentiyi kur", "Install extension")
                } else {
                    t("Eklentiyi aç", "Turn on extension")
                };
                if primary(ui, label) {
                    start = Some(host);
                }
            }
        }
        ui.add_space(12.0);
    }
    if let Some(host) = start {
        let (tx, rx) = channel();
        let ctx = ui.ctx().clone();
        thread::spawn(move || {
            let install = host == Host::ExtensionMissing;
            let result = if install {
                tray::install_extension()
            } else {
                tray::enable_extension()
            }
            .map_err(|error| {
                let prefix = if install {
                    t("eklenti kurulamadı", "could not install the extension")
                } else {
                    t("eklenti açılamadı", "could not turn on the extension")
                };
                format!("{prefix}: {error:#}")
            });
            tx.send(result).ok();
            ctx.request_repaint();
        });
        *action = Action::Running(rx);
    }

    let tray_hint = t(
        "Pencere kapalıyken de pil simgesi görünür.",
        "The battery icon stays visible when this window is closed.",
    );
    if switch(
        ui,
        &mut preferences.tray,
        t("Tepside pil", "Battery in the tray"),
        tray_hint,
    )
    .changed()
    {
        commands.push(Command::SavePreferences(preferences.clone()));
    }
    if preferences.tray {
        ui.add_space(12.0);
        heading(ui, t("Gösterilecek cihazlar", "Devices to show"));
        let mut any = false;
        ui.horizontal_wrapped(|ui| {
            for device in devices.iter().filter(|device| device.battery.is_some()) {
                any = true;
                let shown = !preferences.hidden.contains(&device.serial);
                if chip(ui, shown, super::short_name(&device.name)) {
                    toggle_hidden(&mut preferences.hidden, &device.serial);
                    commands.push(Command::SavePreferences(preferences.clone()));
                }
            }
            if let Some(headset) = headset {
                any = true;
                let shown = !preferences.hidden.iter().any(|id| id == HEADSET_ID);
                if chip(ui, shown, super::short_name(&headset.name)) {
                    toggle_hidden(&mut preferences.hidden, HEADSET_ID);
                    commands.push(Command::SavePreferences(preferences.clone()));
                }
            }
        });
        if !any {
            hint(
                ui,
                t("Pilli cihaz bulunamadı.", "No device with a battery found."),
            );
        }
    }
    ui.add_space(SECTION_GAP);

    if headset.is_some() {
        heading(ui, t("Kulaklık eşleştirme", "Headset pairing"));
        ui.add_space(10.0);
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
        match &*pairing {
            Pairing::Idle => {}
            Pairing::Running(_) => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(t(
                        "Eşleştiriliyor, kabloyu çıkarma.",
                        "Pairing, keep the cable in.",
                    ));
                });
            }
            Pairing::Finished(Ok(())) => {
                ui.label(RichText::new(pair_sent()).font(theme::bold(15.0)));
            }
            Pairing::Finished(Err(error)) => {
                ui.colored_label(theme::WARNING, error.as_str());
            }
        }
        if !matches!(&*pairing, Pairing::Running(_)) {
            ui.add_space(6.0);
            if primary(ui, t("Eşleştir", "Pair")) {
                let (tx, rx) = channel();
                let ctx = ui.ctx().clone();
                thread::spawn(move || {
                    let result = crate::pairing::pair_nari().map_err(|error| format!("{error:#}"));
                    // Pencere kapandıysa sonucu bekleyen kimse yoktur.
                    tx.send(result).ok();
                    ctx.request_repaint();
                });
                *pairing = Pairing::Running(rx);
            }
        }
        ui.add_space(SECTION_GAP);
    }

    heading(ui, t("Hakkında", "About"));
    ui.label(fill(
        t("Sürüm {}", "Version {}"),
        &[env!("CARGO_PKG_VERSION")],
    ));
    service::about(ui, &service.status);
    hint(
        ui,
        t(
            "Solid Snek bağımsız bir yazılımdır, Razer ile bağlantısı yoktur.",
            "Solid Snek is independent software and is not affiliated with Razer.",
        ),
    );
    ui.add_space(4.0);
    ui.hyperlink_to(
        t(
            "HuseyinEmreTech tarafından yapıldı",
            "Made by HuseyinEmreTech",
        ),
        "https://github.com/HuseyinEmreTech/solid-snek",
    );
}

/// Anahtarın iç boşluğu dışarı taşar, böylece yazısı başlıklarla aynı hizada başlar.
fn switch(ui: &mut Ui, on: &mut bool, label: &str, hint: &str) -> Response {
    Frame::new()
        .outer_margin(Margin::symmetric(-12, 0))
        .show(ui, |ui| widgets::switch(ui, on, label, hint))
        .inner
}

fn toggle_hidden(hidden: &mut Vec<String>, id: &str) {
    if let Some(index) = hidden.iter().position(|other| other == id) {
        hidden.remove(index);
    } else {
        hidden.push(id.to_owned());
    }
}
