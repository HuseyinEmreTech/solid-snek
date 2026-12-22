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
mod service;
mod theme;
mod tray;
mod tray_icon;

use anyhow::{Context, Result, ensure};
use clap::{Parser, Subcommand, ValueEnum};

use daemon::{
    Client, Command, Device, DpiStages, Effect, EffectArgs, HYPER_POLLING_MICE, ProfileLed, Rgb,
    Setting, Zone, find_device,
};
use lang::{fill, set as set_lang, t};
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
        #[arg(long)]
        color3: Option<Rgb>,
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
    /// Logo ışığını açar/kapatır
    LogoActive { device: String, state: Switch },
    /// Şarj ışığını cihaz efektine ya da şarj rengine ayarlar
    ChargeEffect {
        device: String,
        effect: ChargeEffectArg,
    },
    /// Şarj rengini ayarlar
    ChargeColour { device: String, color: Rgb },
    /// ARGB kanal parlaklığı (0-100)
    ChannelBrightness {
        device: String,
        channel: u16,
        percent: f64,
    },
    /// ARGB kanal LED sayısı (0-255)
    ChannelSize {
        device: String,
        channel: u16,
        size: u16,
    },
    /// Tuş takımı profil LED'ini açar/kapatır
    ProfileLed {
        device: String,
        led: ProfileLedArg,
        state: Switch,
    },
    /// Makro ışığını açar/kapatır
    MacroMode { device: String, state: Switch },
    /// Makro ışığının yanma biçimini ayarlar
    MacroEffect {
        device: String,
        effect: MacroEffectArg,
    },
    /// Tekerlek kipini ayarlar
    ScrollMode { device: String, mode: ScrollModeArg },
    /// Tekerlek hızlanmasını açar/kapatır
    ScrollAcceleration { device: String, state: Switch },
    /// Akıllı kaydırmayı açar/kapatır
    ScrollSmartReel { device: String, state: Switch },
    /// Yazma/oyun tuş kipini ayarlar
    KeyswitchOptimization {
        device: String,
        mode: KeyswitchModeArg,
    },
    /// HyperPolling alıcı ışığını seçer (1-3)
    HyperPollingLed { device: String, mode: u8 },
    /// HyperPolling alıcının üç ışığını seçer (0-4)
    HyperPollingMultiLed {
        device: String,
        mode1: u8,
        mode2: u8,
        mode3: u8,
    },
    /// HyperPolling faresini alıcıya eşleştirir (örnek PID: 0x00A6)
    HyperPollingPair { device: String, pid: String },
    /// HyperPolling fare eşleşmesini kaldırır
    HyperPollingUnpair { device: String, pid: String },
    /// Ekran koruyucuda ışıkları kapatmayı açar/kapatır
    Screensaver { state: Switch },
}

#[derive(Clone, Copy, ValueEnum)]
enum ChargeEffectArg {
    Device,
    Color,
}

#[derive(Clone, Copy, ValueEnum)]
enum ProfileLedArg {
    Red,
    Green,
    Blue,
}

#[derive(Clone, Copy, ValueEnum)]
enum MacroEffectArg {
    Steady,
    Blinking,
}

#[derive(Clone, Copy, ValueEnum)]
enum ScrollModeArg {
    Tactile,
    FreeSpin,
}

