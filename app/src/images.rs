//! Razer cihaz resimlerini indirir, kırpar, küçültür ve önbelleğe alır.

use std::fs;
use std::io::{self, Cursor};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use image::imageops::FilterType;
use image::{DynamicImage, ImageFormat, ImageReader, Limits, RgbaImage};

const CACHE_VERSION: u32 = 1;
const MAX_DOWNLOAD: u64 = 8 * 1024 * 1024;
const MAX_INPUT_SIDE: u32 = 4096;
const MAX_DECODE_ALLOC: u64 = 128 * 1024 * 1024;
const MAX_SIDE: u32 = 512;
const TIMEOUT: Duration = Duration::from_secs(15);
const USER_AGENT: &str = "Mozilla/5.0";

const NARI_ULTIMATE: u32 = 0x051A;
const NARI: u32 = 0x051C;
const NARI_ESSENTIAL: u32 = 0x051E;
const SEIREN_V3_MINI: u32 = 0x056A;

static TEMP_INDEX: AtomicU64 = AtomicU64::new(0);

/// Düz (önçarpımsız) RGBA.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

/// `Url`: OpenRazer'ın verdiği adres; `Nari`/`Seiren`: USB ürün kimliği.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Source {
    Url(String),
    Nari(u32),
    Seiren(u32),
}

/// Önce önbellek, sonra ağ. Engelleyicidir: işçi iş parçacığından çağır.
/// `None`: resim yok (çevrimdışı, 403, resim değil...).
pub fn load(source: &Source) -> Option<Picture> {
    let cache = cache_dir();
    load_at(source, cache.as_deref(), |url| match download(url) {
        Ok(bytes) => Some(bytes),
        Err(reason) => {
            eprintln!("resim indirilemedi: {reason}");
            None
        }
    })
}

fn load_at(
    source: &Source,
    cache_root: Option<&Path>,
    download: impl FnOnce(&str) -> Option<Vec<u8>>,
) -> Option<Picture> {
    let Some((url, nari)) = source.resolve() else {
        eprintln!("resim: bilinmeyen cihaz");
        return None;
    };
    if !is_https(url) {
        eprintln!("resim: yalnızca https desteklenir: {url}");
        return None;
    }
    let cached = cache_root.map(|dir| cache_path(dir, url));
    if let Some(path) = &cached
        && let Some(picture) = read_cache(path)
    {
        return Some(picture);
    }
    let bytes = download(url)?;
    let Some(picture) = make_picture(nari, &bytes) else {
        eprintln!("resim çözülemedi: {url}");
        return None;
    };
    if let Some(path) = &cached
        && let Err(err) = write_cache(path, &picture)
    {
        eprintln!("resim önbelleğe yazılamadı: {err}");
    }
    Some(picture)
}

impl Source {
    fn resolve(&self) -> Option<(&str, bool)> {
        match self {
            Self::Url(url) => Some((url, false)),
            Self::Nari(product) => Some((
                match *product {
                    NARI_ULTIMATE => {
                        "https://assets2.razerzone.com/images/nari-family/nari-ult.png"
                    }
                    NARI => "https://assets2.razerzone.com/images/nari-family/nari.png",
                    NARI_ESSENTIAL => {
                        "https://assets2.razerzone.com/images/nari-family/nari-essential.png"
                    }
                    _ => return None,
                },
                true,
            )),
            Self::Seiren(product) => Some((
                match *product {
                    SEIREN_V3_MINI => {
                        "https://medias-p1.phoenix.razer.com/sys-master-phoenix-images-container/h9f/h3d/9743851880478/seiren-v3-mini-black-500x500.png"
                    }
                    _ => return None,
                },
                false,
            )),
        }
    }
}

fn is_https(url: &str) -> bool {
    url.parse::<ureq::http::Uri>().ok().is_some_and(|uri| {
        uri.scheme_str()
            .is_some_and(|scheme| scheme.eq_ignore_ascii_case("https"))
            && uri.host().is_some()
    })
}

