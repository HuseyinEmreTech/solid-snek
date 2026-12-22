use super::*;
use std::path::Path;

fn entry(kind: Kind, percent: Option<f64>, charging: bool) -> Entry {
    Entry {
        kind,
        battery: Some(Battery { percent, charging }),
    }
}

fn pixel(image: &Image, x: usize, y: usize) -> [u8; 4] {
    let at = (y * image.width + x) * 4;
    [
        image.data[at],
        image.data[at + 1],
        image.data[at + 2],
        image.data[at + 3],
    ]
}

#[test]
fn two_devices_are_wider_and_separated() {
    let one = render_wide(&[entry(Kind::Mouse, Some(80.0), false)], 22, 0, false);
    let entries = [
        entry(Kind::Mouse, Some(80.0), false),
        entry(Kind::Headset, Some(50.0), false),
    ];
    let two = render_wide(&entries, 22, 0, false);
    assert!(two.width > one.width);
    assert_eq!(two.height, 22);

    let (_, _, separators) = layout(&entries);
    assert_eq!(separators.len(), 1);
    let sep = separators[0];
    let mut lit = 0;
    for x in (sep - 1.5).max(0.0) as usize..=(sep + 1.5).min(two.width as f32 - 1.0) as usize {
        let mut colored = 0;
        for y in 5..17 {
            let p = pixel(&two, x, y);
            if p[3] > 20 && p[0].abs_diff(p[1]) < 12 && p[1].abs_diff(p[2]) < 12 {
                colored += 1;
            }
        }
        lit = lit.max(colored);
    }
    assert!(lit >= 10, "separator column is not visible: {lit}");
}

#[test]
fn charging_frames_animate_only_while_charging() {
    let charging = [
        entry(Kind::Mouse, Some(60.0), true),
        entry(Kind::Headset, Some(50.0), false),
    ];
    let frames: Vec<Image> = (0..FRAMES)
        .map(|frame| render_wide(&charging, 22, frame, true))
        .collect();
    for i in 0..FRAMES {
        for j in i + 1..FRAMES {
            assert_ne!(frames[i], frames[j], "frames {i} and {j} match");
        }
    }
    let still = render_wide(
        &[
            entry(Kind::Mouse, Some(60.0), false),
            entry(Kind::Headset, Some(50.0), false),
        ],
        22,
        0,
        false,
    );
    for frame in &frames {
        assert_ne!(frame, &still);
    }
    let static_frames: Vec<Image> = (0..FRAMES)
        .map(|frame| render_wide(&charging, 22, frame, false))
        .collect();
    for frame in &static_frames {
        assert_eq!(frame, &static_frames[0], "bolt should stay still");
    }
    assert_ne!(static_frames[0], still, "static bolt should still show");

    let idle = [
        entry(Kind::Mouse, Some(80.0), false),
        entry(Kind::Keyboard, Some(40.0), false),
    ];
    let base = render_wide(&idle, 22, 0, true);
    for frame in 1..FRAMES {
        assert_eq!(render_wide(&idle, 22, frame, true), base);
    }
    for size in [22, 44] {
        let square = render_square(Some(&charging[0]), size, 0, true);
        let square2 = render_square(Some(&charging[0]), size, 1, true);
        assert_ne!(square, square2);
        let idle_square = render_square(Some(&idle[0]), size, 0, true);
        assert_eq!(idle_square, render_square(Some(&idle[0]), size, 3, true));
    }
}

#[test]
fn unknown_level_draws_no_number_and_dims_the_glyph() {
    let unknown = render_wide(&[entry(Kind::Mouse, None, false)], 22, 0, false);
    let known = render_wide(&[entry(Kind::Mouse, Some(50.0), false)], 22, 0, false);
    assert!(unknown.width < known.width);
    let unknown44 = render_wide(&[entry(Kind::Mouse, None, false)], 44, 0, false);
    let known44 = render_wide(&[entry(Kind::Mouse, Some(50.0), false)], 44, 0, false);
    assert!(unknown44.width < known44.width);

    let mut max_glyph_alpha = 0;
    for y in 0..unknown.height {
        for x in 0..16 {
            max_glyph_alpha = max_glyph_alpha.max(pixel(&unknown, x, y)[3]);
        }
    }
    assert!(max_glyph_alpha < 180, "unknown glyph should be dim");
}

