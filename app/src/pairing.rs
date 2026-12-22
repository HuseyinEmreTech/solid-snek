//! Razer Nari kulaklıklarını USB alıcısıyla eşleştirir.
//!
//! Eşleştirme komutu razer-nari-pairing projesinden alındı (MIT, juanjodarko).
//! O araç HID arayüz numarasını sabit tutar; Nari Essential alıcısında numara farklı
//! olduğu için burada doğru arayüz rapor tanımından bulunur.

use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::Duration;

use anyhow::{Context, Result, bail, ensure};

use crate::daemon::Battery;
use crate::lang::t;

pub(crate) const RAZER_VENDOR: u32 = 0x1532;
pub(crate) const DONGLES: [u32; 3] = [0x051A, 0x051C, 0x051E];
const HEADSETS: [u32; 3] = [0x051B, 0x051D, 0x051F];
const REPORT_ID: u8 = 0xFF;
const PAIR_COMMAND: [u8; 4] = [REPORT_ID, 0x19, 0x00, 0x40];
const BATTERY_REQUEST: [u8; 9] = [REPORT_ID, 0x0A, 0x00, 0xFD, 0x04, 0x12, 0xF1, 0x02, 0x05];
const BATTERY_HEADER: [u8; 9] = [REPORT_ID, 0x0F, 0x05, 0xFE, 0x12, 0x04, 0x1F, 0x08, 0x05];
const STALE_REPLY: [u8; 3] = [REPORT_ID, 0x01, 0x00];
const BATTERY_READS: usize = 5;
const SET_FEATURE: u8 = 0x06;
const GET_FEATURE: u8 = 0x07;
/// Tercihlerde kulaklığı tanıtan kimlik; cihazın seri numarası yok.
pub const HEADSET_ID: &str = "nari";

#[derive(Debug, Clone, PartialEq)]
pub struct Headset {
    pub name: String,
    /// None: kulaklık kapalı.
    pub battery: Option<Battery>,
    /// USB ürün kimliği; okunamadıysa `None`.
    pub product: Option<u32>,
}

struct HidNode {
    path: PathBuf,
    /// Rapor numarası dahil bayt sayısı.
    report_len: usize,
    name: Option<String>,
    product: u32,
}

/// Alıcı takılı, kulaklık da USB kablosuyla bağlı ve açık olmalı. Yaklaşık 6 saniye sürer.
pub fn pair_nari() -> Result<()> {
    let sysfs = Path::new("/sys/class/hidraw");
    let dongle = find_node(sysfs, &DONGLES)?.context(t(
        "Nari USB alıcısı bulunamadı",
        "Nari USB receiver not found",
    ))?;
    let headset = find_node(sysfs, &HEADSETS)?.context(t(
        "Nari kulaklık USB'de görünmüyor: kulaklığı şarj kablosuyla bilgisayara bağla ve aç",
        "Nari headset not found on USB: connect it with its charging cable and turn it on",
    ))?;
    // İkisi de açılabilmeden komut gönderilmez; yoksa yalnızca biri eşleştirme moduna girer.
    let dongle_file = open(&dongle)?;
    let headset_file = open(&headset)?;

    send_pair_command(&dongle_file, dongle.report_len).context(t(
        "alıcı komutu kabul etmedi",
        "the receiver rejected the command",
    ))?;
    sleep(Duration::from_secs(1));
    send_pair_command(&headset_file, headset.report_len).context(t(
        "kulaklık komutu kabul etmedi",
        "the headset rejected the command",
    ))?;
    sleep(Duration::from_secs(5));
    Ok(())
}

/// None: alıcı takılı değil. Hata: durum okunamadı, bilinmeyen bir kulaklık sayılır.
pub fn headset_status() -> Option<Headset> {
    match headset() {
        Ok(headset) => headset,
        Err(_) => Some(Headset {
            name: "Razer Nari".into(),
            battery: Some(Battery {
                percent: None,
                charging: false,
            }),
            // Okuma yarım kaldıysa hangi model olduğunu düğümden yine oku.
            product: find_node(Path::new("/sys/class/hidraw"), &DONGLES)
                .ok()
                .flatten()
                .map(|node| node.product),
        }),
    }
}

