//! "Performans" sekmesi: DPI, tepki hızı, oyun modu, pil ve cihaz ayarları.

use std::collections::HashMap;
use std::ops::RangeInclusive;

use eframe::egui::{
    Button, Frame, Label, Margin, RichText, ScrollArea, Slider, TextureHandle, Ui, vec2,
};

use super::widgets::{chip, chip_named, heading, hint, primary, slider};
use super::{MARGIN, pictures};
use crate::daemon::{
    Command, Device, Dpi, DpiStages, HYPER_POLLING_MICE, IDLE_MINUTES, LOW_BATTERY_PERCENT,
    MAX_DPI_STAGES, ProfileLed, Setting,
};
use crate::lang::{fill, t};
use crate::theme;

const SECTION_GAP: f32 = 30.0;

pub fn page(
    ui: &mut Ui,
    device: &mut Device,
    pair_choice: &mut HashMap<String, u16>,
    picture: Option<&TextureHandle>,
) -> Vec<Command> {
    let mut commands = Vec::new();
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        Frame::new()
            .inner_margin(Margin::symmetric(MARGIN, 20))
            .show(ui, |ui| {
                ui.set_max_width(ui.available_width().min(720.0));
                sections(ui, device, pair_choice, &mut commands, picture);
            });
    });
    commands
}

