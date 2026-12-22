//! RustyRazer: Razer cihazları için pencere ve komut satırı aracı.

mod daemon;
mod gui;
mod pairing;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand, ValueEnum};

use daemon::{Client, Command, Device, Effect, EffectArgs, Rgb, Zone, find_device};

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
    /// Bir cihaza verilen efekt ve parlaklığın diğerlerine de uygulanmasını açar/kapatır
    Sync { state: Switch },
}

#[derive(Clone, Copy, ValueEnum)]
enum Switch {
    On,
    Off,
}

fn main() -> Result<()> {
    match Cli::parse().action {
        Some(Action::PairNari) => {
            println!("Eşleştiriliyor, 6 saniye bekle...");
            pairing::pair_nari()?;
            println!("{}", gui::PAIR_SENT);
            Ok(())
        }
        Some(Action::Daemon(action)) => run(action),
        None => gui::run(),
    }
}

fn run(action: DaemonAction) -> Result<()> {
    let client = Client::connect()?;
    let devices = client.snapshot()?.devices;
    let command = match action {
        DaemonAction::List => {
            if devices.is_empty() {
                println!("Cihaz bulunamadı.");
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
                format!("{} DPI desteklemiyor ya da şu an okunamıyor", device.name)
            })?;
            let (x, y) = dpi.target(x, y)?;
            Command::Dpi {
                serial: device.serial.clone(),
                x,
                y,
            }
        }
        DaemonAction::Sync { state } => Command::SyncEffects(matches!(state, Switch::On)),
    };
    client.run(&command)
}

fn print_device(device: &Device) {
    println!("{} [{}] {}", device.name, device.kind, device.serial);
    if let Some(battery) = device.battery {
        println!("  Pil: {}", gui::battery_text(battery));
    }
    if let Some(dpi) = device.dpi {
        println!("  DPI: {} x {} (en çok {})", dpi.x, dpi.y, dpi.max);
    }
    for state in &device.zones {
        let brightness = state
            .brightness
            .map_or_else(String::new, |percent| format!(" %{percent:.0}"));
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