/// None: alıcı takılı değil.
pub fn headset() -> Result<Option<Headset>> {
    let sysfs = Path::new("/sys/class/hidraw");
    let Some(node) = find_node(sysfs, &DONGLES)? else {
        return Ok(None);
    };
    let name = node.name.clone().unwrap_or_else(|| "Razer Nari".to_owned());
    let file = open(&node)?;
    let mut report = padded_report(&BATTERY_REQUEST, node.report_len)?;
    set_feature(&file, &mut report)?;
    sleep(Duration::from_millis(100));

    let mut battery = None;
    for attempt in 0..BATTERY_READS {
        let mut answer = vec![0; node.report_len];
        answer[0] = REPORT_ID;
        get_feature(&file, &mut answer)?;
        if let Some(parsed) = parse_battery(&answer) {
            battery = Some(parsed);
            break;
        }
        // Taze cevap gelmedi; alıcı eski ölçümü veriyorsa bir süre daha bekle.
        if attempt + 1 < BATTERY_READS && answer.starts_with(&STALE_REPLY) {
            sleep(Duration::from_millis(100));
        } else if !answer.starts_with(&STALE_REPLY) {
            break;
        }
    }
    Ok(Some(Headset {
        name,
        battery,
        product: Some(node.product),
    }))
}

fn parse_battery(report: &[u8]) -> Option<Battery> {
    if report.len() < 15 || report[..BATTERY_HEADER.len()] != BATTERY_HEADER {
        return None;
    }
    let state = report[9];
    let charging = matches!(state, 4 | 5 | 6 | 9);
    let percent = (report[14] <= 100).then(|| f64::from(report[14]));
    Some(Battery { percent, charging })
}

fn find_node(sysfs: &Path, products: &[u32]) -> Result<Option<HidNode>> {
    let entries = fs::read_dir(sysfs).with_context(|| format!("{} okunamadı", sysfs.display()))?;
    for entry in entries {
        let entry = entry?;
        let device = entry.path().join("device");
        // Tarama sırasında çıkarılan cihaz diğerlerini aramayı durdurmasın.
        let (Ok(uevent), Ok(descriptor)) = (
            fs::read_to_string(device.join("uevent")),
            fs::read(device.join("report_descriptor")),
        ) else {
            continue;
        };
        let Some((vendor, product)) = parse_hid_id(&uevent) else {
            continue;
        };
        if vendor != RAZER_VENDOR || !products.contains(&product) {
            continue;
        }
        if let Some(report_len) = feature_report_len(&descriptor, REPORT_ID) {
            return Ok(Some(HidNode {
                path: Path::new("/dev").join(entry.file_name()),
                report_len,
                name: parse_hid_name(&uevent),
                product,
            }));
        }
    }
    Ok(None)
}

/// `HID_ID=0003:00001532:0000051E` satırından üretici ve ürün numarasını okur.
fn parse_hid_id(uevent: &str) -> Option<(u32, u32)> {
    let id = uevent
        .lines()
        .find_map(|line| line.strip_prefix("HID_ID="))?;
    let mut parts = id.split(':').skip(1);
    let vendor = u32::from_str_radix(parts.next()?, 16).ok()?;
    let product = u32::from_str_radix(parts.next()?, 16).ok()?;
    Some((vendor, product))
}

fn parse_hid_name(uevent: &str) -> Option<String> {
    uevent
        .lines()
        .find_map(|line| line.strip_prefix("HID_NAME="))
        .filter(|name| !name.is_empty())
        // Nari alıcısı üreticiyi iki kez yazar: "Razer Razer Nari Essential".
        .map(|name| name.replacen("Razer Razer ", "Razer ", 1))
}