fn sections(
    ui: &mut Ui,
    device: &mut Device,
    pair_choice: &mut HashMap<String, u16>,
    commands: &mut Vec<Command>,
    picture: Option<&TextureHandle>,
) {
    let serial = device.serial.clone();
    let set = |setting| Command::Setting {
        serial: serial.clone(),
        setting,
    };
    if let Some(dpi) = &mut device.dpi {
        heading(ui, t("DPI (imleç hızı)", "DPI (pointer speed)"));
        match &mut device.settings.dpi_stages {
            Some(stages) => {
                hint(
                    ui,
                    t(
                        "Fare şu an seçili kademede. DPI düğmesi bu kademeler arasında gezer.",
                        "The mouse is on the selected stage now. Its DPI button steps through them.",
                    ),
                );
                if stages_editor(ui, stages, dpi.range()) {
                    commands.push(set(Setting::DpiStages(stages.clone())));
                }
            }
            None => {
                if dpi_sliders(ui, dpi) {
                    commands.push(Command::Dpi {
                        serial: serial.clone(),
                        x: dpi.x,
                        y: if dpi.single_axis { 0 } else { dpi.y },
                    });
                }
            }
        }
        ui.add_space(SECTION_GAP);
    }

    let settings = &mut device.settings;
    if let Some(rate) = &mut settings.poll_rate {
        heading(ui, t("Tepki hızı", "Polling rate"));
        hint(
            ui,
            t(
                "Cihazın saniyede kaç kez haber gönderdiği. Yüksek değer daha çabuk tepki verir, \
                 kablosuz cihazda pili daha hızlı bitirir.",
                "How many times per second the device reports. Higher reacts sooner and drains a \
                 wireless battery faster.",
            ),
        );
        ui.horizontal_wrapped(|ui| {
            for hz in rate.supported.clone() {
                if chip(ui, rate.hz == hz, &format!("{hz} Hz")) && rate.hz != hz {
                    rate.hz = hz;
                    commands.push(set(Setting::PollRate(hz)));
                }
            }
        });
        ui.add_space(SECTION_GAP);
    }
    if let Some(enabled) = &mut settings.game_mode {
        let text = t(
            "Oyundayken yanlışlıkla çıkmayı önler: Super, Alt+Tab ve Alt+F4 çalışmaz.",
            "Prevents leaving a game by accident: Super, Alt+Tab and Alt+F4 stop working.",
        );
        heading(ui, t("Oyun modu", "Game mode"));
        hint(ui, text);
        ui.horizontal(|ui| {
            for (value, label) in [(false, t("Kapalı", "Off")), (true, t("Açık", "On"))] {
                if chip(ui, *enabled == value, label) && *enabled != value {
                    *enabled = value;
                    commands.push(set(Setting::GameMode(value)));
                }
            }
        });
        ui.add_space(SECTION_GAP);
    }
    if let Some(minutes) = &mut settings.idle_minutes {
        heading(ui, t("Uyku süresi", "Sleep after"));
        hint(
            ui,
            t(
                "Fareye dokunulmazsa bu süre sonunda uyur ve pil harcamaz.",
                "Without use, the device sleeps after this time to save battery.",
            ),
        );
        let control = Slider::new(minutes, IDLE_MINUTES).suffix(t(" dk", " min"));
        if slider(ui, control, t("Uyku süresi", "Sleep after")) {
            commands.push(set(Setting::IdleMinutes(*minutes)));
        }
        ui.add_space(SECTION_GAP);
    }
    if let Some(percent) = &mut settings.low_battery {
        heading(ui, t("Düşük pil uyarısı", "Low battery warning"));
        hint(
            ui,
            t(
                "Pil bu düzeye inince cihaz kendi ışığıyla uyarır.",
                "The device warns with its own light at this level.",
            ),
        );
        let control = Slider::new(percent, LOW_BATTERY_PERCENT)
            .custom_formatter(|value, _| super::percent_text(value));
        if slider(ui, control, t("Düşük pil uyarısı", "Low battery warning")) {
            commands.push(set(Setting::LowBattery(*percent)));
        }
        ui.add_space(SECTION_GAP);
    }

    if let Some(mode) = &mut device.macro_mode {
        heading(ui, t("Makro", "Macro"));
        let hint_text = t(
            "Makro açıkken bu ışık yanar.",
            "This light is on while macros are active.",
        );
        if super::switch_row(ui, mode, t("Makro ışığı", "Macro light"), hint_text).changed() {
            commands.push(set(Setting::MacroMode(*mode)));
        }
        ui.add_space(8.0);
    }
    if let Some(effect) = &mut device.macro_effect {
        if device.macro_mode.is_none() {
            heading(ui, t("Makro", "Macro"));
        }
        ui.label(t("Yanma biçimi", "Light style"));
        ui.horizontal(|ui| {
            for (value, label) in [(0, t("Sabit", "Steady")), (1, t("Yanıp sönen", "Blinking"))] {
                if chip(ui, *effect == value, label) && *effect != value {
                    *effect = value;
                    commands.push(set(Setting::MacroEffect(value)));
                }
            }
        });
    }
    if device.macro_mode.is_some() || device.macro_effect.is_some() {
        ui.add_space(SECTION_GAP);
    }

    if let Some(gaming) = &mut device.keyswitch_optimization {
        heading(ui, t("Yazma / oyun", "Typing / gaming"));
        hint(
            ui,
            t(
                "Oyun kipi tuşları daha çabuk algılar.",
                "Gaming mode reacts to keys sooner.",
            ),
        );
        ui.horizontal(|ui| {
            for (value, label) in [(false, t("Yazma", "Typing")), (true, t("Oyun", "Gaming"))] {
                if chip(ui, *gaming == value, label) && *gaming != value {
                    *gaming = value;
                    commands.push(set(Setting::KeyswitchOptimization(value)));
                }
            }
        });
        ui.add_space(SECTION_GAP);
    }

    let has_scroll = device.scroll_mode.is_some()
        || device.scroll_acceleration.is_some()
        || device.scroll_smart_reel.is_some();
    if has_scroll {
        heading(ui, t("Tekerlek", "Scroll wheel"));
        if let Some(mode) = &mut device.scroll_mode {
            hint(
                ui,
                t(
                    "Kademeli tekerlek tık tık döner; serbest dönüşte boşa döner.",
                    "Tactile clicks as it turns; free spin coasts.",
                ),
            );
            ui.horizontal(|ui| {
                for (value, label) in [
                    (false, t("Kademeli", "Tactile")),
                    (true, t("Serbest dönüş", "Free spin")),
                ] {
                    if chip(ui, *mode == value, label) && *mode != value {
                        *mode = value;
                        commands.push(set(Setting::ScrollMode(value)));
                    }
                }
            });
            ui.add_space(8.0);
        }
        if let Some(on) = &mut device.scroll_acceleration {
            let changed = super::switch_row(
                ui,
                on,
                t("Hızlanma", "Acceleration"),
                t(
                    "Hızlı çevirince daha çok kaydırır.",
                    "Scrolls further when spun fast.",
                ),
            )
            .changed();
            if changed {
                commands.push(set(Setting::ScrollAcceleration(*on)));
            }
            ui.add_space(4.0);
        }
        if let Some(on) = &mut device.scroll_smart_reel {
            let changed = super::switch_row(
                ui,
                on,
                t("Akıllı kaydırma", "Smart reel"),
                t(
                    "Uzun listelerde hızlı kaydırmayı açar.",
                    "Speeds up long lists when spun.",
                ),
            )
            .changed();
            if changed {
                commands.push(set(Setting::ScrollSmartReel(*on)));
            }
        }
        ui.add_space(SECTION_GAP);
    }

    if let Some(hyper) = &mut device.hyper_polling {
        if let Some(led) = &mut hyper.led {
            heading(ui, t("Alıcı ışığı", "Receiver light"));
            hint(
                ui,
                t(
                    "Alıcının ışığı neyi göstersin.",
                    "What the receiver light shows.",
                ),
            );
            ui.horizontal_wrapped(|ui| {
                for (value, label) in [
                    (1, t("Bağlantı", "Connection")),
                    (2, t("Pil", "Battery")),
                    (3, t("Pil uyarısı", "Battery warning")),
                ] {
                    if chip(ui, *led == value, label) && *led != value {
                        *led = value;
                        commands.push(Command::HyperPollingLed {
                            serial: serial.clone(),
                            mode: value,
                        });
                    }
                }
            });
            ui.add_space(12.0);
        }
        if let Some(modes) = &mut hyper.multi {
            heading(ui, t("Alıcı ışıkları", "Receiver lights"));
            hint(
                ui,
                t(
                    "Üç ışığın her biri neyi göstersin.",
                    "What each of the three lights shows.",
                ),
            );
            for (index, label) in (1..=3).zip([
                t("Işık 1", "Light 1"),
                t("Işık 2", "Light 2"),
                t("Işık 3", "Light 3"),
            ]) {
                ui.horizontal_wrapped(|ui| {
                    ui.label(label);
                    for (value, option) in [
                        (0, t("Kapalı", "Off")),
                        (1, t("Pil", "Battery")),
                        (2, t("Bağlantı", "Connection")),
                        (3, t("Hız", "Rate")),
                        (4, "DPI"),
                    ] {
                        let name = format!("{label}: {option}");
                        if chip_named(ui, modes[index - 1] == value, option, &name)
                            && modes[index - 1] != value
                        {
                            modes[index - 1] = value;
                            commands.push(Command::HyperPollingMultiLed {
                                serial: serial.clone(),
                                modes: *modes,
                            });
                        }
                    }
                });
            }
            ui.add_space(12.0);
        }
        if hyper.pair || hyper.unpair {
            heading(ui, t("Fare eşleştirme", "Mouse pairing"));
            hint(
                ui,
                t(
                    "Alıcıya bağlanacak fareyi seç. Eşleştir'e basıp fareyi birkaç saniye hareket ettir.",
                    "Pick the mouse to connect. Press Pair and move the mouse for a few seconds.",
                ),
            );
            let selected = *pair_choice
                .entry(serial.clone())
                .or_insert(HYPER_POLLING_MICE[0].0);
            ui.horizontal_wrapped(|ui| {
                for (pid, name) in HYPER_POLLING_MICE {
                    let short = name.strip_prefix("Razer ").unwrap_or(name);
                    if chip(ui, selected == *pid, short) {
                        pair_choice.insert(serial.clone(), *pid);
                    }
                }
            });
            let selected = *pair_choice.get(&serial).unwrap_or(&HYPER_POLLING_MICE[0].0);
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if hyper.pair && primary(ui, t("Eşleştir", "Pair")) {
                    commands.push(Command::HyperPollingPair {
                        serial: serial.clone(),
                        pid: selected,
                    });
                }
                if hyper.unpair && ui.button(t("Eşleşmeyi kaldır", "Unpair")).clicked() {
                    commands.push(Command::HyperPollingUnpair {
                        serial: serial.clone(),
                        pid: selected,
                    });
                }
            });
            ui.add_space(4.0);
            hint(
                ui,
                t(
                    "Eşleşmeyi kaldır seçili fareyi alıcıdan koparır.",
                    "Unpair disconnects the selected mouse from the receiver.",
                ),
            );
            ui.add_space(12.0);
        }
        ui.add_space(SECTION_GAP - 12.0);
    }

    if let Some(leds) = &mut device.profile_leds {
        heading(ui, t("Profil ışıkları", "Profile lights"));
        for led in ProfileLed::ALL {
            let Some(on) = leds.get_mut(led) else {
                continue;
            };
            let label = match led {
                ProfileLed::Red => t("Kırmızı", "Red"),
                ProfileLed::Green => t("Yeşil", "Green"),
                ProfileLed::Blue => t("Mavi", "Blue"),
            };
            let changed = super::switch_row(
                ui,
                on,
                label,
                t(
                    "Profil göstergesi yanık kalsın.",
                    "Keep the profile indicator lit.",
                ),
            )
            .changed();
            if changed {
                commands.push(Command::ProfileLed {
                    serial: serial.clone(),
                    led,
                    on: *on,
                });
            }
            ui.add_space(4.0);
        }
        ui.add_space(SECTION_GAP);
    }

    if let Some(channels) = &mut device.channels {
        heading(ui, t("Işık kanalları", "Light channels"));
        hint(
            ui,
            &fill(
                t("Kanal sayısı: {}", "Channels: {}"),
                &[&channels.count.to_string()],
            ),
        );
        for entry in &mut channels.entries {
            let number = entry.number;
            let visible = fill(t("Kanal {}", "Channel {}"), &[&number.to_string()]);
            if let Some(brightness) = &mut entry.brightness {
                let name = fill(
                    t("Kanal {} parlaklığı", "Channel {} brightness"),
                    &[&number.to_string()],
                );
                let mut value = *brightness;
                let control = Slider::new(&mut value, 0.0..=100.0)
                    .fixed_decimals(0)
                    .custom_formatter(|value, _| super::percent_text(value));
                let changed = ui
                    .horizontal(|ui| {
                        ui.label(&visible);
                        slider(ui, control, &name)
                    })
                    .inner;
                if changed {
                    *brightness = value;
                    commands.push(Command::ChannelBrightness {
                        serial: serial.clone(),
                        channel: number,
                        percent: value,
                    });
                }
            }
            if let Some(size) = &mut entry.size {
                let name = fill(
                    t("Kanal {} LED sayısı", "Channel {} LED count"),
                    &[&number.to_string()],
                );
                let mut value = *size;
                let control = Slider::new(&mut value, 0..=255).suffix(t(" LED", " LED"));
                let changed = ui
                    .horizontal(|ui| {
                        ui.label(&visible);
                        slider(ui, control, &name)
                    })
                    .inner;
                if changed {
                    *size = value;
                    commands.push(Command::ChannelSize {
                        serial: serial.clone(),
                        channel: number,
                        size: value,
                    });
                }
            }
            ui.add_space(6.0);
        }
        ui.add_space(SECTION_GAP - 6.0);
    }

    if let Some(present) = device.mug {
        heading(ui, t("Kupa", "Mug"));
        hint(
            ui,
            if present {
                t("Kupa yerinde.", "The mug is on the holder.")
            } else {
                t("Kupa yok.", "No mug on the holder.")
            },
        );
        ui.add_space(SECTION_GAP);
    }

    heading(ui, t("Bu cihaz", "About this device"));
    if let Some(texture) = picture {
        ui.add_space(8.0);
        let size = pictures::fit(texture, vec2(ui.available_width(), 160.0));
        let (_, rect) = ui.allocate_space(size);
        pictures::paint(ui, rect, texture, 12);
        ui.add_space(8.0);
    }
    let selectable = |ui: &mut Ui, text: String| {
        ui.add(
            Label::new(RichText::new(text).color(theme::MUTED))
                .selectable(true)
                .wrap(),
        );
    };
    selectable(ui, fill(t("Seri no {}", "Serial {}"), &[&device.serial]));
    selectable(
        ui,
        fill(
            t("Yazılım {}", "Firmware {}"),
            &[device.firmware.as_deref().unwrap_or("-")],
        ),
    );
    if let Some((vid, pid)) = device.vid_pid {
        selectable(
            ui,
            fill(
                t("USB kimliği {}", "USB id {}"),
                &[&format!("{vid:04x}:{pid:04x}")],
            ),
        );
    }
    if let Some(version) = &device.driver_version {
        selectable(
            ui,
            fill(t("Sürücü sürümü {}", "Driver version {}"), &[version]),
        );
    }
}