#[derive(Clone, Copy, ValueEnum)]
enum KeyswitchModeArg {
    Typing,
    Gaming,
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
            let service = client.service_info();
            if let Some(version) = &service.version {
                println!(
                    "{}",
                    fill(t("Servis sürümü {}", "Service version {}"), &[version])
                );
            }
            if let Some(on) = service.screensaver {
                println!(
                    "{}: {}",
                    t(
                        "Ekran koruyucu açılınca ışıkları kapat",
                        "Turn lights off with the screensaver"
                    ),
                    if on {
                        t("açık", "on")
                    } else {
                        t("kapalı", "off")
                    }
                );
            }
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
            color3,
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
                    color3: color3.unwrap_or(defaults.color3),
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
        DaemonAction::LogoActive { device, state } => Command::LogoActive {
            serial: find_device(&devices, &device)?.serial.clone(),
            active: matches!(state, Switch::On),
        },
        DaemonAction::ChargeEffect { device, effect } => Command::ChargeEffect {
            serial: find_device(&devices, &device)?.serial.clone(),
            colour: matches!(effect, ChargeEffectArg::Color),
        },
        DaemonAction::ChargeColour { device, color } => Command::ChargeColour {
            serial: find_device(&devices, &device)?.serial.clone(),
            colour: color,
        },
        DaemonAction::ChannelBrightness {
            device,
            channel,
            percent,
        } => Command::ChannelBrightness {
            serial: find_device(&devices, &device)?.serial.clone(),
            channel,
            percent,
        },
        DaemonAction::ChannelSize {
            device,
            channel,
            size,
        } => Command::ChannelSize {
            serial: find_device(&devices, &device)?.serial.clone(),
            channel,
            size,
        },
        DaemonAction::ProfileLed { device, led, state } => Command::ProfileLed {
            serial: find_device(&devices, &device)?.serial.clone(),
            led: match led {
                ProfileLedArg::Red => ProfileLed::Red,
                ProfileLedArg::Green => ProfileLed::Green,
                ProfileLedArg::Blue => ProfileLed::Blue,
            },
            on: matches!(state, Switch::On),
        },
        DaemonAction::MacroMode { device, state } => setting(
            find_device(&devices, &device)?,
            Setting::MacroMode(matches!(state, Switch::On)),
        ),
        DaemonAction::MacroEffect { device, effect } => setting(
            find_device(&devices, &device)?,
            Setting::MacroEffect(match effect {
                MacroEffectArg::Steady => 0,
                MacroEffectArg::Blinking => 1,
            }),
        ),
        DaemonAction::ScrollMode { device, mode } => setting(
            find_device(&devices, &device)?,
            Setting::ScrollMode(matches!(mode, ScrollModeArg::FreeSpin)),
        ),
        DaemonAction::ScrollAcceleration { device, state } => setting(
            find_device(&devices, &device)?,
            Setting::ScrollAcceleration(matches!(state, Switch::On)),
        ),
        DaemonAction::ScrollSmartReel { device, state } => setting(
            find_device(&devices, &device)?,
            Setting::ScrollSmartReel(matches!(state, Switch::On)),
        ),
        DaemonAction::KeyswitchOptimization { device, mode } => setting(
            find_device(&devices, &device)?,
            Setting::KeyswitchOptimization(matches!(mode, KeyswitchModeArg::Gaming)),
        ),
        DaemonAction::HyperPollingLed { device, mode } => Command::HyperPollingLed {
            serial: find_device(&devices, &device)?.serial.clone(),
            mode,
        },
        DaemonAction::HyperPollingMultiLed {
            device,
            mode1,
            mode2,
            mode3,
        } => Command::HyperPollingMultiLed {
            serial: find_device(&devices, &device)?.serial.clone(),
            modes: [mode1, mode2, mode3],
        },
        DaemonAction::HyperPollingPair { device, pid } => Command::HyperPollingPair {
            serial: find_device(&devices, &device)?.serial.clone(),
            pid: mouse_pid(&pid)?,
        },
        DaemonAction::HyperPollingUnpair { device, pid } => Command::HyperPollingUnpair {
            serial: find_device(&devices, &device)?.serial.clone(),
            pid: mouse_pid(&pid)?,
        },
        DaemonAction::Screensaver { state } => Command::Screensaver(matches!(state, Switch::On)),
    };
    client.run(&command)
}