fn download(url: &str) -> Result<Vec<u8>, String> {
    if !is_https(url) {
        return Err(format!("https gerekli: {url}"));
    }
    let config = ureq::Agent::config_builder()
        .https_only(true)
        .http_status_as_error(false)
        .timeout_global(Some(TIMEOUT))
        .user_agent(USER_AGENT)
        .build();
    let agent = ureq::Agent::new_with_config(config);
    let mut response = agent
        .get(url)
        .call()
        .map_err(|err| format!("{url}: {err}"))?;
    let status = response.status();
    if !status.is_success() {
        return Err(format!("{url}: HTTP {}", status.as_u16()));
    }
    response
        .body_mut()
        .with_config()
        .limit(MAX_DOWNLOAD)
        .read_to_vec()
        .map_err(|err| format!("{url}: {err}"))
}

fn make_picture(nari: bool, bytes: &[u8]) -> Option<Picture> {
    let image = decode(bytes)?;
    let mut rgba = image.into_rgba8();
    if nari {
        rgba = cut_text_band(rgba);
    }
    let rgba = shrink(trim(rgba)?);
    let (width, height) = (rgba.width() as usize, rgba.height() as usize);
    Some(Picture {
        width,
        height,
        rgba: rgba.into_raw(),
    })
}

fn decode(bytes: &[u8]) -> Option<DynamicImage> {
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_INPUT_SIDE);
    limits.max_image_height = Some(MAX_INPUT_SIDE);
    limits.max_alloc = Some(MAX_DECODE_ALLOC);
    reader.limits(limits);
    reader.decode().ok()
}

/// Başlıktan sonraki ilk tamamen boş satır kümesi başlıkla ürün adı arasındaki banttır.
fn cut_text_band(image: RgbaImage) -> RgbaImage {
    let (width, height) = image.dimensions();
    let mut seen = false;
    for y in 0..height {
        let visible = (0..width).any(|x| image.get_pixel(x, y)[3] != 0);
        if visible {
            seen = true;
        } else if seen {
            return image::imageops::crop_imm(&image, 0, 0, width, y).to_image();
        }
    }
    image
}

fn trim(image: RgbaImage) -> Option<RgbaImage> {
    let (width, height) = image.dimensions();
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (width, height, 0, 0);
    let mut found = false;
    for (x, y, pixel) in image.enumerate_pixels() {
        if pixel[3] != 0 {
            found = true;
            min_x = min_x.min(x);
            min_y = min_y.min(y);
            max_x = max_x.max(x);
            max_y = max_y.max(y);
        }
    }
    if !found {
        return None;
    }
    let bounds = (min_x, min_y, max_x - min_x + 1, max_y - min_y + 1);
    Some(image::imageops::crop_imm(&image, bounds.0, bounds.1, bounds.2, bounds.3).to_image())
}

fn shrink(image: RgbaImage) -> RgbaImage {
    let (width, height) = image.dimensions();
    let longer = width.max(height);
    if longer <= MAX_SIDE {
        return image;
    }
    let scale =
        |side: u32| ((u64::from(side) * u64::from(MAX_SIDE)) / u64::from(longer)).max(1) as u32;
    image::imageops::resize(&image, scale(width), scale(height), FilterType::Lanczos3)
}

fn cache_dir() -> Option<PathBuf> {
    let xdg = std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from);
    let home = std::env::var_os("HOME").map(PathBuf::from);
    cache_root(xdg.as_deref(), home.as_deref())
}

fn cache_root(xdg: Option<&Path>, home: Option<&Path>) -> Option<PathBuf> {
    let base = match xdg {
        Some(dir) if dir.is_absolute() => dir.to_path_buf(),
        _ => {
            let home = home?;
            if !home.is_absolute() {
                return None;
            }
            home.join(".cache")
        }
    };
    Some(base.join("solid-snek").join("pictures"))
}

fn cache_path(dir: &Path, url: &str) -> PathBuf {
    dir.join(format!("{:016x}-v{CACHE_VERSION}.png", fnv1a(url)))
}

fn fnv1a(text: &str) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for byte in text.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

fn read_cache(path: &Path) -> Option<Picture> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(err) => {
            if err.kind() != io::ErrorKind::NotFound {
                eprintln!("resim önbelleği okunamadı: {err}");
            }
            return None;
        }
    };
    let image = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        decode(&bytes)
    } else {
        None
    };
    let picture = image.and_then(|image| {
        let (width, height) = (image.width(), image.height());
        (width > 0 && height > 0 && width <= MAX_SIDE && height <= MAX_SIDE).then(|| {
            let rgba = image.into_rgba8();
            Picture {
                width: width as usize,
                height: height as usize,
                rgba: rgba.into_raw(),
            }
        })
    });
    if picture.is_none() {
        let _ = fs::remove_file(path);
        eprintln!("bozuk resim önbelleği silindi: {}", path.display());
    }
    picture
}

