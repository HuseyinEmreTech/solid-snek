//! OpenRazer daemon'ı ile oturum D-Bus'ı üzerinden konuşur.

use std::collections::HashSet;
use std::ops::RangeInclusive;
use std::str::FromStr;

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use zbus::blocking::Connection;
use zbus::zvariant::{DynamicType, OwnedValue};

use crate::desk::Desk;
use crate::keys::{KeyColors, Store};
use crate::lang::t;
use crate::preferences::Preferences;

const BUS: &str = "org.linrazer";
const STOCK_BUS: &str = "org.razer";
const DBUS_PATH: &str = "/org/freedesktop/DBus";
const DBUS_NAME: &str = "org.freedesktop.DBus";
const ROOT_PATH: &str = "/org/razer";
const MISC: &str = "razer.device.misc";
const POWER: &str = "razer.device.power";
const DPI: &str = "razer.device.dpi";
const CHROMA: &str = "razer.device.lighting.chroma";
const GAME_MODE: &str = "razer.device.led.gamemode";
const MIN_DPI: u16 = 100;
/// Sürücü bu sınırların dışını sessizce kırpar.
pub const IDLE_MINUTES: RangeInclusive<u16> = 1..=15;
pub const LOW_BATTERY_PERCENT: RangeInclusive<u8> = 5..=25;
pub const MAX_DPI_STAGES: usize = 5;
/// Tuş adresleri donanımda doğrulanmış klavyeler; başkasında tuş tuş renk önerilmez.
const PER_KEY_KEYBOARDS: [&str; 1] = ["Razer BlackWidow V4"];
/// Daemon'ın dalgacık karesi arası, saniye; resmi istemciyle aynı.
const RIPPLE_INTERVAL: f64 = 0.05;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rgb(pub [u8; 3]);

impl FromStr for Rgb {
    type Err = anyhow::Error;

    fn from_str(text: &str) -> Result<Self> {
        let hex = text.strip_prefix('#').unwrap_or(text);
        ensure!(
            hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()),
            "{}: {text}",
            t(
                "renk 44D62C biçiminde olmalı",
                "color must look like 44D62C"
            )
        );
        let value = u32::from_str_radix(hex, 16)?;
        let [_, r, g, b] = value.to_be_bytes();
        Ok(Self([r, g, b]))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, clap::ValueEnum)]
pub enum Zone {
    Main,
    Logo,
    Scroll,
    Backlight,
    Left,
    Right,
}

