//! Hizmet ayarları: ekran koruyucu, açılış seçenekleri ve hizmeti yeniden başlatma.

use std::sync::mpsc::{Receiver, channel};
use std::thread;

use eframe::egui::Ui;

use super::SECTION_GAP;
use super::widgets::{heading, hint};
use crate::daemon::Command;
use crate::lang::{fill, t};
use crate::service::restart;
use crate::theme;

pub use crate::service::{Startup, StartupKey};

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Status {
    pub screensaver: Option<bool>,
    pub version: Option<String>,
    pub startup: Startup,
}

pub enum Action {
    Idle,
    Running(Receiver<Result<(), String>>),
    Finished(Result<(), String>),
}

pub struct State {
    pub status: Status,
    pub action: Action,
    pub run_restart: fn() -> Result<(), String>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            status: Status::default(),
            action: Action::Idle,
            run_restart: || restart().map_err(|error| format!("{error:#}")),
        }
    }
}

pub fn section(ui: &mut Ui, state: &mut State, commands: &mut Vec<Command>) {
    heading(ui, t("Servis", "Service"));
    if let Some(screensaver) = &mut state.status.screensaver {
        let label = t(
            "Ekran koruyucu açılınca ışıkları kapat",
            "Turn lights off with the screensaver",
        );
        let hint_text = t(
            "Ekran koruyucu başlayınca cihazların ışığı söner, bitince geri yanar.",
            "Lights turn off when the screensaver starts and come back when it ends.",
        );
        if super::switch_row(ui, screensaver, label, hint_text).changed() {
            commands.push(Command::Screensaver(*screensaver));
        }
        ui.add_space(8.0);
    }
    if super::switch_row(
        ui,
        &mut state.status.startup.restore_persistence,
        t("Açılışta ışıkları geri getir", "Restore lights at startup"),
        t(
            "Servis açılırken kayıtlı efekt ve parlaklık geri gelir.",
            "Saved effects and brightness return when the service starts.",
        ),
    )
    .changed()
    {
        commands.push(Command::SaveService {
            key: StartupKey::RestorePersistence,
            value: state.status.startup.restore_persistence,
        });
    }
    if super::switch_row(
        ui,
        &mut state.status.startup.devices_off_on_shutdown,
        t("Kapanışta ışıkları kapat", "Turn lights off on shutdown"),
        t(
            "Servis kapanırken cihazların ışığı söner.",
            "Lights turn off when the service stops.",
        ),
    )
    .changed()
    {
        commands.push(Command::SaveService {
            key: StartupKey::DevicesOffOnShutdown,
            value: state.status.startup.devices_off_on_shutdown,
        });
    }
    ui.add_space(6.0);
    hint(
        ui,
        t(
            "Bu ayarlar servis yeniden başlatılınca geçerli olur.",
            "These take effect after the service restarts.",
        ),
    );
    ui.add_space(8.0);
    match &state.action {
        Action::Running(_) => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(t("Servis yeniden başlatılıyor", "Restarting the service"));
            });
        }
        Action::Finished(Ok(())) => {
            hint(
                ui,
                t("Servis yeniden başlatıldı.", "The service restarted."),
            );
        }
        Action::Finished(Err(error)) => {
            ui.colored_label(theme::WARNING, error.as_str());
        }
        Action::Idle => {}
    }
    if !matches!(state.action, Action::Running(_))
        && ui
            .button(t("Servisi yeniden başlat", "Restart service"))
            .clicked()
    {
        let (tx, rx) = channel();
        let ctx = ui.ctx().clone();
        let run = state.run_restart;
        thread::spawn(move || {
            let result = run();
            tx.send(result).ok();
            ctx.request_repaint();
        });
        state.action = Action::Running(rx);
    }
    ui.add_space(SECTION_GAP);
}

pub fn about(ui: &mut Ui, status: &Status) {
    if let Some(version) = &status.version {
        ui.label(fill(
            t("Servis sürümü {}", "Service version {}"),
            &[version],
        ));
    }
}