fn write_cache(path: &Path, picture: &Picture) -> io::Result<()> {
    let dir = path
        .parent()
        .ok_or_else(|| io::Error::other("önbellek klasörü yok"))?;
    fs::create_dir_all(dir)?;
    let name = match path.file_name().and_then(|name| name.to_str()) {
        Some(name) => name,
        None => return Err(io::Error::other("önbellek adı geçersiz")),
    };
    let tmp = dir.join(format!(
        ".{name}.{}.{}.tmp",
        std::process::id(),
        TEMP_INDEX.fetch_add(1, Ordering::Relaxed)
    ));
    let result = write_temp(&tmp, path, picture);
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

fn write_temp(tmp: &Path, path: &Path, picture: &Picture) -> io::Result<()> {
    let width = u32::try_from(picture.width).map_err(io::Error::other)?;
    let height = u32::try_from(picture.height).map_err(io::Error::other)?;
    let rgba = RgbaImage::from_raw(width, height, picture.rgba.clone())
        .ok_or_else(|| io::Error::other("resim boyutu tutarsız"))?;
    let mut cursor = Cursor::new(Vec::new());
    DynamicImage::ImageRgba8(rgba)
        .write_to(&mut cursor, ImageFormat::Png)
        .map_err(io::Error::other)?;
    fs::write(tmp, cursor.into_inner())?;
    fs::rename(tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "solid-snek-images-{name}-{}-{}",
            std::process::id(),
            TEMP_INDEX.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn encode(image: &DynamicImage, format: ImageFormat) -> Vec<u8> {
        let mut cursor = Cursor::new(Vec::new());
        image.write_to(&mut cursor, format).unwrap();
        cursor.into_inner()
    }

    fn rgba(width: u32, height: u32, dye: impl Fn(u32, u32) -> [u8; 4]) -> DynamicImage {
        let mut image = RgbaImage::new(width, height);
        for (x, y, pixel) in image.enumerate_pixels_mut() {
            *pixel = image::Rgba(dye(x, y));
        }
        DynamicImage::ImageRgba8(image)
    }

    fn solid(width: u32, height: u32) -> DynamicImage {
        rgba(width, height, |_, _| [20, 30, 40, 255])
    }

    #[test]
    fn decodes_png_jpeg_and_webp_by_content() {
        let image = rgba(8, 6, |x, y| [(x * 30) as u8, (y * 40) as u8, 90, 255]);
        for (name, format) in [
            ("png", ImageFormat::Png),
            ("jpeg", ImageFormat::Jpeg),
            ("webp", ImageFormat::WebP),
        ] {
            let bytes = encode(&image, format);
            let decoded = decode(&bytes).unwrap_or_else(|| panic!("{name}"));
            assert_eq!((decoded.width(), decoded.height()), (8, 6), "{name}");
            let picture = make_picture(false, &bytes).unwrap_or_else(|| panic!("{name}"));
            assert_eq!((picture.width, picture.height), (8, 6), "{name}");
            assert_eq!(picture.rgba.len(), 8 * 6 * 4, "{name}");
        }
        let semi = rgba(2, 2, |_, _| [10, 20, 30, 40]);
        let picture = make_picture(false, &encode(&semi, ImageFormat::Png)).unwrap();
        assert_eq!(&picture.rgba[..4], &[10, 20, 30, 40]);
    }

    #[test]
    fn trims_transparent_borders() {
        let image = rgba(10, 8, |x, y| {
            if (2..=6).contains(&x) && (1..=5).contains(&y) {
                [200, 100, 50, 255]
            } else {
                [0, 0, 0, 0]
            }
        });
        let trimmed = trim(image.into_rgba8()).unwrap();
        assert_eq!(trimmed.dimensions(), (5, 5));
        assert!(trimmed.pixels().all(|pixel| pixel[3] == 255));
        let empty = rgba(4, 4, |_, _| [0, 0, 0, 0]);
        assert!(trim(empty.into_rgba8()).is_none());
    }

    #[test]
    fn shrink_keeps_ratio_and_does_not_enlarge() {
        let shrunk = shrink(solid(1024, 256).into_rgba8());
        assert_eq!(shrunk.dimensions(), (512, 128));
        let shrunk = shrink(solid(300, 600).into_rgba8());
        assert_eq!(shrunk.dimensions(), (256, 512));
        let small = shrink(solid(100, 50).into_rgba8());
        assert_eq!(small.dimensions(), (100, 50));
    }

    #[test]
    fn nari_cut_removes_text_below_transparent_band() {
        let image = rgba(20, 100, |x, y| {
            if (5..60).contains(&y) && (4..16).contains(&x) {
                [10, 20, 30, 255]
            } else if (75..95).contains(&y) && (4..16).contains(&x) {
                [255, 0, 0, 255]
            } else {
                [0, 0, 0, 0]
            }
        });
        let png = encode(&image, ImageFormat::Png);
        let picture = make_picture(true, &png).unwrap();
        assert_eq!((picture.width, picture.height), (12, 55));
        assert!(
            picture
                .rgba
                .as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| { pixel[3] == 255 && pixel[..3] != [255, 0, 0] })
        );
        let uncut = make_picture(false, &png).unwrap();
        assert_eq!((uncut.width, uncut.height), (12, 90));
    }

    #[test]
    fn sources_map_to_urls() {
        assert_eq!(
            Source::Nari(0x051A).resolve(),
            Some((
                "https://assets2.razerzone.com/images/nari-family/nari-ult.png",
                true
            ))
        );
        assert_eq!(
            Source::Nari(0x051C).resolve(),
            Some((
                "https://assets2.razerzone.com/images/nari-family/nari.png",
                true
            ))
        );
        assert_eq!(
            Source::Nari(0x051E).resolve(),
            Some((
                "https://assets2.razerzone.com/images/nari-family/nari-essential.png",
                true
            ))
        );
        assert_eq!(Source::Nari(0x051B).resolve(), None);
        assert_eq!(
            Source::Seiren(0x056A).resolve(),
            Some((
                "https://medias-p1.phoenix.razer.com/sys-master-phoenix-images-container/h9f/h3d/9743851880478/seiren-v3-mini-black-500x500.png",
                false
            ))
        );
        assert_eq!(Source::Seiren(0x056B).resolve(), None);
        assert_eq!(
            Source::Url("https://example.com/a.png".into()).resolve(),
            Some(("https://example.com/a.png", false))
        );
    }

    #[test]
    fn rejects_huge_declared_size_garbage_and_empty() {
        let mut huge = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut huge, 100_000, 100_000);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let _writer = encoder.write_header().unwrap();
        }
        assert!(decode(&huge).is_none());
        assert!(decode(b"not an image").is_none());
        assert!(decode(b"").is_none());
    }

    #[test]
    fn http_is_refused_before_cache_or_network() {
        assert!(download("http://example.invalid/p.png").is_err());
        let dir = temp_dir("http");
        let called = Cell::new(false);
        let source = Source::Url("http://example.invalid/p.png".into());
        let picture = load_at(&source, Some(&dir), |_| {
            called.set(true);
            None
        });
        assert!(picture.is_none());
        assert!(!called.get());
    }

    #[test]
    fn cache_hit_skips_download_and_leaves_no_temp_file() {
        let dir = temp_dir("cache");
        let png = encode(&solid(10, 8), ImageFormat::Png);
        let downloads = Cell::new(0);
        let source = Source::Url("https://example.com/device.png".into());
        let first = load_at(&source, Some(&dir), |_| {
            downloads.set(downloads.get() + 1);
            Some(png.clone())
        })
        .unwrap();
        let second = load_at(&source, Some(&dir), |_| {
            downloads.set(downloads.get() + 1);
            Some(png.clone())
        })
        .unwrap();
        assert_eq!(downloads.get(), 1);
        assert_eq!(first, second);
        let entries: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(entries.len(), 1);
        assert_eq!(
            entries[0],
            cache_path(&dir, "https://example.com/device.png")
                .file_name()
                .unwrap()
                .to_owned()
        );
    }

    #[test]
    fn corrupt_cache_is_deleted_and_downloaded_again() {
        let dir = temp_dir("corrupt");
        let url = "https://example.com/corrupt.png";
        let path = cache_path(&dir, url);
        fs::write(&path, b"bozuk").unwrap();
        let png = encode(&solid(4, 4), ImageFormat::Png);
        let downloads = Cell::new(0);
        let source = Source::Url(url.into());
        let picture = load_at(&source, Some(&dir), |_| {
            downloads.set(downloads.get() + 1);
            Some(png.clone())
        })
        .unwrap();
        assert_eq!(downloads.get(), 1);
        assert_eq!((picture.width, picture.height), (4, 4));
        assert!(fs::read(&path).unwrap().starts_with(b"\x89PNG"));
        let again = load_at(&source, Some(&dir), |_| -> Option<Vec<u8>> {
            panic!("ağa çıkılmamalı");
        })
        .unwrap();
        assert_eq!(picture, again);
    }

    #[test]
    fn cache_write_error_still_returns_picture() {
        let parent = temp_dir("write-error");
        let not_a_dir = parent.join("dosya");
        fs::write(&not_a_dir, b"x").unwrap();
        let png = encode(&solid(3, 2), ImageFormat::Png);
        let source = Source::Url("https://example.com/ok.png".into());
        let picture = load_at(&source, Some(&not_a_dir), |_| Some(png.clone())).unwrap();
        assert_eq!((picture.width, picture.height), (3, 2));
        let _ = fs::remove_dir_all(parent);
    }

    #[test]
    fn cache_root_prefers_absolute_xdg_and_falls_back_to_home() {
        let xdg = Path::new("/tmp/xdg");
        let home = Path::new("/home/user");
        assert_eq!(
            cache_root(Some(xdg), Some(home)),
            Some(PathBuf::from("/tmp/xdg/solid-snek/pictures"))
        );
        assert_eq!(
            cache_root(Some(Path::new("relative")), Some(home)),
            Some(PathBuf::from("/home/user/.cache/solid-snek/pictures"))
        );
        assert_eq!(
            cache_root(Some(Path::new("")), Some(home)),
            Some(PathBuf::from("/home/user/.cache/solid-snek/pictures"))
        );
        assert_eq!(
            cache_root(None, Some(home)),
            Some(PathBuf::from("/home/user/.cache/solid-snek/pictures"))
        );
        assert_eq!(cache_root(None, None), None);
    }

    #[test]
    fn fnv1a_is_stable() {
        assert_eq!(fnv1a(""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a("a"), 0xaf63_dc4c_8601_ec8c);
    }

    #[test]
    #[ignore = "gerçek ağdan resim indirir"]
    fn downloads_real_pictures() {
        let cache = std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from);
        let temp = std::env::temp_dir();
        assert!(
            cache
                .as_ref()
                .is_some_and(|path| path.is_absolute() && path.starts_with(&temp)),
            "geçici XDG_CACHE_HOME gerekli"
        );
        let out = Path::new(env!("CARGO_MANIFEST_DIR")).join(".impeccable/review/pictures");
        fs::create_dir_all(&out).unwrap();
        let cases = [
            (
                "blackwidow-v4",
                Source::Url("https://dl.razerzone.com/src2/13219/13219-1-en-v1.png".into()),
            ),
            (
                "cobra-pro",
                Source::Url("https://dl.razerzone.com/src2/13182/13182-1-en-v2.png".into()),
            ),
            ("nari-essential", Source::Nari(0x051E)),
            ("seiren-v3-mini", Source::Seiren(0x056A)),
            (
                "cynosa-lite",
                Source::Url(
                    "https://assets2.razerzone.com/images/og-image/cynosa-lite-OGimage.jpg".into(),
                ),
            ),
        ];
        for (name, source) in cases {
            let picture = load(&source).unwrap_or_else(|| panic!("{name} indirilemedi"));
            let (width, height) = (picture.width as u32, picture.height as u32);
            let rgba = RgbaImage::from_raw(width, height, picture.rgba)
                .unwrap_or_else(|| panic!("{name} boyutu tutarsız"));
            let path = out.join(format!("{name}.png"));
            let mut file = fs::File::create(&path).unwrap();
            DynamicImage::ImageRgba8(rgba)
                .write_to(&mut file, ImageFormat::Png)
                .unwrap();
            eprintln!("{name}: {width}x{height} -> {}", path.display());
        }
    }
}