/// Verilen numaralı özellik raporunun boyunu bulur; rapor yoksa `None`.
fn feature_report_len(descriptor: &[u8], wanted_id: u8) -> Option<usize> {
    const REPORT_SIZE: u8 = 0x74;
    const REPORT_ID_TAG: u8 = 0x84;
    const REPORT_COUNT: u8 = 0x94;
    const FEATURE: u8 = 0xB0;

    let (mut id, mut size, mut count, mut bits) = (0, 0, 0, 0_usize);
    let mut rest = descriptor;
    while let Some((&prefix, tail)) = rest.split_first() {
        let len = match prefix & 0b11 {
            3 => 4,
            other => usize::from(other),
        };
        let (data, next) = tail.split_at_checked(len)?;
        let value = data
            .iter()
            .rev()
            .fold(0_usize, |value, byte| (value << 8) | usize::from(*byte));
        match prefix & 0b1111_1100 {
            REPORT_SIZE => size = value,
            REPORT_ID_TAG => id = value,
            REPORT_COUNT => count = value,
            FEATURE if id == usize::from(wanted_id) => {
                bits = bits.checked_add(size.checked_mul(count)?)?;
            }
            _ => {}
        }
        rest = next;
    }
    (bits > 0).then(|| bits.div_ceil(8) + 1)
}

fn open(node: &HidNode) -> Result<File> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .open(&node.path)
        .map_err(|error| {
            let denied = error.kind() == io::ErrorKind::PermissionDenied;
            let error = anyhow::Error::new(error);
            if denied {
                error.context(format!(
                    "{}: {}",
                    node.path.display(),
                    t(
                        "izin yok, install_files/udev/71-solid-snek.rules kurulmalı",
                        "no permission, install install_files/udev/71-solid-snek.rules",
                    )
                ))
            } else {
                error.context(node.path.display().to_string())
            }
        })
}

fn padded_report(command: &[u8], report_len: usize) -> Result<Vec<u8>> {
    // Çekirdek özellik raporlarını 16 KiB ile sınırlar.
    ensure!(
        (command.len()..=16 * 1024).contains(&report_len),
        "beklenmeyen rapor boyu: {report_len}"
    );
    let mut report = vec![0; report_len];
    report[..command.len()].copy_from_slice(command);
    Ok(report)
}

fn pair_report(report_len: usize) -> Result<Vec<u8>> {
    padded_report(&PAIR_COMMAND, report_len)
}

fn send_pair_command(file: &File, report_len: usize) -> Result<()> {
    let mut report = pair_report(report_len)?;
    set_feature(file, &mut report)
}

fn set_feature(file: &File, report: &mut [u8]) -> Result<()> {
    let request = feature_request(report.len(), SET_FEATURE);
    // SAFETY: `report` çağrı boyunca yaşar ve `request` içindeki boy onun gerçek boyudur;
    // HIDIOCSFEATURE yalnızca bu kadar bayt okur ya da yazar.
    let written = unsafe { libc::ioctl(file.as_raw_fd(), request, report.as_mut_ptr()) };
    if written < 0 {
        bail!(io::Error::last_os_error());
    }
    Ok(())
}

fn get_feature(file: &File, report: &mut [u8]) -> Result<()> {
    let request = feature_request(report.len(), GET_FEATURE);
    // SAFETY: `report` çağrı boyunca yaşar ve `request` içindeki boy onun gerçek boyudur;
    // HIDIOCGFEATURE yalnızca bu kadar bayt yazar.
    let read = unsafe { libc::ioctl(file.as_raw_fd(), request, report.as_mut_ptr()) };
    if read < 0 {
        bail!(io::Error::last_os_error());
    }
    Ok(())
}

