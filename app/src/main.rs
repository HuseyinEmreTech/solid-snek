//! Solid Snek: Razer cihazları için pencere ve komut satırı aracı.

mod audio;
mod daemon;
mod desk;
mod driver;
mod gui;
// Pencere resim modülüne henüz bağlanmadı.
#[allow(dead_code)]
mod images;
mod keys;
mod lang;
mod pairing;
mod preferences;
mod preview;
mod remap;
mod theme;
mod tray;
mod tray_icon;

use anyhow::{Context, Result, ensure};
use clap::{Parser, Subcommand, ValueEnum};

use daemon::{
    Client, Command, Device, DpiStages, Effect, EffectArgs, Rgb, Setting, Zone, find_device,
};
use lang::{set as set_lang, t};
use preferences::Preferences;
use remap::RemapArgs;

/// Razer cihazlarını yönetir. Komut verilmezse pencere açılır.
#[derive(Parser)]
#[command(version)]
struct Cli {
    #[command(subcommand)]
    action: Option<Action>,
}

#[derive(Subcommand)]
enum Action {
    #[command(flatten)]
    Daemon(DaemonAction),
    /// Nari kulaklığı USB alıcısıyla eşleştirir (kulaklık kabloyla bağlı ve açık olmalı)
    PairNari,
    /// Tuşları yeniden eşler ve makroları çalıştırır (durdurmak için Ctrl+C)
    Remap(RemapArgs),
    /// Pil simgesini gösterir ve pencere kapalıyken ortak ışığı sürdürür
    Background,
}

#[derive(Subcommand)]
enum DaemonAction {
    /// Cihazları, pil durumunu, DPI'ı ve ışık bölgelerini listeler
    List,
    /// Işık efekti ayarlar
    Effect {
        /// Seri numarası ya da adın bir parçası
        device: String,
        effect: Effect,
        #[arg(long, default_value = "main")]
        zone: Zone,
        /// Örnek: 44D62C
        #[arg(long)]
        color: Option<Rgb>,
        #[arg(long)]
        color2: Option<Rgb>,
        /// 1 (kısa) - 4 (uzun)
        #[arg(long)]
        speed: Option<u8>,
        /// 1 veya 2
        #[arg(long)]
        direction: Option<i32>,
    },
    /// Parlaklığı yüzde olarak ayarlar
    Brightness {
        device: String,
        percent: f64,
        #[arg(long, default_value = "main")]
        zone: Zone,
    },
    /// Fare DPI değerini ayarlar
    Dpi {
        device: String,
        x: u16,
        y: Option<u16>,
    },
    /// DPI düğmesiyle gezilen kademeleri ayarlar (en çok 5)
    DpiStages {
        device: String,
        #[arg(required = true, num_args = 1..=daemon::MAX_DPI_STAGES)]
        values: Vec<u16>,
        /// Etkin kademe, 1'den başlar
        #[arg(long, default_value_t = 1)]
        active: u8,
    },
    /// Tepki hızını (Hz) ayarlar
    PollRate { device: String, hz: u16 },
    /// Oyun modunu açar/kapatır (Super, Alt+Tab ve Alt+F4 kapanır)
    GameMode { device: String, state: Switch },
    /// Kablosuz cihazın kaç dakika sonra uyuyacağını ayarlar (1-15)
    IdleTime { device: String, minutes: u16 },
    /// Düşük pil uyarısı eşiğini ayarlar (yüzde 5-25)
    LowBattery { device: String, percent: u8 },
    /// Bir cihaza verilen efekt ve parlaklığın diğerlerine de uygulanmasını açar/kapatır
    Sync { state: Switch },
}

#[derive(Clone, Copy, ValueEnum)]
enum Switch {
    On,
    Off,
}

fn main() -> Result<()> {
    let action = Cli::parse().action;
    let preferences = Preferences::load();
    set_lang(preferences.language);
    match action {
        Some(Action::PairNari) => {
            println!(
                "{}",
                t(
                    "Eşleştiriliyor, 6 saniye bekle...",
                    "Pairing, wait 6 seconds..."
                )
            );
            pairing::pair_nari()?;
            println!("{}", gui::pair_sent());
            Ok(())
        }
        Some(Action::Daemon(action)) => run(action),
        Some(Action::Remap(args)) => remap::run(args),
        Some(Action::Background) => tray::run(),
        None => gui::run(preferences),
    }
}