fn mouse_pid(text: &str) -> Result<u16> {
    let trimmed = text.trim();
    let hex = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"));
    let pid = match hex {
        Some(hex) => u16::from_str_radix(hex, 16)?,
        None => trimmed.parse()?,
    };
    ensure!(
        HYPER_POLLING_MICE.iter().any(|(known, _)| *known == pid),
        "unknown mouse id: {text}"
    );
    Ok(pid)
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
    let onoff = |on: bool| {
        if on {
            t("açık", "on")
        } else {
            t("kapalı", "off")
        }
    };
    if let Some(active) = device.logo_active {
        println!("  {}: {}", t("Logo ışığı", "Logo light"), onoff(active));
    }
    if device.charge_effect || device.charge_colour {
        let mut parts = Vec::new();
        if device.charge_effect {
            parts.push(t("Cihaz efekti", "Device effect"));
        }
        if device.charge_colour {
            parts.push(t("Şarj rengi", "Charge color"));
        }
        println!(
            "  {}: {}",
            t("Şarj ışığı", "Charging light"),
            parts.join(", ")
        );
    }
    if let Some(mode) = device.macro_mode {
        println!("  {}: {}", t("Makro ışığı", "Macro light"), onoff(mode));
    }
    if let Some(effect) = device.macro_effect {
        let label = if effect == 0 {
            t("Sabit", "Steady")
        } else {
            t("Yanıp sönen", "Blinking")
        };
        println!("  {}: {label}", t("Yanma biçimi", "Light style"));
    }
    if let Some(mode) = device.scroll_mode {
        let label = if mode {
            t("Serbest dönüş", "Free spin")
        } else {
            t("Kademeli", "Tactile")
        };
        println!("  {}: {label}", t("Tekerlek", "Scroll wheel"));
    }
    if let Some(on) = device.scroll_acceleration {
        println!("  {}: {}", t("Hızlanma", "Acceleration"), onoff(on));
    }
    if let Some(on) = device.scroll_smart_reel {
        println!("  {}: {}", t("Akıllı kaydırma", "Smart reel"), onoff(on));
    }
    if let Some(gaming) = device.keyswitch_optimization {
        let label = if gaming {
            t("Oyun", "Gaming")
        } else {
            t("Yazma", "Typing")
        };
        println!("  {}: {label}", t("Yazma / oyun", "Typing / gaming"));
    }
    if let Some(leds) = &device.profile_leds {
        let mut parts = Vec::new();
        for (led, label) in [
            (ProfileLed::Red, t("Kırmızı", "Red")),
            (ProfileLed::Green, t("Yeşil", "Green")),
            (ProfileLed::Blue, t("Mavi", "Blue")),
        ] {
            if let Some(on) = leds.get(led) {
                parts.push(format!("{label} {}", onoff(on)));
            }
        }
        println!(
            "  {}: {}",
            t("Profil ışıkları", "Profile lights"),
            parts.join(", ")
        );
    }
    if let Some(channels) = &device.channels {
        println!(
            "  {}",
            fill(
                t("Kanal sayısı: {}", "Channels: {}"),
                &[&channels.count.to_string()]
            )
        );
        for entry in &channels.entries {
            let number = entry.number.to_string();
            if let Some(percent) = entry.brightness {
                println!(
                    "    {} {}",
                    fill(
                        t("Kanal {} parlaklığı", "Channel {} brightness"),
                        &[&number]
                    ),
                    gui::percent_text(percent)
                );
            }
            if let Some(size) = entry.size {
                println!(
                    "    {}: {size}",
                    fill(t("Kanal {} LED sayısı", "Channel {} LED count"), &[&number])
                );
            }
        }
    }
    if let Some(hyper) = &device.hyper_polling {
        if let Some(mode) = hyper.led {
            let label = match mode {
                1 => t("Bağlantı", "Connection"),
                2 => t("Pil", "Battery"),
                3 => t("Pil uyarısı", "Battery warning"),
                _ => "",
            };
            println!("  {}: {label}", t("Alıcı ışığı", "Receiver light"));
        }
        if let Some(modes) = hyper.multi {
            println!(
                "  {}: {},{},{}",
                t("Alıcı ışıkları", "Receiver lights"),
                modes[0],
                modes[1],
                modes[2]
            );
        }
        if hyper.pair || hyper.unpair {
            println!("  pair: {}, unpair: {}", hyper.pair, hyper.unpair);
        }
    }
    if let Some(present) = device.mug {
        let label = if present {
            t("Kupa yerinde.", "The mug is on the holder.")
        } else {
            t("Kupa yok.", "No mug on the holder.")
        };
        println!("  {}: {label}", t("Kupa", "Mug"));
    }
    println!(
        "  {}",
        fill(t("Seri no {}", "Serial {}"), &[&device.serial])
    );
    println!(
        "  {}",
        fill(
            t("Yazılım {}", "Firmware {}"),
            &[device.firmware.as_deref().unwrap_or("-")]
        )
    );
    if let Some((vid, pid)) = device.vid_pid {
        println!(
            "  {}",
            fill(
                t("USB kimliği {}", "USB id {}"),
                &[&format!("{vid:04x}:{pid:04x}")]
            )
        );
    }
    if let Some(version) = &device.driver_version {
        println!(
            "  {}",
            fill(t("Sürücü sürümü {}", "Driver version {}"), &[version])
        );
    }
    if let Some(url) = &device.image_url {
        println!("  image: {url}");
    }
}