/// `linux/hidraw.h` içindeki `HIDIOCSFEATURE(len)` ya da `HIDIOCGFEATURE(len)`.
fn feature_request(len: usize, code: u8) -> libc::Ioctl {
    libc::_IOWR::<[u8; 0]>(u32::from(b'H'), u32::from(code)) | ((len as libc::Ioctl) << 16)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Nari Essential alıcısının (1532:051E) gerçek tanımından son iki koleksiyon.
    const ESSENTIAL_TAIL: &str = "0600ff090ca10275089501850285ff0501093b9501b102093aa102050a1901293e953eb102c0c0\
         0600ff090ca10285e20501093b95018102093aa102050a1901293e953e8102c0c0";

    fn bytes(hex: &str) -> Vec<u8> {
        let digits: String = hex.split_whitespace().collect();
        (0..digits.len())
            .step_by(2)
            .map(|index| u8::from_str_radix(&digits[index..index + 2], 16).unwrap())
            .collect()
    }

    #[test]
    fn feature_report_len_sums_all_fields_and_the_report_id() {
        assert_eq!(feature_report_len(&bytes(ESSENTIAL_TAIL), 0xFF), Some(64));
    }

    #[test]
    fn feature_report_len_ignores_input_only_reports_and_truncated_data() {
        assert_eq!(feature_report_len(&bytes(ESSENTIAL_TAIL), 0xE2), None);
        assert_eq!(feature_report_len(&[0x85], 0xFF), None);
    }

    #[test]
    fn hid_id_is_read_from_uevent() {
        let uevent = "DRIVER=hid-generic\nHID_ID=0003:00001532:0000051E\nHID_NAME=Razer\n";
        assert_eq!(parse_hid_id(uevent), Some((0x1532, 0x051E)));
        assert_eq!(parse_hid_id("HID_NAME=Razer\n"), None);
    }

    #[test]
    fn pair_report_is_padded_to_the_full_report_length() {
        let report = pair_report(64).unwrap();
        assert_eq!(report.len(), 64);
        assert_eq!(report[..5], [0xFF, 0x19, 0x00, 0x40, 0x00]);
        assert!(pair_report(2).is_err());
    }

    #[test]
    fn feature_request_matches_the_kernel_macros() {
        assert_eq!(feature_request(64, SET_FEATURE), 0xC040_4806);
        assert_eq!(feature_request(64, GET_FEATURE), 0xC040_4807);
    }

    #[test]
    fn battery_parses_fresh_answers_and_rejects_stale_or_short_ones() {
        let fresh = bytes("ff 0f 05 fe 12 04 1f 08 05 03 00 00 0e a0 32");
        assert_eq!(
            parse_battery(&fresh),
            Some(Battery {
                percent: Some(50.0),
                charging: false,
            })
        );
        let mut charging = fresh.clone();
        charging[9] = 5;
        assert!(parse_battery(&charging).unwrap().charging);
        let mut too_high = fresh;
        too_high[14] = 101;
        assert_eq!(parse_battery(&too_high).unwrap().percent, None);

        let mut stale = vec![0xFF, 0x01, 0x00];
        stale.resize(64, 0);
        assert_eq!(parse_battery(&stale), None);
        assert_eq!(parse_battery(&[0xFF, 0x0F, 0x05]), None);
    }

    #[test]
    fn find_node_reads_the_nari_product_id() {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let root = std::env::temp_dir().join(format!(
            "solid-snek-pairing-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let device = root.join("hidraw7/device");
        fs::create_dir_all(&device).unwrap();
        fs::write(
            device.join("uevent"),
            "HID_ID=0003:00001532:0000051E\nHID_NAME=Razer Razer Nari Essential\n",
        )
        .unwrap();
        fs::write(device.join("report_descriptor"), bytes(ESSENTIAL_TAIL)).unwrap();
        let node = find_node(&root, &DONGLES).unwrap().unwrap();
        assert_eq!(node.product, 0x051E);
        assert_eq!(node.name.as_deref(), Some("Razer Nari Essential"));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn hid_name_is_read_from_uevent() {
        assert_eq!(
            parse_hid_name("HID_ID=1\nHID_NAME=Razer Razer Nari Essential\n"),
            Some("Razer Nari Essential".to_owned())
        );
        assert_eq!(parse_hid_name("HID_NAME=\n"), None);
        assert_eq!(parse_hid_name("HID_ID=1\n"), None);
    }
}
