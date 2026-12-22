//! "Performans" sekmesi: DPI, tepki hızı, oyun modu ve pil ayarları.

use std::ops::RangeInclusive;

use eframe::egui::{Button, Frame, Margin, RichText, ScrollArea, Slider, Ui, vec2};

use super::MARGIN;
use super::widgets::{chip, heading, hint, slider};
use crate::daemon::{
    Command, Device, Dpi, DpiStages, IDLE_MINUTES, LOW_BATTERY_PERCENT, MAX_DPI_STAGES, Setting,
};
use crate::lang::t;
use crate::theme;

const SECTION_GAP: f32 = 30.0;

pub fn page(ui: &mut Ui, device: &mut Device) -> Vec<Command> {
    let mut commands = Vec::new();
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        Frame::new()
            .inner_margin(Margin::symmetric(MARGIN, 20))
            .show(ui, |ui| {
                ui.set_max_width(720.0);
                sections(ui, device, &mut commands);
            });
    });
    commands
}

fn sections(ui: &mut Ui, device: &mut Device, commands: &mut Vec<Command>) {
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
    let firmware = device.firmware.as_deref().unwrap_or("-");
    hint(
        ui,
        &format!(
            "{} {}, {} {firmware}",
            t("Seri no", "Serial"),
            device.serial,
            t("yazılım", "firmware")
        ),
    );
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