#[test]
fn square_icon_has_the_requested_size_and_fill_grows() {
    for size in [22, 44] {
        let low = render_square(Some(&entry(Kind::Mouse, Some(20.0), false)), size, 0, false);
        let high = render_square(Some(&entry(Kind::Mouse, Some(80.0), false)), size, 0, false);
        assert_eq!((low.width, low.height), (size, size));
        let low_count = low
            .data
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[3] > 0)
            .count();
        let high_count = high
            .data
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[3] > 0)
            .count();
        assert!(high_count > low_count);
    }
}

#[test]
fn file_cache_uses_a_new_name_per_content_and_cleans_up() {
    let dir = std::env::temp_dir().join(format!(
        "solid-snek-tray-icon-{}-{}",
        std::process::id(),
        content_hash(b"test-dir")
    ));
    let _ = fs::remove_dir_all(&dir);
    {
        let mut files = IconFiles::new(dir.clone());
        let first = files.show(b"one").unwrap();
        assert_eq!(files.show(b"one").unwrap(), first);
        let second = files.show(b"two").unwrap();
        assert_ne!(first, second);
        assert!(!first.exists());
        assert!(second.exists());
    }
    assert!(
        !dir.join(format!("tray-{:016x}.png", content_hash(b"two")))
            .exists()
    );
    let _ = fs::remove_dir_all(&dir);
}

fn on_dark_strip(image: &Image) -> Image {
    let pad = 4;
    let width = image.width + pad * 2;
    let height = image.height + pad * 2;
    let mut data = vec![0u8; width * height * 4];
    for chunk in data.as_chunks_mut::<4>().0 {
        *chunk = [0x1E, 0x1E, 0x1E, 0xFF];
    }
    for y in 0..image.height {
        for x in 0..image.width {
            let src = pixel(image, x, y);
            let alpha = src[3] as f32 / 255.0;
            let at = ((y + pad) * width + x + pad) * 4;
            for c in 0..3 {
                data[at + c] = (src[c] as f32 * alpha + data[at + c] as f32 * (1.0 - alpha))
                    .round()
                    .clamp(0.0, 255.0) as u8;
            }
            data[at + 3] = 0xFF;
        }
    }
    Image {
        width,
        height,
        data,
    }
}

fn write_example(dir: &Path, name: &str, image: &Image) {
    let strip = on_dark_strip(image);
    let png = encode_png(&strip).unwrap();
    let path = dir.join(format!("{name}.png"));
    fs::write(path, png).unwrap();
}

#[test]
#[ignore]
fn write_example_images() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join(".impeccable/review/tray");
    fs::create_dir_all(&dir).unwrap();
    for size in [22, 44] {
        let one = [entry(Kind::Mouse, Some(48.0), false)];
        write_example(
            &dir,
            &format!("one-{size}"),
            &render_wide(&one, size, 0, false),
        );
        let charging = [
            entry(Kind::Mouse, Some(62.0), true),
            entry(Kind::Headset, Some(50.0), false),
        ];
        write_example(
            &dir,
            &format!("charging-headset-{size}"),
            &render_wide(&charging, size, 0, true),
        );
        let three = [
            entry(Kind::Mouse, Some(78.0), false),
            entry(Kind::Keyboard, Some(55.0), false),
            entry(Kind::Headset, Some(32.0), false),
        ];
        write_example(
            &dir,
            &format!("three-{size}"),
            &render_wide(&three, size, 0, false),
        );
        let low = [entry(Kind::Mouse, Some(12.0), false)];
        write_example(
            &dir,
            &format!("low-{size}"),
            &render_wide(&low, size, 0, false),
        );
        write_example(
            &dir,
            &format!("square-{size}"),
            &render_square(Some(&one[0]), size, 0, false),
        );
        let unknown = [entry(Kind::Headset, None, false)];
        write_example(
            &dir,
            &format!("unknown-{size}"),
            &render_wide(&unknown, size, 0, false),
        );
    }
}
