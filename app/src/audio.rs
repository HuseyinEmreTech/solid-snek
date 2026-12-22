//! Nari alıcısının ve Seiren mikrofonlarının ses denetimleri: PipeWire/pactl üzerinden okur ve değiştirir.

use std::collections::HashMap;

use anyhow::{Context, Result, anyhow, bail, ensure};
use serde::Deserialize;

use crate::lang::t;
use crate::pairing::{DONGLES, RAZER_VENDOR};

/// Hangi ses akışı: mikrofon kaynağı ya da kulaklık çıkışı.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Channel {
    Microphone,
    Sound,
    /// Tek başına duran Seiren mikrofonu.
    Seiren,
}

impl Channel {
    /// pactl komut adları: tekil (source/sink) ve çoğul (sources/sinks).
    fn pactl(self) -> (&'static str, &'static str) {
        match self {
            Self::Microphone | Self::Seiren => ("source", "sources"),
            Self::Sound => ("sink", "sinks"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Control {
    pub muted: bool,
    pub volume: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HeadsetAudio {
    pub microphone: Control,
    pub sound: Control,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Microphone {
    pub name: String,
    pub control: Control,
    /// USB ürün kimliği; okunamadıysa `None`.
    pub product: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Audio {
    pub headset: Option<HeadsetAudio>,
    pub microphone: Option<Microphone>,
}

#[derive(Deserialize)]
struct Entry {
    name: String,
    mute: bool,
    volume: HashMap<String, Volume>,
    #[serde(default)]
    properties: HashMap<String, String>,
}

#[derive(Deserialize)]
struct Volume {
    value_percent: String,
}

struct Found {
    name: String,
    control: Control,
    label: String,
    product: Option<u32>,
}

/// Saf çözümleme: bozuk JSON hata verir, aygıt yoksa boş sonuç döner.
pub fn parse(sinks: &str, sources: &str) -> Result<Audio> {
    let sound = find(sinks, Channel::Sound)?;
    let nari_microphone = find(sources, Channel::Microphone)?;
    let headset = match (sound, nari_microphone) {
        (Some(sound), Some(microphone)) => Some(HeadsetAudio {
            microphone: microphone.control,
            sound: sound.control,
        }),
        _ => None,
    };
    let microphone = find(sources, Channel::Seiren)?.map(|found| Microphone {
        name: found.label,
        control: found.control,
        product: found.product,
    });
    Ok(Audio {
        headset,
        microphone,
    })
}

pub fn read() -> Result<Audio> {
    let sinks = pactl(&["-f", "json", "list", "sinks"])?;
    let sources = pactl(&["-f", "json", "list", "sources"])?;
    parse(&sinks, &sources)
}

pub fn set_mute(channel: Channel, muted: bool) -> Result<()> {
    let name = device_name(channel)?;
    let (noun, _) = channel.pactl();
    let command = format!("set-{noun}-mute");
    pactl(&[&command, &name, if muted { "1" } else { "0" }]).map(|_| ())
}

pub fn set_volume(channel: Channel, percent: u8) -> Result<()> {
    ensure!(
        percent <= 100,
        "{}",
        t("ses 0 ile 100 arasında olmalı", "volume must be 0 to 100")
    );
    let name = device_name(channel)?;
    let (noun, _) = channel.pactl();
    let command = format!("set-{noun}-volume");
    let volume = format!("{percent}%");
    pactl(&[&command, &name, &volume]).map(|_| ())
}

fn device_name(channel: Channel) -> Result<String> {
    let (_, plural) = channel.pactl();
    let json = pactl(&["-f", "json", "list", plural])?;
    let found = find(&json, channel)?.with_context(|| match channel {
        Channel::Seiren => t("Mikrofon bulunamadı", "Microphone not found"),
        Channel::Microphone | Channel::Sound => {
            t("Nari ses aygıtı bulunamadı", "Nari sound device not found")
        }
    })?;
    Ok(found.name)
}

fn pactl(args: &[&str]) -> Result<String> {
    let output = std::process::Command::new("pactl")
        .env("LC_ALL", "C")
        .args(args)
        .output()
        .context(t("pactl çalıştırılamadı", "could not run pactl"))?;
    ensure!(
        output.status.success(),
        "{}: {}",
        t("pactl başarısız oldu", "pactl failed"),
        String::from_utf8_lossy(&output.stderr).trim()
    );
    String::from_utf8(output.stdout).map_err(|_| {
        anyhow!(
            "{}",
            t("pactl çıktısı okunamadı", "unreadable pactl output")
        )
    })
}

fn find(json: &str, channel: Channel) -> Result<Option<Found>> {
    let entries: Vec<Entry> = serde_json::from_str(json)
        .context(t("pactl çıktısı okunamadı", "unreadable pactl output"))?;
    for entry in entries {
        let matches = match channel {
            Channel::Seiren => is_seiren(&entry.name, &entry.properties),
            Channel::Microphone | Channel::Sound => is_nari(&entry.properties),
        };
        if !matches {
            continue;
        }
        let control = Control {
            muted: entry.mute,
            volume: volume(&entry.volume)?,
        };
        return Ok(Some(Found {
            name: entry.name,
            control,
            label: display_name(&entry.properties),
            product: entry
                .properties
                .get("device.product.id")
                .and_then(|id| parse_id(id)),
        }));
    }
    Ok(None)
}

fn is_nari(properties: &HashMap<String, String>) -> bool {
    // Monitör kaynakları da aynı kimliği taşır; yalnızca gerçek ses aygıtı sayılır.
    properties.get("device.class").map(String::as_str) == Some("sound")
        && properties
            .get("device.vendor.id")
            .and_then(|id| parse_id(id))
            == Some(RAZER_VENDOR)
        && properties
            .get("device.product.id")
            .and_then(|id| parse_id(id))
            .is_some_and(|product| DONGLES.contains(&product))
}

fn is_seiren(name: &str, properties: &HashMap<String, String>) -> bool {
    let mentions_seiren = |text: &str| text.to_ascii_lowercase().contains("seiren");
    properties.get("device.class").map(String::as_str) == Some("sound")
        && properties
            .get("device.vendor.id")
            .and_then(|id| parse_id(id))
            == Some(RAZER_VENDOR)
        && (mentions_seiren(name)
            || properties
                .get("device.product.name")
                .is_some_and(|product| mentions_seiren(product)))
}

fn display_name(properties: &HashMap<String, String>) -> String {
    ["device.description", "device.product.name"]
        .into_iter()
        .find_map(|key| properties.get(key).filter(|name| !name.is_empty()))
        .cloned()
        .unwrap_or_else(|| "Razer Seiren".to_owned())
}

fn parse_id(text: &str) -> Option<u32> {
    let hex = text
        .strip_prefix("0x")
        .or_else(|| text.strip_prefix("0X"))?;
    u32::from_str_radix(hex, 16).ok()
}

fn volume(channels: &HashMap<String, Volume>) -> Result<u8> {
    let mut total = 0_u32;
    let mut count = 0_u32;
    for channel in channels.values() {
        let percent = channel
            .value_percent
            .trim_end_matches('%')
            .parse::<u32>()
            .context(t("pactl çıktısı okunamadı", "unreadable pactl output"))?;
        total += percent;
        count += 1;
    }
    if count == 0 {
        bail!(
            "{}",
            t("pactl çıktısı okunamadı", "unreadable pactl output")
        );
    }
    // Tek kanal kayıtta ortalama kendi değerini verir; stereo kanallar genelde eşittir.
    Ok((total / count).min(100) as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NARI_SINK: &str = r#"[{"name":"alsa_output.pci.analog-stereo","mute":false,"volume":{"front-left":{"value_percent":"70%"}},"properties":{"device.class":"sound","device.vendor.id":"0x1022","device.product.id":"0x15e3"}},
        {"name":"alsa_output.usb-Razer_Razer_Nari_Essential-00.iec958-stereo","mute":false,"volume":{"front-left":{"value_percent":"52%"},"front-right":{"value_percent":"52%"}},"properties":{"device.class":"sound","device.vendor.id":"0x1532","device.product.id":"0x051e"}}]"#;

    const NARI_MONITOR: &str = r#"{"name":"alsa_output.usb-Razer_Razer_Nari_Essential-00.iec958-stereo.monitor","mute":false,"volume":{"front-left":{"value_percent":"100%"}},"properties":{"device.class":"monitor","device.vendor.id":"0x1532","device.product.id":"0x051e"}}"#;
    const NARI_INPUT: &str = r#"{"name":"alsa_input.usb-Razer_Razer_Nari_Essential-00.mono-fallback","mute":true,"volume":{"mono":{"value_percent":"65%"}},"properties":{"device.class":"sound","device.vendor.id":"0x1532","device.product.id":"0x051e"}}"#;
    const SEIREN_INPUT: &str = r#"{"name":"alsa_input.usb-Razer_Inc._Razer_Seiren_V3_Mini-00.mono-fallback","mute":false,"volume":{"mono":{"value_percent":"100%"}},"properties":{"device.class":"sound","device.vendor.id":"0x1532","device.product.id":"0x056a","device.product.name":"Razer Seiren V3 Mini","device.description":"Razer Seiren V3 Mini"}}"#;

    fn sources_of(entries: &[&str]) -> String {
        format!("[{}]", entries.join(","))
    }

    #[test]
    fn finds_seiren_alone() {
        let sources = sources_of(&[SEIREN_INPUT]);
        let parsed = parse("[]", &sources).unwrap();
        assert_eq!(parsed.headset, None);
        assert_eq!(
            parsed.microphone,
            Some(Microphone {
                name: "Razer Seiren V3 Mini".into(),
                control: Control {
                    muted: false,
                    volume: 100,
                },
                product: Some(0x056A),
            })
        );
        let found = find(&sources, Channel::Seiren).unwrap().unwrap();
        assert_eq!(
            found.name,
            "alsa_input.usb-Razer_Inc._Razer_Seiren_V3_Mini-00.mono-fallback"
        );
    }

    #[test]
    fn microphone_product_id_is_parsed() {
        let sources = sources_of(&[SEIREN_INPUT]);
        let parsed = parse("[]", &sources).unwrap();
        assert_eq!(parsed.microphone.unwrap().product, Some(0x056A));
        let without_id = SEIREN_INPUT.replace(",\"device.product.id\":\"0x056a\"", "");
        let sources = sources_of(&[&without_id]);
        assert_eq!(
            parse("[]", &sources).unwrap().microphone.unwrap().product,
            None
        );
    }

    #[test]
    fn finds_nari_alone() {
        let sources = sources_of(&[NARI_MONITOR, NARI_INPUT]);
        let parsed = parse(NARI_SINK, &sources).unwrap();
        assert_eq!(parsed.microphone, None);
        assert_eq!(
            parsed.headset,
            Some(HeadsetAudio {
                microphone: Control {
                    muted: true,
                    volume: 65,
                },
                sound: Control {
                    muted: false,
                    volume: 52,
                },
            })
        );
        let found = find(NARI_SINK, Channel::Sound).unwrap().unwrap();
        assert_eq!(
            found.name,
            "alsa_output.usb-Razer_Razer_Nari_Essential-00.iec958-stereo"
        );
    }

    #[test]
    fn finds_both_with_their_own_values() {
        let sources = sources_of(&[NARI_MONITOR, NARI_INPUT, SEIREN_INPUT]);
        let parsed = parse(NARI_SINK, &sources).unwrap();
        assert_eq!(
            parsed.headset,
            Some(HeadsetAudio {
                microphone: Control {
                    muted: true,
                    volume: 65,
                },
                sound: Control {
                    muted: false,
                    volume: 52,
                },
            })
        );
        assert_eq!(
            parsed.microphone,
            Some(Microphone {
                name: "Razer Seiren V3 Mini".into(),
                control: Control {
                    muted: false,
                    volume: 100,
                },
                product: Some(0x056A),
            })
        );
        let nari = find(&sources, Channel::Microphone).unwrap().unwrap();
        assert_eq!(
            nari.name,
            "alsa_input.usb-Razer_Razer_Nari_Essential-00.mono-fallback"
        );
        let seiren = find(&sources, Channel::Seiren).unwrap().unwrap();
        assert_eq!(
            seiren.name,
            "alsa_input.usb-Razer_Inc._Razer_Seiren_V3_Mini-00.mono-fallback"
        );
    }

    #[test]
    fn seiren_monitor_and_sink_are_ignored() {
        let monitor = SEIREN_INPUT.replace("device.class\":\"sound", "device.class\":\"monitor");
        let sources = sources_of(&[&monitor]);
        assert_eq!(parse("[]", &sources).unwrap(), Audio::default());
        let seiren_sink = format!("[{SEIREN_INPUT}]");
        assert_eq!(parse(&seiren_sink, "[]").unwrap(), Audio::default());
        let other_vendor = SEIREN_INPUT.replace("0x1532", "0x1234");
        let sources = sources_of(&[&other_vendor]);
        assert_eq!(parse("[]", &sources).unwrap(), Audio::default());
    }

    #[test]
    fn seiren_is_matched_by_product_name_ignoring_case() {
        // Ad Seiren demese bile ürün adı eşleşir; her Seiren modelini kapsar.
        let other_model = SEIREN_INPUT
            .replace("Razer_Seiren_V3_Mini", "Razer_Some_Mic")
            .replace("Razer Seiren V3 Mini", "RAZER SEIREN v4");
        let sources = sources_of(&[&other_model]);
        let parsed = parse("[]", &sources).unwrap();
        assert!(parsed.microphone.is_some());
    }

    #[test]
    fn display_name_falls_back_to_product_then_default() {
        let without_description =
            SEIREN_INPUT.replace(",\"device.description\":\"Razer Seiren V3 Mini\"", "");
        let sources = sources_of(&[&without_description]);
        assert_eq!(
            parse("[]", &sources).unwrap().microphone.unwrap().name,
            "Razer Seiren V3 Mini"
        );
        let without_names =
            without_description.replace(",\"device.product.name\":\"Razer Seiren V3 Mini\"", "");
        let sources = sources_of(&[&without_names]);
        assert_eq!(
            parse("[]", &sources).unwrap().microphone.unwrap().name,
            "Razer Seiren"
        );
    }

    #[test]
    fn no_device_is_empty_audio() {
        let sources = sources_of(&[NARI_MONITOR, NARI_INPUT]);
        assert_eq!(parse("[]", &sources).unwrap(), Audio::default());
        assert_eq!(parse(NARI_SINK, "[]").unwrap(), Audio::default());
        assert_eq!(parse("[]", "[]").unwrap(), Audio::default());
        let monitor_only =
            sources_of(
                &[&NARI_INPUT.replace("device.class\":\"sound", "device.class\":\"monitor")],
            );
        assert_eq!(parse(NARI_SINK, &monitor_only).unwrap(), Audio::default());
    }

    #[test]
    fn broken_json_is_an_error_not_a_panic() {
        let sources = sources_of(&[NARI_INPUT, SEIREN_INPUT]);
        assert!(parse("{", &sources).is_err());
        assert!(parse(NARI_SINK, "not json").is_err());
        let bad_nari_volume = NARI_SINK.replace("52%", "çok");
        assert!(parse(&bad_nari_volume, &sources).is_err());
        let bad_seiren_volume = sources_of(&[&SEIREN_INPUT.replace("100%", "çok")]);
        assert!(parse("[]", &bad_seiren_volume).is_err());
    }

    #[test]
    fn volume_is_clamped_to_one_hundred() {
        let loud = NARI_SINK.replace("52%", "150%");
        let sources = sources_of(&[NARI_INPUT]);
        assert_eq!(
            parse(&loud, &sources)
                .unwrap()
                .headset
                .unwrap()
                .sound
                .volume,
            100
        );
        let loud_seiren = sources_of(&[&SEIREN_INPUT.replace("100%", "150%")]);
        assert_eq!(
            parse("[]", &loud_seiren)
                .unwrap()
                .microphone
                .unwrap()
                .control
                .volume,
            100
        );
    }
}
