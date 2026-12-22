//! Klavyenin çizimi, tuşların ışık adresleri ve tuş tuş renklerin saklanması.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

use crate::daemon::Rgb;
use crate::lang::t;
use crate::preview::hue;

/// Tuşu olmayan boşluk.
const GAP: u8 = u8::MAX;
/// Klavyenin altındaki ışık şeridi bu satırdan başlar.
pub const FIRST_UNDERGLOW_ROW: usize = 6;

/// Etiket, genişlik (1 = normal tuş) ve ışık sütunu.
type Cell = (&'static str, f32, u8);

pub struct Key {
    pub label: &'static str,
    pub row: usize,
    pub column: usize,
    /// Tuş birimi cinsinden sol üst köşe ve boyut.
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

pub struct Keyboard {
    pub keys: Vec<Key>,
    pub width: f32,
    pub height: f32,
}

// Sütunlar BlackWidow V4 üzerinde kamerayla doğrulandı: daemon'daki KEY_MAPPING'in bir fazlası.
const FUNCTION_ROW: &[Cell] = &[
    ("Esc", 1.0, 2),
    ("", 1.0, GAP),
    ("F1", 1.0, 4),
    ("F2", 1.0, 5),
    ("F3", 1.0, 6),
    ("F4", 1.0, 7),
    ("", 0.5, GAP),
    ("F5", 1.0, 8),
    ("F6", 1.0, 9),
    ("F7", 1.0, 10),
    ("F8", 1.0, 11),
    ("", 0.5, GAP),
    ("F9", 1.0, 12),
    ("F10", 1.0, 13),
    ("F11", 1.0, 14),
    ("F12", 1.0, 15),
];

/// Ana bölümün 1-5. satırları.
type Block = [&'static [Cell]; 5];

const TURKISH: Block = [
    &[
        ("\"", 1.0, 2),
        ("1", 1.0, 3),
        ("2", 1.0, 4),
        ("3", 1.0, 5),
        ("4", 1.0, 6),
        ("5", 1.0, 7),
        ("6", 1.0, 8),
        ("7", 1.0, 9),
        ("8", 1.0, 10),
        ("9", 1.0, 11),
        ("0", 1.0, 12),
        ("*", 1.0, 13),
        ("-", 1.0, 14),
        ("←", 2.0, 15),
    ],
    &[
        ("Tab", 1.5, 2),
        ("Q", 1.0, 3),
        ("W", 1.0, 4),
        ("E", 1.0, 5),
        ("R", 1.0, 6),
        ("T", 1.0, 7),
        ("Y", 1.0, 8),
        ("U", 1.0, 9),
        ("I", 1.0, 10),
        ("O", 1.0, 11),
        ("P", 1.0, 12),
        ("Ğ", 1.0, 13),
        ("Ü", 1.0, 14),
    ],
    &[
        ("Caps", 1.75, 2),
        ("A", 1.0, 3),
        ("S", 1.0, 4),
        ("D", 1.0, 5),
        ("F", 1.0, 6),
        ("G", 1.0, 7),
        ("H", 1.0, 8),
        ("J", 1.0, 9),
        ("K", 1.0, 10),
        ("L", 1.0, 11),
        ("Ş", 1.0, 12),
        ("İ", 1.0, 13),
        (",", 1.0, 14),
        ("Enter", 1.25, 15),
    ],
    &[
        ("Shift", 1.25, 2),
        ("<", 1.0, 3),
        ("Z", 1.0, 4),
        ("X", 1.0, 5),
        ("C", 1.0, 6),
        ("V", 1.0, 7),
        ("B", 1.0, 8),
        ("N", 1.0, 9),
        ("M", 1.0, 10),
        ("Ö", 1.0, 11),
        ("Ç", 1.0, 12),
        (".", 1.0, 13),
        ("Shift", 2.75, 15),
    ],
    BOTTOM_ROW,
];

const US: Block = [
    &[
        ("`", 1.0, 2),
        ("1", 1.0, 3),
        ("2", 1.0, 4),
        ("3", 1.0, 5),
        ("4", 1.0, 6),
        ("5", 1.0, 7),
        ("6", 1.0, 8),
        ("7", 1.0, 9),
        ("8", 1.0, 10),
        ("9", 1.0, 11),
        ("0", 1.0, 12),
        ("-", 1.0, 13),
        ("=", 1.0, 14),
        ("←", 2.0, 15),
    ],
    &[
        ("Tab", 1.5, 2),
        ("Q", 1.0, 3),
        ("W", 1.0, 4),
        ("E", 1.0, 5),
        ("R", 1.0, 6),
        ("T", 1.0, 7),
        ("Y", 1.0, 8),
        ("U", 1.0, 9),
        ("I", 1.0, 10),
        ("O", 1.0, 11),
        ("P", 1.0, 12),
        ("[", 1.0, 13),
        ("]", 1.0, 14),
        ("\\", 1.5, 15),
    ],
    &[
        ("Caps", 1.75, 2),
        ("A", 1.0, 3),
        ("S", 1.0, 4),
        ("D", 1.0, 5),
        ("F", 1.0, 6),
        ("G", 1.0, 7),
        ("H", 1.0, 8),
        ("J", 1.0, 9),
        ("K", 1.0, 10),
        ("L", 1.0, 11),
        (";", 1.0, 12),
        ("'", 1.0, 13),
        ("Enter", 2.25, 15),
    ],
    &[
        ("Shift", 2.25, 2),
        ("Z", 1.0, 4),
        ("X", 1.0, 5),
        ("C", 1.0, 6),
        ("V", 1.0, 7),
        ("B", 1.0, 8),
        ("N", 1.0, 9),
        ("M", 1.0, 10),
        (",", 1.0, 11),
        (".", 1.0, 12),
        ("/", 1.0, 13),
        ("Shift", 2.75, 15),
    ],
    BOTTOM_ROW,
];

const BOTTOM_ROW: &[Cell] = &[
    ("Ctrl", 1.25, 2),
    ("Win", 1.25, 3),
    ("Alt", 1.25, 4),
    ("", 6.25, 8),
    ("Alt", 1.25, 12),
    ("Fn", 1.25, 13),
    ("Menu", 1.25, 14),
    ("Ctrl", 1.25, 15),
];

const NAVIGATION: [&[Cell]; 6] = [
    &[("Prt", 1.0, 16), ("Scr", 1.0, 17), ("Pau", 1.0, 18)],
    &[("Ins", 1.0, 16), ("Hm", 1.0, 17), ("PgU", 1.0, 18)],
    &[("Del", 1.0, 16), ("End", 1.0, 17), ("PgD", 1.0, 18)],
    &[],
    &[("", 1.0, GAP), ("↑", 1.0, 17)],
    &[("←", 1.0, 16), ("↓", 1.0, 17), ("→", 1.0, 18)],
];

const NUMPAD: [&[Cell]; 6] = [
    &[],
    &[
        ("Num", 1.0, 19),
        ("/", 1.0, 20),
        ("*", 1.0, 21),
        ("-", 1.0, 22),
    ],
    &[
        ("7", 1.0, 19),
        ("8", 1.0, 20),
        ("9", 1.0, 21),
        ("+", 1.0, 22),
    ],
    &[("4", 1.0, 19), ("5", 1.0, 20), ("6", 1.0, 21)],
    &[
        ("1", 1.0, 19),
        ("2", 1.0, 20),
        ("3", 1.0, 21),
        ("Ent", 1.0, 22),
    ],
    &[("0", 2.0, 20), (".", 1.0, 21)],
];

const MACRO_KEYS: [&str; 6] = ["M6", "M5", "M4", "M3", "M2", "M1"];
const BLOCK_WIDTH: f32 = 15.0;
const BLOCK_GAP: f32 = 0.25;

impl Keyboard {
    /// `macros` en solda M tuşları olan klavyeler içindir.
    pub fn new(layout: Option<&str>, macros: bool) -> Self {
        let turkish = layout.is_some_and(|layout| layout.starts_with("tr"));
        let block = if turkish { TURKISH } else { US };
        let mut keys = Vec::with_capacity(112);
        let left = if macros { 1.0 + BLOCK_GAP } else { 0.0 };
        for row in 0..6 {
            // F satırı gerçek klavyede olduğu gibi biraz ayrık durur.
            let y = if row == 0 { 0.0 } else { row as f32 + 0.3 };
            if macros {
                push(&mut keys, &[(MACRO_KEYS[row], 1.0, 1)], row, 0.0, y);
            }
            let main = match row {
                0 => FUNCTION_ROW,
                _ => block[row - 1],
            };
            push(&mut keys, main, row, left, y);
            let navigation = left + BLOCK_WIDTH + BLOCK_GAP;
            push(&mut keys, NAVIGATION[row], row, navigation, y);
            let numpad = navigation + 3.0 + BLOCK_GAP;
            push(&mut keys, NUMPAD[row], row, numpad, y);
        }
        for key in &mut keys {
            // Sayısal bölümdeki + ve Enter iki satır boyundadır; Türkçe Enter yukarı uzanır.
            match (key.label, key.row) {
                ("+", 2) | ("Ent", 4) => key.height = 2.0,
                ("Enter", 3) if turkish => {
                    key.y -= 1.0;
                    key.height = 2.0;
                }
                _ => {}
            }
        }
        Self {
            keys,
            width: left + BLOCK_WIDTH + 3.0 + 4.0 + BLOCK_GAP * 2.0,
            height: 6.3,
        }
    }
}

fn push(keys: &mut Vec<Key>, cells: &[Cell], row: usize, mut x: f32, y: f32) {
    for &(label, width, column) in cells {
        if column != GAP {
            keys.push(Key {
                label,
                row,
                column: usize::from(column),
                x,
                y,
                width,
                height: 1.0,
            });
        }
        x += width;
    }
}

/// Bir klavyenin bütün ışıkları, satır satır.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyColors {
    /// Klavye şu an bu renkleri mi gösteriyor. Daemon bunu bildirmediği için burada tutulur.
    pub active: bool,
    pub rows: Vec<Vec<Rgb>>,
}

impl KeyColors {
    #[cfg(test)]
    fn filled((rows, columns): (usize, usize), color: Rgb) -> Self {
        Self {
            active: false,
            rows: vec![vec![color; columns]; rows],
        }
    }

    /// Başlangıç renkleri: soldan sağa gökkuşağı.
    pub fn rainbow((rows, columns): (usize, usize)) -> Self {
        let row: Vec<Rgb> = (0..columns)
            .map(|column| hue(column as f32 / columns as f32))
            .collect();
        Self {
            active: false,
            rows: vec![row; rows],
        }
    }

    pub fn fill(&mut self, color: Rgb) {
        for cell in self.rows.iter_mut().flatten() {
            *cell = color;
        }
    }

    pub fn at(&self, row: usize, column: usize) -> Rgb {
        self.rows
            .get(row)
            .and_then(|cells| cells.get(column))
            .copied()
            .unwrap_or(Rgb([0; 3]))
    }

    pub fn set(&mut self, row: usize, column: usize, color: Rgb) {
        if let Some(cell) = self.rows.get_mut(row).and_then(|row| row.get_mut(column)) {
            *cell = color;
        }
    }

    pub fn set_underglow(&mut self, color: Rgb) {
        for row in self.rows.iter_mut().skip(FIRST_UNDERGLOW_ROW) {
            row.fill(color);
        }
    }

    fn fits(&self, (rows, columns): (usize, usize)) -> bool {
        self.rows.len() == rows && self.rows.iter().all(|row| row.len() == columns)
    }
}

/// Seri numarasına göre saklanan renkler. Daemon tuş renklerini unuttuğu için gereklidir.
pub struct Store {
    path: PathBuf,
    keyboards: BTreeMap<String, KeyColors>,
}

impl Store {
    pub fn open() -> Result<Self> {
        Self::load(config_dir()?.join("keys.toml"))
    }

    fn load(path: PathBuf) -> Result<Self> {
        let keyboards = match fs::read_to_string(&path) {
            Ok(text) => match toml::from_str(&text) {
                Ok(keyboards) => keyboards,
                // Bozuk dosya her komutu hataya düşürmesin; elle kurtarılabilsin diye saklanır.
                Err(_) => {
                    fs::rename(&path, path.with_extension("toml.broken"))
                        .with_context(|| show(&path))?;
                    BTreeMap::new()
                }
            },
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => BTreeMap::new(),
            Err(error) => return Err(error).with_context(|| show(&path)),
        };
        Ok(Self { path, keyboards })
    }

    /// Boyutu bu cihaza uymayan kayıt yok sayılır.
    pub fn get(&self, serial: &str, size: (usize, usize)) -> Option<&KeyColors> {
        self.keyboards.get(serial).filter(|keys| keys.fits(size))
    }

    pub fn put(&mut self, serial: &str, keys: KeyColors) -> Result<()> {
        ensure!(!keys.rows.is_empty(), "renk yok");
        self.keyboards.insert(serial.to_owned(), keys);
        self.save()
    }

    /// Efekt seçilince tuş renkleri ekrandan kalkar ama silinmez.
    pub fn deactivate(&mut self, serials: &[String]) -> Result<()> {
        let mut changed = false;
        for (name, keys) in &mut self.keyboards {
            if keys.active && serials.contains(name) {
                keys.active = false;
                changed = true;
            }
        }
        if changed { self.save() } else { Ok(()) }
    }

    fn save(&self) -> Result<()> {
        write_file(&self.path, &self.keyboards).with_context(|| {
            t("renkler kaydedilemedi: ", "could not save colors: ").to_owned() + &show(&self.path)
        })
    }
}

/// Yarıda kesilen yazma eski dosyayı bozmasın diye önce yanına yazılır.
pub fn write_file(path: &Path, content: &impl Serialize) -> Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    // Aynı anda açık iki pencere birbirinin geçici dosyasına yazmasın.
    let temporary = path.with_extension(format!("toml.{}", std::process::id()));
    fs::write(&temporary, toml::to_string(content)?)?;
    fs::rename(&temporary, path)?;
    Ok(())
}

pub fn show(path: &Path) -> String {
    path.display().to_string()
}

/// `$XDG_CONFIG_HOME/solid-snek`, yoksa `~/.config/solid-snek`.
pub fn config_dir() -> Result<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
        .context(t("HOME tanımlı değil", "HOME is not set"))?;
    Ok(base.join("solid-snek"))
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    const RED: Rgb = Rgb([255, 0, 0]);

    #[test]
    fn every_key_has_its_own_light() {
        for layout in ["tr_TR", "en_US"] {
            let keyboard = Keyboard::new(Some(layout), true);
            let lights: HashSet<_> = keyboard.keys.iter().map(|k| (k.row, k.column)).collect();
            assert_eq!(lights.len(), keyboard.keys.len(), "{layout}");
            assert!(keyboard.keys.iter().all(|key| key.column < 23));
        }
    }

    #[test]
    fn keys_stay_inside_and_do_not_overlap() {
        for (layout, macros) in [("tr_TR", true), ("en_US", false)] {
            let keyboard = Keyboard::new(Some(layout), macros);
            for (index, a) in keyboard.keys.iter().enumerate() {
                assert!(a.x + a.width <= keyboard.width + 0.01, "{}", a.label);
                assert!(a.y + a.height <= keyboard.height + 0.01, "{}", a.label);
                for b in &keyboard.keys[index + 1..] {
                    let apart = a.x + a.width <= b.x + 0.01
                        || b.x + b.width <= a.x + 0.01
                        || a.y + a.height <= b.y + 0.01
                        || b.y + b.height <= a.y + 0.01;
                    assert!(apart, "{layout}: {} ve {} çakışıyor", a.label, b.label);
                }
            }
        }
    }

    #[test]
    fn store_keeps_colors_and_forgets_only_that_they_are_shown() {
        let dir = std::env::temp_dir().join(format!("solid-snek-test-{}", std::process::id()));
        let path = dir.join("keys.toml");
        let mut keys = KeyColors::filled((8, 23), RED);
        keys.active = true;
        keys.set_underglow(Rgb([0, 0, 255]));

        let mut store = Store::load(path.clone()).unwrap();
        store.put("A1", keys.clone()).unwrap();
        store.put("B2", keys.clone()).unwrap();
        store.deactivate(&["A1".to_owned()]).unwrap();

        let store = Store::load(path).unwrap();
        assert_eq!(store.get("B2", (8, 23)), Some(&keys));
        keys.active = false;
        assert_eq!(store.get("A1", (8, 23)), Some(&keys));
        assert_eq!(store.get("A1", (6, 22)), None);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_damaged_file_is_set_aside_and_colors_can_be_saved_again() {
        let dir = std::env::temp_dir().join(format!("solid-snek-damaged-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("keys.toml");
        fs::write(&path, "[A1\nbozuk").unwrap();

        let mut store = Store::load(path.clone()).unwrap();
        let keys = KeyColors::filled((8, 23), RED);
        store.put("A1", keys.clone()).unwrap();

        let store = Store::load(path).unwrap();
        assert_eq!(store.get("A1", (8, 23)), Some(&keys));
        let kept = fs::read_to_string(dir.join("keys.toml.broken")).unwrap();
        assert_eq!(kept, "[A1\nbozuk");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn underglow_does_not_touch_the_keys() {
        let mut keys = KeyColors::filled((8, 23), RED);
        keys.set_underglow(Rgb([0; 3]));
        assert_eq!(keys.at(5, 22), RED);
        assert_eq!(keys.at(6, 0), Rgb([0; 3]));
    }
}