impl Zone {
    pub const ALL: [Self; 6] = [
        Self::Main,
        Self::Logo,
        Self::Scroll,
        Self::Backlight,
        Self::Left,
        Self::Right,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Main => t("Tüm cihaz", "Whole device"),
            Self::Logo => t("Logo", "Logo"),
            Self::Scroll => t("Tekerlek", "Scroll wheel"),
            Self::Backlight => t("Arka ışık", "Backlight"),
            Self::Left => t("Sol", "Left"),
            Self::Right => t("Sağ", "Right"),
        }
    }

    /// Metot adlarındaki bölge eki: `setLogoStatic` içindeki `Logo`.
    fn infix(self) -> &'static str {
        match self {
            Self::Main => "",
            Self::Logo => "Logo",
            Self::Scroll => "Scroll",
            Self::Backlight => "Backlight",
            Self::Left => "Left",
            Self::Right => "Right",
        }
    }

    fn effect_interface(self) -> &'static str {
        match self {
            Self::Main => CHROMA,
            Self::Logo => "razer.device.lighting.logo",
            Self::Scroll => "razer.device.lighting.scroll",
            Self::Backlight => "razer.device.lighting.backlight",
            Self::Left => "razer.device.lighting.left",
            Self::Right => "razer.device.lighting.right",
        }
    }

    fn brightness_interface(self) -> &'static str {
        match self {
            Self::Main => "razer.device.lighting.brightness",
            other => other.effect_interface(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum Effect {
    None,
    Static,
    Spectrum,
    Wave,
    Wheel,
    Reactive,
    BreathSingle,
    BreathDual,
    BreathRandom,
    Starlight,
    StarlightSingle,
    StarlightDual,
    Ripple,
    RippleRandom,
}

impl Effect {
    pub const ALL: [Self; 14] = [
        Self::None,
        Self::Static,
        Self::Spectrum,
        Self::Wave,
        Self::Wheel,
        Self::Reactive,
        Self::BreathSingle,
        Self::BreathDual,
        Self::BreathRandom,
        Self::Starlight,
        Self::StarlightSingle,
        Self::StarlightDual,
        Self::Ripple,
        Self::RippleRandom,
    ];

    pub fn color_count(self) -> usize {
        match self {
            Self::Static
            | Self::Reactive
            | Self::BreathSingle
            | Self::StarlightSingle
            | Self::Ripple => 1,
            Self::BreathDual | Self::StarlightDual => 2,
            Self::None
            | Self::Spectrum
            | Self::Wave
            | Self::Wheel
            | Self::BreathRandom
            | Self::Starlight
            | Self::RippleRandom => 0,
        }
    }

    pub fn has_speed(self) -> bool {
        matches!(
            self,
            Self::Reactive | Self::Starlight | Self::StarlightSingle | Self::StarlightDual
        )
    }

    pub fn has_direction(self) -> bool {
        matches!(self, Self::Wave | Self::Wheel)
    }

    /// Daemon'ın kaydettiği ad. Bu uygulamanın sunmadığı efektlerde (`blinking` gibi) boştur.
    fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "none" => Self::None,
            "static" => Self::Static,
            "spectrum" => Self::Spectrum,
            "wave" => Self::Wave,
            "wheel" => Self::Wheel,
            "reactive" => Self::Reactive,
            "breathSingle" => Self::BreathSingle,
            "breathDual" => Self::BreathDual,
            "breathRandom" => Self::BreathRandom,
            "starlightRandom" => Self::Starlight,
            "starlightSingle" => Self::StarlightSingle,
            "starlightDual" => Self::StarlightDual,
            "ripple" => Self::Ripple,
            "rippleRandomColour" => Self::RippleRandom,
            _ => return None,
        })
    }

    /// Bölgenin gösterebildiği en yakın efekt.
    fn closest(self, supported: &[Self]) -> Option<Self> {
        let fallback = if self.color_count() > 0 {
            Self::Static
        } else {
            Self::Spectrum
        };
        [self, fallback]
            .into_iter()
            .find(|effect| supported.contains(effect))
    }

    fn interface(self, zone: Zone) -> &'static str {
        match self {
            Self::Ripple | Self::RippleRandom => "razer.device.lighting.custom",
            _ => zone.effect_interface(),
        }
    }

    fn method(self, zone: Zone) -> String {
        let suffix = match self {
            Self::None => "None",
            Self::Static => "Static",
            Self::Spectrum => "Spectrum",
            Self::Wave => "Wave",
            Self::Wheel => "Wheel",
            Self::Reactive => "Reactive",
            Self::BreathSingle => "BreathSingle",
            Self::BreathDual => "BreathDual",
            Self::BreathRandom => "BreathRandom",
            Self::Starlight => "StarlightRandom",
            Self::StarlightSingle => "StarlightSingle",
            Self::StarlightDual => "StarlightDual",
            Self::Ripple => "Ripple",
            Self::RippleRandom => "RippleRandomColour",
        };
        format!("set{}{suffix}", zone.infix())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EffectArgs {
    pub color: Rgb,
    pub color2: Rgb,
    /// 1 (kısa) ile 4 (uzun) arası.
    pub speed: u8,
    /// 1 veya 2.
    pub direction: i32,
}

impl Default for EffectArgs {
    fn default() -> Self {
        Self {
            color: Rgb([0x44, 0xD6, 0x2C]),
            color2: Rgb([0x00, 0x66, 0xFF]),
            speed: 2,
            direction: 1,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ZoneState {
    pub zone: Zone,
    pub effects: Vec<Effect>,
    /// Bölgenin şu anki efekti; bilinmiyorsa boş.
    pub current: Option<Effect>,
    pub args: EffectArgs,
    pub brightness: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Battery {
    /// Cihaz uykudayken veya kapalıyken okunamaz.
    pub percent: Option<f64>,
    pub charging: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Dpi {
    pub x: u16,
    pub y: u16,
    pub max: u16,
    /// Bazı eski fareler tek DPI değeri alır; daemon onlarda y = 0 bekler.
    pub single_axis: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PollRate {
    pub hz: u16,
    /// Eski farelerde daemon listeyi bildirmez.
    pub supported: Vec<u16>,
}

/// Farenin DPI düğmesiyle gezilen kademeler.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DpiStages {
    /// 1'den başlar.
    pub active: u8,
    pub values: Vec<(u16, u16)>,
}

/// Her biri yalnızca cihaz destekliyor ve şu an okunabiliyorsa doludur.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Settings {
    pub poll_rate: Option<PollRate>,
    pub game_mode: Option<bool>,
    pub dpi_stages: Option<DpiStages>,
    pub idle_minutes: Option<u16>,
    pub low_battery: Option<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Setting {
    PollRate(u16),
    GameMode(bool),
    DpiStages(DpiStages),
    IdleMinutes(u16),
    LowBattery(u8),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Device {
    pub serial: String,
    pub name: String,
    pub kind: String,
    pub firmware: Option<String>,
    pub battery: Option<Battery>,
    pub dpi: Option<Dpi>,
    pub settings: Settings,
    pub zones: Vec<ZoneState>,
    /// `tr_TR` gibi; klavye değilse boş.
    pub layout: Option<String>,
    /// Yalnızca tuş tuş renk verilebilen klavyelerde doludur.
    pub keys: Option<KeyColors>,
    /// Işıkları kare kare gönderilebiliyor mu.
    pub frames: bool,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Snapshot {
    pub devices: Vec<Device>,
    pub sync_effects: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    Refresh,
    Effect {
        serial: String,
        zone: Zone,
        effect: Effect,
        args: EffectArgs,
    },
    Brightness {
        serial: String,
        zone: Zone,
        percent: f64,
    },
    Dpi {
        serial: String,
        x: u16,
        y: u16,
    },
    Setting {
        serial: String,
        setting: Setting,
    },
    SyncEffects(bool),
    Keys {
        serial: String,
        colors: KeyColors,
    },
    SaveDesk(Desk),
    SavePreferences(Preferences),
    RefreshHeadset,
    RefreshAudio,
    AudioMute {
        channel: crate::audio::Channel,
        muted: bool,
    },
    AudioVolume {
        channel: crate::audio::Channel,
        percent: u8,
    },
    StartDaemon,
}

impl Command {
    /// Aynı ayarın yeni değeri mi; öyleyse bekleyen eskisi gönderilmez.
    pub fn replaces(&self, old: &Self) -> bool {
        use std::mem::discriminant;
        let same_target = match (self, old) {
            (
                Self::Effect { serial, zone, .. },
                Self::Effect {
                    serial: old_serial,
                    zone: old_zone,
                    ..
                },
            )
            | (
                Self::Brightness { serial, zone, .. },
                Self::Brightness {
                    serial: old_serial,
                    zone: old_zone,
                    ..
                },
            ) => serial == old_serial && zone == old_zone,
            (
                Self::Setting { serial, setting },
                Self::Setting {
                    serial: old_serial,
                    setting: old_setting,
                },
            ) => serial == old_serial && discriminant(setting) == discriminant(old_setting),
            (Self::Dpi { serial, .. }, Self::Dpi { serial: old, .. })
            | (Self::Keys { serial, .. }, Self::Keys { serial: old, .. }) => serial == old,
            (
                Self::AudioMute { channel, .. },
                Self::AudioMute {
                    channel: old_channel,
                    ..
                },
            )
            | (
                Self::AudioVolume { channel, .. },
                Self::AudioVolume {
                    channel: old_channel,
                    ..
                },
            ) => channel == old_channel,
            _ => true,
        };
        discriminant(self) == discriminant(old) && same_target
    }
}

/// Daemon'a hiç ulaşılamadı; pencere bunu ayrı bir sayfayla anlatır.
#[derive(Debug)]
pub struct DaemonMissing;

impl std::fmt::Display for DaemonMissing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(t(
            "OpenRazer daemon çalışmıyor (openrazer-daemon)",
            "the OpenRazer daemon is not running (openrazer-daemon)",
        ))
    }
}

impl std::error::Error for DaemonMissing {}

/// Cihazın D-Bus'ta sunduğu `arayüz.metot` adları.
struct Capabilities(HashSet<String>);

impl Capabilities {
    fn from_xml(xml: &str) -> Result<Self> {
        let node = zbus_xml::Node::from_reader(xml.as_bytes())?;
        Ok(Self(
            node.interfaces()
                .iter()
                .flat_map(|interface| {
                    interface
                        .methods()
                        .iter()
                        .map(move |method| format!("{}.{}", interface.name(), method.name()))
                })
                .collect(),
        ))
    }

    fn has(&self, interface: &str, method: &str) -> bool {
        self.0.contains(&format!("{interface}.{method}"))
    }

    fn effects(&self, zone: Zone) -> Vec<Effect> {
        Effect::ALL
            .into_iter()
            .filter(|effect| self.has(effect.interface(zone), &effect.method(zone)))
            .collect()
    }
}

pub struct Client {
    connection: Connection,
    bus: &'static str,
}

/// D-Bus istemcisi gerektirmeyen komutlar; istemci gerekenlerde `None`.
pub fn run_without_client(command: &Command) -> Option<Result<()>> {
    match command {
        Command::SavePreferences(preferences) => Some(crate::tray::apply(preferences)),
        Command::StartDaemon => Some(start_daemon()),
        Command::Refresh | Command::RefreshHeadset | Command::RefreshAudio => Some(Ok(())),
        Command::AudioMute { channel, muted } => Some(crate::audio::set_mute(*channel, *muted)),
        Command::AudioVolume { channel, percent } => {
            Some(crate::audio::set_volume(*channel, *percent))
        }
        _ => None,
    }
}

/// İki servis de aynı nesne yollarını sunar; önce bu çatalınkini, sonra dağıtımınkini seçer.
fn choose_bus(linrazer: bool, razer: bool, activatable: &[String]) -> Option<&'static str> {
    if linrazer {
        Some(BUS)
    } else if razer {
        Some(STOCK_BUS)
    } else if activatable.iter().any(|name| name == BUS) {
        Some(BUS)
    } else if activatable.iter().any(|name| name == STOCK_BUS) {
        Some(STOCK_BUS)
    } else {
        None
    }
}

fn dbus_call<B, R>(connection: &Connection, method: &str, body: &B) -> Result<R>
where
    B: serde::Serialize + DynamicType,
    R: serde::de::DeserializeOwned + zbus::zvariant::Type,
{
    let reply = connection
        .call_method(Some(DBUS_NAME), DBUS_PATH, Some(DBUS_NAME), method, body)
        .with_context(|| format!("{DBUS_NAME}.{method}"))?;
    reply
        .body()
        .deserialize()
        .with_context(|| format!("{DBUS_NAME}.{method}"))
}

fn has_owner(connection: &Connection, name: &str) -> bool {
    dbus_call::<_, bool>(connection, "NameHasOwner", &(name,)).unwrap_or(false)
}

impl Client {
    pub fn connect() -> Result<Self> {
        let connection = Connection::session().context(t(
            "oturum D-Bus'ına bağlanılamadı",
            "could not connect to the session D-Bus",
        ))?;
        let linrazer = has_owner(&connection, BUS);
        let razer = !linrazer && has_owner(&connection, STOCK_BUS);
        let activatable = if linrazer || razer {
            Vec::new()
        } else {
            dbus_call::<_, Vec<String>>(&connection, "ListActivatableNames", &())
                .unwrap_or_default()
        };
        let bus = choose_bus(linrazer, razer, &activatable).ok_or(DaemonMissing)?;
        Ok(Self { connection, bus })
    }

    fn call<B, R>(&self, path: &str, interface: &str, method: &str, body: &B) -> Result<R>
    where
        B: serde::Serialize + DynamicType,
        R: serde::de::DeserializeOwned + zbus::zvariant::Type,
    {
        let reply = self
            .connection
            .call_method(Some(self.bus), path, Some(interface), method, body)
            .map_err(explain)?;
        reply
            .body()
            .deserialize()
            .with_context(|| format!("{method}: {}", t("yanıt çözülemedi", "unreadable reply")))
    }

    fn serials(&self) -> Result<Vec<String>> {
        self.call(ROOT_PATH, "razer.devices", "getDevices", &())
    }

    pub fn snapshot(&self) -> Result<Snapshot> {
        let devices = self
            .serials()?
            .into_iter()
            .map(|serial| self.device(serial))
            .collect::<Result<_>>()?;
        let sync_effects = self.call(ROOT_PATH, "razer.devices", "getSyncEffects", &())?;
        Ok(Snapshot {
            devices,
            sync_effects,
        })
    }

    fn capabilities(&self, serial: &str, path: &str) -> Result<Capabilities> {
        let xml: String = self.call(
            path,
            "org.freedesktop.DBus.Introspectable",
            "Introspect",
            &(),
        )?;
        Capabilities::from_xml(&xml).with_context(|| {
            format!(
                "{serial}: {}",
                t("özellikler okunamadı", "unreadable features")
            )
        })
    }

    fn battery(&self, path: &str, caps: &Capabilities) -> Option<Battery> {
        caps.has(POWER, "getBattery").then(|| Battery {
            percent: self
                .call(path, POWER, "getBattery", &())
                .ok()
                .filter(|percent: &f64| *percent >= 0.0),
            charging: caps.has(POWER, "isCharging")
                && self.call(path, POWER, "isCharging", &()).unwrap_or(false),
        })
    }

    /// Pil sunan cihazlar: (seri numarası, ad, tür, pil).
    pub fn batteries(&self) -> Result<Vec<(String, String, String, Battery)>> {
        let mut batteries = Vec::new();
        for serial in self.serials()? {
            let path = device_path(&serial);
            let caps = self.capabilities(&serial, &path)?;
            let Some(battery) = self.battery(&path, &caps) else {
                continue;
            };
            let name: String = self.call(&path, MISC, "getDeviceName", &())?;
            let kind: String = self.call(&path, MISC, "getDeviceType", &())?;
            batteries.push((serial, name, kind, battery));
        }
        Ok(batteries)
    }

    fn device(&self, serial: String) -> Result<Device> {
        let path = device_path(&serial);
        let caps = self.capabilities(&serial, &path)?;
        let battery = self.battery(&path, &caps);

        let zones = Zone::ALL
            .into_iter()
            .filter_map(|zone| {
                let interface = zone.brightness_interface();
                let getter = format!("get{}Brightness", zone.infix());
                let brightness = caps
                    .has(interface, &getter)
                    .then(|| self.call(&path, interface, &getter, &()).ok())
                    .flatten();
                let effects = caps.effects(zone);
                let (current, args) = self.current_effect(&path, &caps, zone);
                (!effects.is_empty() || brightness.is_some()).then_some(ZoneState {
                    zone,
                    effects,
                    current,
                    args,
                    brightness,
                })
            })
            .collect();

        let name: String = self.call(&path, MISC, "getDeviceName", &())?;
        Ok(Device {
            layout: self.read(&path, &caps, MISC, "getKeyboardLayout"),
            keys: self.keys(&path, &caps, &serial, &name),
            frames: caps.has(CHROMA, "setKeyRow"),
            name,
            kind: self.call(&path, MISC, "getDeviceType", &())?,
            firmware: self.call(&path, MISC, "getFirmware", &()).ok(),
            battery,
            dpi: self.dpi(&path, &caps),
            settings: self.settings(&path, &caps),
            zones,
            serial,
        })
    }

    fn current_effect(
        &self,
        path: &str,
        caps: &Capabilities,
        zone: Zone,
    ) -> (Option<Effect>, EffectArgs) {
        let interface = zone.effect_interface();
        let getter = |name: &str| format!("get{}{name}", zone.infix());
        let mut args = EffectArgs::default();
        let effect = self
            .read::<String>(path, caps, interface, &getter("Effect"))
            .and_then(|name| Effect::from_name(&name));
        let colors: Option<Vec<u8>> = self.read(path, caps, interface, &getter("EffectColors"));
        if let Some([r, g, b, r2, g2, b2, ..]) = colors.as_deref() {
            args.color = Rgb([*r, *g, *b]);
            args.color2 = Rgb([*r2, *g2, *b2]);
        }
        if let Some(speed) = self.read::<i32>(path, caps, interface, &getter("EffectSpeed")) {
            args.speed = speed.clamp(1, 4) as u8;
        }
        if let Some(direction) = self.read::<i32>(path, caps, interface, &getter("WaveDir")) {
            args.direction = direction.clamp(1, 2);
        }
        (effect, args)
    }

    fn keys(&self, path: &str, caps: &Capabilities, serial: &str, name: &str) -> Option<KeyColors> {
        if !PER_KEY_KEYBOARDS.contains(&name) || !caps.has(CHROMA, "setKeyRow") {
            return None;
        }
        let size: Vec<i32> = self.read(path, caps, MISC, "getMatrixDimensions")?;
        let &[rows, columns] = size.as_slice() else {
            return None;
        };
        let size = (usize::try_from(rows).ok()?, usize::try_from(columns).ok()?);
        // Dosya okunamazsa renkler boş başlar; hata, kaydetmeye çalışınca gösterilir.
        let stored = Store::open().ok();
        Some(
            stored
                .and_then(|store| store.get(serial, size).cloned())
                .unwrap_or_else(|| KeyColors::rainbow(size)),
        )
    }

    /// Masaüstü ayarlarında animasyonlar kapatılmış mı.
    pub fn animations_enabled(&self) -> bool {
        self.connection
            .call_method(
                Some("org.freedesktop.portal.Desktop"),
                "/org/freedesktop/portal/desktop",
                Some("org.freedesktop.portal.Settings"),
                "ReadOne",
                &("org.gnome.desktop.interface", "enable-animations"),
            )
            .ok()
            .and_then(|reply| reply.body().deserialize::<OwnedValue>().ok())
            .and_then(|value| bool::try_from(value).ok())
            .unwrap_or(true)
    }

    fn settings(&self, path: &str, caps: &Capabilities) -> Settings {
        let poll_rate = self
            .read::<i32>(path, caps, MISC, "getPollRate")
            .and_then(|hz| u16::try_from(hz).ok())
            .map(|hz| PollRate {
                hz,
                supported: self
                    .read(path, caps, MISC, "getSupportedPollRates")
                    .unwrap_or_else(|| vec![125, 500, 1000]),
            });
        Settings {
            poll_rate: poll_rate.filter(|_| caps.has(MISC, "setPollRate")),
            game_mode: self.read(path, caps, GAME_MODE, "getGameMode"),
            dpi_stages: self
                .read::<(u8, Vec<(u16, u16)>)>(path, caps, DPI, "getDPIStages")
                .map(|(active, values)| DpiStages { active, values }),
            idle_minutes: self
                .read::<u16>(path, caps, POWER, "getIdleTime")
                .map(|seconds| seconds.div_ceil(60)),
            low_battery: self.read(path, caps, POWER, "getLowBatteryThreshold"),
        }
    }

    /// Uyuyan kablosuz cihaz zaman aşımı verir; o değer bu turda boş kalır.
    fn read<R>(&self, path: &str, caps: &Capabilities, interface: &str, method: &str) -> Option<R>
    where
        R: serde::de::DeserializeOwned + zbus::zvariant::Type,
    {
        caps.has(interface, method)
            .then(|| self.call(path, interface, method, &()).ok())
            .flatten()
    }

    fn dpi(&self, path: &str, caps: &Capabilities) -> Option<Dpi> {
        if !caps.has(DPI, "setDPI") || !caps.has(DPI, "getDPI") {
            return None;
        }
        let current: Vec<i32> = self.call(path, DPI, "getDPI", &()).ok()?;
        let single_axis = caps.has(DPI, "availableDPI");
        let max = if single_axis {
            let available: Vec<i32> = self.call(path, DPI, "availableDPI", &()).ok()?;
            available.into_iter().max()?
        } else if caps.has(DPI, "maxDPI") {
            self.call(path, DPI, "maxDPI", &()).ok()?
        } else {
            return None;
        };
        let x = u16::try_from(*current.first()?).ok()?;
        Some(Dpi {
            x,
            y: current
                .get(1)
                .and_then(|y| u16::try_from(*y).ok())
                .unwrap_or(x),
            max: u16::try_from(max).ok()?,
            single_axis,
        })
    }

    pub fn run(&self, command: &Command) -> Result<()> {
        if let Some(result) = run_without_client(command) {
            return result;
        }
        match command {
            Command::Effect {
                serial,
                zone,
                effect,
                args,
            } => {
                self.set_effect(serial, *zone, *effect, *args)?;
                // Eşitleme açıkken efekt takılı bütün klavyelere gider, tuş renkleri hepsinde
                // kalkar. Takılı olmayan klavye kendi renklerini korur.
                let synced: bool = self.call(ROOT_PATH, "razer.devices", "getSyncEffects", &())?;
                let changed = if synced {
                    if *zone == Zone::Main {
                        self.match_lights(serial, *effect, *args)?;
                    }
                    self.serials()?
                } else {
                    vec![serial.clone()]
                };
                Store::open()?.deactivate(&changed)
            }
            Command::Brightness {
                serial,
                zone,
                percent,
            } => {
                ensure!(
                    (0.0..=100.0).contains(percent),
                    "{}",
                    t(
                        "parlaklık 0 ile 100 arasında olmalı",
                        "brightness must be between 0 and 100"
                    )
                );
                self.call(
                    &device_path(serial),
                    zone.brightness_interface(),
                    &format!("set{}Brightness", zone.infix()),
                    percent,
                )
            }
            Command::Dpi { serial, x, y } => {
                let path = device_path(serial);
                self.call(&path, DPI, "setDPI", &(*x, *y))
            }
            Command::Setting { serial, setting } => self.set(&device_path(serial), setting),
            Command::SyncEffects(enabled) => {
                self.set_sync(*enabled)?;
                if *enabled { self.sync_now() } else { Ok(()) }
            }
            Command::Keys { serial, colors } => self.set_keys(serial, colors),
            Command::SaveDesk(desk) => desk.save(),
            Command::SavePreferences(_)
            | Command::Refresh
            | Command::RefreshHeadset
            | Command::RefreshAudio
            | Command::AudioMute { .. }
            | Command::AudioVolume { .. }
            | Command::StartDaemon => unreachable!("handled without the client"),
        }
    }

    fn set_sync(&self, enabled: bool) -> Result<()> {
        self.call(ROOT_PATH, "razer.devices", "syncEffects", &enabled)
    }

    /// Eşitleme açılınca klavyenin ışığı hemen ötekilere geçer; servis bunu kendisi yapmaz.
    fn sync_now(&self) -> Result<()> {
        let devices = self.snapshot()?.devices;
        let source = devices
            .iter()
            .find(|device| device.kind == "keyboard")
            .or(devices.first());
        // Elle boyanan tuşlar yalnızca klavyeye aittir.
        let Some(source) =
            source.filter(|device| device.keys.as_ref().is_none_or(|keys| !keys.active))
        else {
            return Ok(());
        };
        match source.zones.iter().find(|state| state.zone == Zone::Main) {
            Some(state) if state.current.is_some() => {
                self.run(&crate::desk::effect_command(&source.serial, state))
            }
            _ => Ok(()),
        }
    }

    /// Servis yalnızca "tüm cihaz" ışığını eşitler. Logo ve tekerlek eski efektinde kalır, cihaz
    /// yeniden bağlanınca da o geri gelirdi; bu yüzden her bölgeye ayrıca yazılır.
    fn match_lights(&self, source: &str, effect: Effect, args: EffectArgs) -> Result<()> {
        let serials = self.serials()?;
        // Açık kalırsa farenin yedek efekti klavyeye geri gider.
        self.set_sync(false)?;
        for serial in &serials {
            let Ok(caps) = self.capabilities(serial, &device_path(serial)) else {
                continue;
            };
            for zone in Zone::ALL {
                if serial == source && zone == Zone::Main {
                    continue;
                }
                if let Some(effect) = effect.closest(&caps.effects(zone)) {
                    // Uyuyan cihaz ötekileri engellemesin.
                    self.set_effect(serial, zone, effect, args).ok();
                }
            }
        }
        self.set_sync(true)
    }

    /// Geçici ışık karesi. Cihaz kare kipine `apply` ile geçer, kayıtlı efekti değişmez.
    pub fn frame(&self, serial: &str, rows: &Vec<u8>, apply: bool) -> Result<()> {
        let path = device_path(serial);
        self.call::<_, ()>(&path, CHROMA, "setKeyRow", rows)?;
        if apply {
            self.call::<_, ()>(&path, CHROMA, "setCustom", &())?;
        }
        Ok(())
    }

    fn set_keys(&self, serial: &str, colors: &KeyColors) -> Result<()> {
        let path = device_path(serial);
        for (row, cells) in colors.rows.iter().enumerate() {
            let last = cells.len().checked_sub(1).context("boş satır")?;
            let mut payload = vec![u8::try_from(row)?, 0, u8::try_from(last)?];
            payload.extend(cells.iter().flat_map(|color| color.0));
            self.call::<_, ()>(&path, CHROMA, "setKeyRow", &payload)?;
        }
        self.call::<_, ()>(&path, CHROMA, "setCustom", &())?;
        let mut colors = colors.clone();
        colors.active = true;
        Store::open()?.put(serial, colors)
    }

    fn set(&self, path: &str, setting: &Setting) -> Result<()> {
        match setting {
            Setting::PollRate(hz) => self.call(path, MISC, "setPollRate", hz),
            Setting::GameMode(enabled) => self.call(path, GAME_MODE, "setGameMode", enabled),
            Setting::DpiStages(stages) => {
                stages.check()?;
                self.call(path, DPI, "setDPIStages", &(stages.active, &stages.values))
            }
            Setting::IdleMinutes(minutes) => {
                ensure!(
                    IDLE_MINUTES.contains(minutes),
                    "{}",
                    t(
                        "uyku süresi 1 ile 15 dakika arasında olmalı",
                        "sleep time must be 1 to 15 minutes"
                    )
                );
                self.call(path, POWER, "setIdleTime", &(minutes * 60))
            }
            Setting::LowBattery(percent) => {
                ensure!(
                    LOW_BATTERY_PERCENT.contains(percent),
                    "{}",
                    t(
                        "düşük pil eşiği %5 ile %25 arasında olmalı",
                        "low battery level must be 5% to 25%"
                    )
                );
                self.call(path, POWER, "setLowBatteryThreshold", percent)
            }
        }
    }

    fn set_effect(&self, serial: &str, zone: Zone, effect: Effect, args: EffectArgs) -> Result<()> {
        ensure!(
            (1..=4).contains(&args.speed),
            "{}",
            t("hız 1 ile 4 arasında olmalı", "speed must be 1 to 4")
        );
        ensure!(
            (1..=2).contains(&args.direction),
            "{}",
            t("yön 1 veya 2 olmalı", "direction must be 1 or 2")
        );
        let path = device_path(serial);
        let interface = effect.interface(zone);
        let method = effect.method(zone);
        let Rgb([r, g, b]) = args.color;
        let Rgb([r2, g2, b2]) = args.color2;
        match effect {
            Effect::None | Effect::Spectrum | Effect::BreathRandom => {
                self.call(&path, interface, &method, &())
            }
            Effect::Static | Effect::BreathSingle => {
                self.call(&path, interface, &method, &(r, g, b))
            }
            Effect::Wave | Effect::Wheel => self.call(&path, interface, &method, &args.direction),
            Effect::Reactive => self.call(&path, interface, &method, &(r, g, b, args.speed)),
            Effect::BreathDual => self.call(&path, interface, &method, &(r, g, b, r2, g2, b2)),
            Effect::Starlight => self.call(&path, interface, &method, &args.speed),
            Effect::StarlightSingle => self.call(&path, interface, &method, &(r, g, b, args.speed)),
            Effect::StarlightDual => self.call(
                &path,
                interface,
                &method,
                &(r, g, b, r2, g2, b2, args.speed),
            ),
            Effect::Ripple => self.call(&path, interface, &method, &(r, g, b, RIPPLE_INTERVAL)),
            Effect::RippleRandom => self.call(&path, interface, &method, &RIPPLE_INTERVAL),
        }
    }
}

impl Dpi {
    /// Komut satırından gelen değerleri cihazın kabul edeceği çifte çevirir.
    pub fn target(self, x: u16, y: Option<u16>) -> Result<(u16, u16)> {
        let range = MIN_DPI..=self.max;
        let y = y.unwrap_or(x);
        ensure!(
            range.contains(&x) && range.contains(&y),
            "{} {MIN_DPI}-{}",
            t("DPI şu aralıkta olmalı:", "DPI must be in"),
            self.max
        );
        Ok((x, if self.single_axis { 0 } else { y }))
    }

    pub fn range(self) -> std::ops::RangeInclusive<u16> {
        MIN_DPI..=self.max
    }
}

impl DpiStages {
    fn check(&self) -> Result<()> {
        ensure!(
            (1..=MAX_DPI_STAGES).contains(&self.values.len()),
            "{} 1-{MAX_DPI_STAGES}",
            t("DPI kademesi sayısı:", "number of DPI stages must be")
        );
        ensure!(
            (1..=self.values.len()).contains(&usize::from(self.active)),
            "{} 1-{}",
            t(
                "etkin kademe şu aralıkta olmalı:",
                "active stage must be in"
            ),
            self.values.len()
        );
        Ok(())
    }
}

/// Seri numarası ya da adın bir parçasıyla tek bir cihaz bulur.
pub fn find_device<'a>(devices: &'a [Device], query: &str) -> Result<&'a Device> {
    if let Some(device) = devices.iter().find(|device| device.serial == query) {
        return Ok(device);
    }
    let needle = query.to_lowercase();
    let mut matches = devices
        .iter()
        .filter(|device| device.name.to_lowercase().contains(&needle));
    match (matches.next(), matches.next()) {
        (Some(device), None) => Ok(device),
        (None, _) => bail!("{}: {query}", t("eşleşen cihaz yok", "no matching device")),
        (Some(first), Some(second)) => bail!(
            "{}: {}, {}",
            t(
                "birden fazla cihaz eşleşiyor",
                "more than one device matches"
            ),
            first.name,
            second.name
        ),
    }
}

fn device_path(serial: &str) -> String {
    format!("{ROOT_PATH}/device/{serial}")
}

fn explain(error: zbus::Error) -> anyhow::Error {
    if let zbus::Error::MethodError(name, _, _) = &error {
        match name.as_str() {
            "org.freedesktop.DBus.Error.ServiceUnknown" => return DaemonMissing.into(),
            // Asıl hata Python izi içerebildiği için kullanıcıya yalnızca açıklaması gösterilir.
            "org.freedesktop.DBus.Error.UnknownMethod" => {
                return anyhow::Error::msg(t(
                    "cihaz bu özelliği desteklemiyor",
                    "the device does not support this",
                ));
            }
            _ => {}
        }
    }
    error.into()
}

pub fn start_daemon() -> Result<()> {
    let output = std::process::Command::new("systemctl")
        .args(["--user", "start", "openrazer-daemon.service"])
        .output()
        .context("systemctl")?;
    ensure!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(serial: &str, name: &str) -> Device {
        Device {
            serial: serial.into(),
            name: name.into(),
            kind: "mouse".into(),
            firmware: None,
            battery: None,
            dpi: None,
            settings: Settings::default(),
            zones: Vec::new(),
            layout: None,
            keys: None,
            frames: false,
        }
    }

    #[test]
    fn a_zone_without_the_effect_gets_the_closest_one() {
        let logo = [Effect::None, Effect::Static, Effect::Spectrum, Effect::Wave];
        for (wanted, shown) in [
            (Effect::Wave, Effect::Wave),
            (Effect::None, Effect::None),
            (Effect::StarlightDual, Effect::Static),
            (Effect::Reactive, Effect::Static),
            (Effect::Wheel, Effect::Spectrum),
        ] {
            assert_eq!(wanted.closest(&logo), Some(shown));
        }
        assert_eq!(Effect::Wave.closest(&[]), None);
    }

    #[test]
    fn every_offered_effect_except_custom_is_recognised_when_read_back() {
        // Daemon kaydettiği adı metot adından türetir: setStarlightSingle → starlightSingle.
        for effect in Effect::ALL {
            let method = effect.method(Zone::Main);
            let name = method.trim_start_matches("set");
            let name = name[..1].to_lowercase() + &name[1..];
            assert_eq!(Effect::from_name(&name), Some(effect), "{name}");
        }
        assert_eq!(Effect::from_name("blinking"), None);
    }

    #[test]
    fn rgb_parses_hex_with_and_without_hash() {
        let expected = Rgb([0x44, 0xD6, 0x2C]);
        assert_eq!("#44D62C".parse::<Rgb>().unwrap(), expected);
        assert_eq!("44d62c".parse::<Rgb>().unwrap(), expected);
    }

    #[test]
    fn rgb_rejects_wrong_length_sign_and_non_ascii() {
        for bad in ["", "44D62", "+4D62C", "ğğğ", "44D62CFF"] {
            assert!(bad.parse::<Rgb>().is_err(), "{bad} kabul edildi");
        }
    }

    #[test]
    fn capabilities_list_only_effects_of_the_requested_zone() {
        let xml = r#"<node>
            <interface name="razer.device.lighting.chroma"><method name="setStatic"/></interface>
            <interface name="razer.device.lighting.logo"><method name="setLogoWave"/></interface>
        </node>"#;
        let caps = Capabilities::from_xml(xml).unwrap();
        assert_eq!(caps.effects(Zone::Main), [Effect::Static]);
        assert_eq!(caps.effects(Zone::Logo), [Effect::Wave]);
        assert!(caps.effects(Zone::Scroll).is_empty());
    }

    #[test]
    fn ripple_is_offered_only_for_the_whole_device() {
        let xml = r#"<node>
            <interface name="razer.device.lighting.custom"><method name="setRipple"/></interface>
        </node>"#;
        let caps = Capabilities::from_xml(xml).unwrap();
        assert_eq!(caps.effects(Zone::Main), [Effect::Ripple]);
        assert!(caps.effects(Zone::Logo).is_empty());
    }

    #[test]
    fn dpi_stages_reject_bad_count_and_active_stage() {
        let stages = |active, count| DpiStages {
            active,
            values: vec![(800, 800); count],
        };
        assert!(stages(5, 5).check().is_ok());
        for (active, count) in [(1, 0), (1, 6), (0, 3), (4, 3)] {
            assert!(stages(active, count).check().is_err(), "{active}/{count}");
        }
    }

    #[test]
    fn find_device_matches_serial_or_partial_name() {
        let devices = [
            device("A1", "Razer Cobra Pro"),
            device("B2", "Razer BlackWidow V4"),
        ];
        assert_eq!(find_device(&devices, "B2").unwrap().serial, "B2");
        assert_eq!(find_device(&devices, "cobra").unwrap().serial, "A1");
    }

    #[test]
    fn find_device_rejects_ambiguous_and_unknown_names() {
        let devices = [
            device("A1", "Razer Cobra Pro"),
            device("B2", "Razer BlackWidow V4"),
        ];
        assert!(find_device(&devices, "razer").is_err());
        assert!(find_device(&devices, "viper").is_err());
    }

    #[test]
    fn dpi_target_checks_range_and_zeroes_y_on_single_axis_mice() {
        let dpi = Dpi {
            x: 800,
            y: 800,
            max: 30000,
            single_axis: false,
        };
        assert_eq!(dpi.target(1600, None).unwrap(), (1600, 1600));
        assert_eq!(dpi.target(1600, Some(800)).unwrap(), (1600, 800));
        assert!(dpi.target(30001, None).is_err());
        assert!(dpi.target(50, None).is_err());
        let single = Dpi {
            single_axis: true,
            ..dpi
        };
        assert_eq!(single.target(1800, None).unwrap(), (1800, 0));
    }

    #[test]
    fn the_bus_is_this_forks_when_reachable_then_the_stock_one() {
        let names = |names: &[&str]| {
            names
                .iter()
                .map(|name| (*name).to_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(choose_bus(true, true, &[]), Some(BUS));
        assert_eq!(choose_bus(false, true, &[]), Some(STOCK_BUS));
        assert_eq!(choose_bus(true, false, &names(&[STOCK_BUS])), Some(BUS));
        assert_eq!(
            choose_bus(false, false, &names(&[STOCK_BUS])),
            Some(STOCK_BUS)
        );
        assert_eq!(
            choose_bus(false, false, &names(&[STOCK_BUS, BUS])),
            Some(BUS)
        );
        assert_eq!(
            choose_bus(false, false, &names(&["org.example.Other"])),
            None
        );
        assert_eq!(choose_bus(false, false, &[]), None);
    }

    #[test]
    fn refreshes_work_without_a_client() {
        for command in [
            Command::Refresh,
            Command::RefreshHeadset,
            Command::RefreshAudio,
        ] {
            assert!(matches!(run_without_client(&command), Some(Ok(()))));
        }
        assert!(run_without_client(&Command::SyncEffects(false)).is_none());
    }
}