fn run(action: DaemonAction) -> Result<()> {
    let client = Client::connect()?;
    let devices = client.snapshot()?.devices;
    let command = match action {
        DaemonAction::List => {
            if devices.is_empty() {
                println!("{}", t("Cihaz bulunamadı.", "No device found."));
            }
            devices.iter().for_each(print_device);
            return Ok(());
        }
        DaemonAction::Effect {
            device,
            effect,
            zone,
            color,
            color2,
            speed,
            direction,
        } => {
            let defaults = EffectArgs::default();
            Command::Effect {
                serial: find_device(&devices, &device)?.serial.clone(),
                zone,
                effect,
                args: EffectArgs {
                    color: color.unwrap_or(defaults.color),
                    color2: color2.unwrap_or(defaults.color2),
                    speed: speed.unwrap_or(defaults.speed),
                    direction: direction.unwrap_or(defaults.direction),
                },
            }
        }
        DaemonAction::Brightness {
            device,
            percent,
            zone,
        } => Command::Brightness {
            serial: find_device(&devices, &device)?.serial.clone(),
            zone,
            percent,
        },
        DaemonAction::Dpi { device, x, y } => {
            let device = find_device(&devices, &device)?;
            let dpi = device.dpi.with_context(|| {
                format!(
                    "{}: {}",
                    device.name,
                    t(
                        "DPI yok ya da şu an okunamıyor",
                        "no DPI or not readable now"
                    )
                )
            })?;
            let (x, y) = dpi.target(x, y)?;
            Command::Dpi {
                serial: device.serial.clone(),
                x,
                y,
            }
        }
        DaemonAction::DpiStages {
            device,
            values,
            active,
        } => {
            let device = find_device(&devices, &device)?;
            let dpi = device.dpi.with_context(|| {
                format!(
                    "{}: {}",
                    device.name,
                    t(
                        "DPI yok ya da şu an okunamıyor",
                        "no DPI or not readable now"
                    )
                )
            })?;
            let values = values
                .into_iter()
                .map(|value| dpi.target(value, None))
                .collect::<Result<_>>()?;
            setting(device, Setting::DpiStages(DpiStages { active, values }))
        }
        DaemonAction::PollRate { device, hz } => {
            let device = find_device(&devices, &device)?;
            if let Some(rate) = &device.settings.poll_rate {
                ensure!(
                    rate.supported.contains(&hz),
                    "{}: {} {:?}",
                    device.name,
                    t("desteklenen hızlar", "supported rates"),
                    rate.supported
                );
            }
            setting(device, Setting::PollRate(hz))
        }
        DaemonAction::GameMode { device, state } => setting(
            find_device(&devices, &device)?,
            Setting::GameMode(matches!(state, Switch::On)),
        ),
        DaemonAction::IdleTime { device, minutes } => setting(
            find_device(&devices, &device)?,
            Setting::IdleMinutes(minutes),
        ),
        DaemonAction::LowBattery { device, percent } => setting(
            find_device(&devices, &device)?,
            Setting::LowBattery(percent),
        ),
        DaemonAction::Sync { state } => Command::SyncEffects(matches!(state, Switch::On)),
    };
    client.run(&command)
}

fn setting(device: &Device, setting: Setting) -> Command {
    Command::Setting {
        serial: device.serial.clone(),
        setting,
    }
}

fn print_device(device: &Device) {
    println!("{} [{}] {}", device.name, device.kind, device.serial);
    if let Some(battery) = device.battery {
        println!("  {}: {}", t("Pil", "Battery"), gui::battery_text(battery));
    }
    if let Some(dpi) = device.dpi {
        println!(
            "  DPI: {} x {} ({} {})",
            dpi.x,
            dpi.y,
            t("en çok", "max"),
            dpi.max
        );
    }
    let settings = &device.settings;
    if let Some(stages) = &settings.dpi_stages {
        let values: Vec<String> = stages
            .values
            .iter()
            .map(|(x, y)| {
                if x == y {
                    x.to_string()
                } else {
                    format!("{x}x{y}")
                }
            })
            .collect();
        println!(
            "  {}: {} ({}: {}.)",
            t("DPI kademeleri", "DPI stages"),
            values.join(", "),
            t("etkin", "active"),
            stages.active
        );
    }
    if let Some(rate) = &settings.poll_rate {
        println!(
            "  {}: {} Hz {:?}",
            t("Tepki hızı", "Polling rate"),
            rate.hz,
            rate.supported
        );
    }
    if let Some(enabled) = settings.game_mode {
        println!(
            "  {}: {}",
            t("Oyun modu", "Game mode"),
            if enabled {
                t("açık", "on")
            } else {
                t("kapalı", "off")
            }
        );
    }
    if let Some(minutes) = settings.idle_minutes {
        println!(
            "  {}: {minutes} {}",
            t("Uyku süresi", "Sleep after"),
            t("dk", "min")
        );
    }
    if let Some(percent) = settings.low_battery {
        println!(
            "  {}: {}",
            t("Düşük pil eşiği", "Low battery level"),
            gui::percent_text(percent.into())
        );
    }
    for state in &device.zones {
        let brightness = state.brightness.map_or_else(String::new, |percent| {
            format!(" {}", gui::percent_text(percent))
        });
        let effects: Vec<String> = state
            .effects
            .iter()
            .filter_map(|effect| effect.to_possible_value())
            .map(|value| value.get_name().to_owned())
            .collect();
        println!(
            "  {}{brightness}: {}",
            state.zone.label(),
            effects.join(", ")
        );
    }
}