fn dpi_sliders(ui: &mut Ui, dpi: &mut Dpi) -> bool {
    let range = dpi.range();
    if dpi.single_axis || dpi.x == dpi.y {
        let changed = slider(ui, dpi_slider(&mut dpi.x, range), "DPI");
        dpi.y = dpi.x;
        return changed;
    }
    let mut changed = false;
    for (axis, value) in [("X", &mut dpi.x), ("Y", &mut dpi.y)] {
        ui.horizontal(|ui| {
            ui.label(axis);
            changed |= slider(ui, dpi_slider(value, range.clone()), axis);
        });
    }
    changed
}

fn dpi_slider(value: &mut u16, range: RangeInclusive<u16>) -> Slider<'_> {
    Slider::new(value, range).step_by(50.0).logarithmic(true)
}

/// Kademeler değiştiyse doğru döner.
fn stages_editor(ui: &mut Ui, stages: &mut DpiStages, range: RangeInclusive<u16>) -> bool {
    let mut changed = false;
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().button_padding = vec2(20.0, 12.0);
        for (number, (x, y)) in (1..).zip(&stages.values) {
            let label = if x == y {
                x.to_string()
            } else {
                format!("{x}×{y}")
            };
            let label = RichText::new(label).font(theme::bold(18.0));
            let selected = stages.active == number;
            if ui.add(Button::new(label).selected(selected)).clicked() && !selected {
                stages.active = number;
                changed = true;
            }
        }
    });
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        let active = usize::from(stages.active).saturating_sub(1);
        // Eksenleri farklı kademe pencereden değiştirilmez, yoksa Y değeri kaybolur.
        if let Some((x, y)) = stages.values.get_mut(active).filter(|(x, y)| x == y) {
            if slider(
                ui,
                dpi_slider(x, range),
                t("Seçili kademe", "Selected stage"),
            ) {
                changed = true;
            }
            *y = *x;
        }
        if stages.values.len() < MAX_DPI_STAGES
            && ui.button(t("Kademe ekle", "Add stage")).clicked()
            && let Some(last) = stages.values.last().copied()
        {
            stages.values.push(last);
            stages.active = stages.values.len() as u8;
            changed = true;
        }
        if stages.values.len() > 1 && ui.button(t("Seçiliyi sil", "Remove selected")).clicked() {
            stages.values.remove(active.min(stages.values.len() - 1));
            stages.active = stages.active.min(stages.values.len() as u8);
            changed = true;
        }
    });
    changed
}
