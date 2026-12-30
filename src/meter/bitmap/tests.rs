use super::*;
use crate::measure::Reading;
use image::Rgba;
use std::time::Duration;

fn sample(opts: &[(&str, &str)], vertical: bool) -> Result<(Bitmap, Readings, f32, f32)> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("digits.png");
    let (width, height) = if vertical { (8, 120) } else { (80, 12) };
    RgbaImage::from_fn(width, height, |x, y| {
        let index = if vertical { y / 12 } else { x / 8 };
        Rgba([41, 50, index as u8, 255])
    })
    .save(&path)?;
    let mut options = Options::from([
        ("measurename".into(), "Test".into()),
        ("bitmapimage".into(), path.to_string_lossy().into_owned()),
        ("bitmapframes".into(), "10".into()),
    ]);
    options.extend(opts.iter().map(|(k, v)| (k.to_string(), v.to_string())));
    let readings = Readings::from([("test".into(), Reading::default())]);
    let (mut w, mut h) = (100., 100.);
    let meter = Bitmap::parse(&options, &readings, &mut w, &mut h)?;
    Ok((meter, readings, w, h))
}

fn index(meter: &Bitmap, x: usize) -> u8 {
    meter.image.as_ref().unwrap().as_bytes(0).unwrap()[4 * x]
}

#[test]
fn normal_and_zero_based_percentages_match_both_orientations() -> Result<()> {
    for vertical in [false, true] {
        let (mut bitmap, mut values, w, h) = sample(&[], vertical)?;
        assert_eq!((w, h), (8., 12.));
        values.get_mut("test").unwrap().fraction = 0.73;
        bitmap.update(&values)?;
        assert_eq!(index(&bitmap, 0), 7);
        assert!(!bitmap.update(&values)?);
        values.get_mut("test").unwrap().fraction = 1.;
        bitmap.update(&values)?;
        assert_eq!(index(&bitmap, 0), 9);
        bitmap.zero = true;
        bitmap.update(&values)?;
        assert_eq!(index(&bitmap, 0), 9);
    }
    Ok(())
}

#[test]
fn extended_digits_pad_truncate_and_align() -> Result<()> {
    let (mut bitmap, mut values, w, h) = sample(
        &[
            ("bitmapextend", "1"),
            ("bitmapdigits", "4"),
            ("bitmapalign", "Right"),
            ("bitmapseparation", "2"),
        ],
        false,
    )?;
    assert_eq!((w, h), (38., 12.));
    values.get_mut("test").unwrap().value = 731.84;
    bitmap.update(&values)?;
    assert_eq!(bitmap.offset, -40.);
    assert_eq!([0, 10, 20, 30].map(|x| index(&bitmap, x)), [0, 7, 3, 1]);
    assert_eq!(bitmap.frames(13007.), [7, 0, 0, 3]);
    assert_eq!(bitmap.frames(-1.), [0; 4]);
    bitmap.digits = 0;
    assert_eq!(bitmap.frames(800.), [0, 0, 8]);
    Ok(())
}

#[test]
fn transitions_stop_on_the_final_frame_without_a_measure_tick() -> Result<()> {
    let (mut bitmap, mut values, _, _) = sample(&[("bitmaptransitionframes", "1")], false)?;
    values.get_mut("test").unwrap().fraction = 0.731;
    bitmap.update(&values)?;
    assert_eq!(index(&bitmap, 0), 6);
    values.get_mut("test").unwrap().fraction = 0.105;
    bitmap.update(&values)?;
    let start = bitmap.transition.as_ref().unwrap().start;
    assert!(bitmap.animate(start + Duration::from_millis(99), 100)?);
    assert_eq!(index(&bitmap, 0), 6);
    assert!(bitmap.animate(start + Duration::from_millis(100), 100)?);
    assert_eq!(index(&bitmap, 0), 3);
    assert!(!bitmap.animate(start + Duration::from_millis(200), 100)?);
    assert_eq!(index(&bitmap, 0), 0);
    assert!(bitmap.transition.is_none());
    Ok(())
}

#[test]
fn invalid_frame_counts_are_errors() {
    for (key, value) in [
        ("bitmapframes", "0"),
        ("bitmapframes", "500"),
        ("bitmaptransitionframes", "-1"),
        ("bitmaptransitionframes", "10"),
        ("bitmapdigits", "999999"),
    ] {
        assert!(sample(&[(key, value)], false).is_err());
    }
}

#[test]
fn frame_count_uses_rainmeter_read_int_prefixes_and_defaults() -> Result<()> {
    let (_, _, w, h) = sample(&[("bitmapframes", "2abc")], false)?;
    assert_eq!((w, h), (40., 12.));
    let (_, _, w, h) = sample(&[("bitmapframes", "2147483648")], false)?;
    assert_eq!((w, h), (80., 12.));
    Ok(())
}

#[test]
fn transition_frames_floor_and_extended_digits_follow_rainmeter() -> Result<()> {
    let (mut bitmap, mut values, _, _) = sample(&[("bitmaptransitionframes", "2")], false)?;
    values.get_mut("test").unwrap().fraction = 0.5;
    bitmap.update(&values)?;
    assert_eq!(index(&bitmap, 0), 3);

    let (bitmap, _, w, h) = sample(
        &[("bitmaptransitionframes", "1"), ("bitmapextend", "1")],
        false,
    )?;
    assert_eq!((w, h), (8., 12.));
    assert_eq!(bitmap.frames(25.), [0, 0]);
    assert_eq!(bitmap.frames(100.), [0, 0, 8]);

    let (bitmap, _, w, _) = sample(
        &[
            ("bitmapextend", "1"),
            ("bitmapdigits", "-1"),
            ("bitmapalign", "Diagonal"),
        ],
        false,
    )?;
    assert_eq!(w, 8.);
    assert_eq!(bitmap.frames(25.), [5, 2]);
    assert_eq!(bitmap.align, Align::Left);
    Ok(())
}

#[test]
fn bitmap_digits_are_not_capped_at_1024() -> Result<()> {
    let (_, _, w, _) = sample(&[("bitmapextend", "1"), ("bitmapdigits", "1500")], false)?;
    assert_eq!(w, 12000.);
    Ok(())
}

#[test]
fn bitmap_strips_ignore_crop_and_rotate_like_rainmeter() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("strip.png");
    RgbaImage::new(20, 12).save(&path)?;
    let name = path.to_string_lossy().into_owned();
    let opts = Options::from([
        ("measurename".into(), "Test".into()),
        ("bitmapimage".into(), name.clone()),
        ("bitmapframes".into(), "2".into()),
        ("imagecrop".into(), "0,0,10,12".into()),
    ]);
    let readings = Readings::from([("test".into(), Reading::default())]);
    let (mut w, mut h) = (0., 0.);
    Bitmap::parse(&opts, &readings, &mut w, &mut h)?;
    assert_eq!((w, h), (10., 12.));

    let opts = Options::from([
        ("measurename".into(), "Test".into()),
        ("bitmapimage".into(), name),
        ("bitmapframes".into(), "2".into()),
        ("imagerotate".into(), "90".into()),
    ]);
    let (mut w, mut h) = (0., 0.);
    Bitmap::parse(&opts, &readings, &mut w, &mut h)?;
    assert_eq!((w, h), (10., 12.));
    Ok(())
}

#[test]
fn missing_or_empty_bitmap_images_keep_configured_size_and_do_not_draw() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let readings = Readings::from([("test".into(), Reading::default())]);
    for raw in [
        String::new(),
        format!(
            "BitmapImage=missing.png\nImagePath={}",
            dir.path().display()
        ),
    ] {
        let ini = crate::ini::Ini::parse(format!("[Bitmap]\nMeasureName=Test\n{raw}").as_bytes())?;
        let opts = ini.section("bitmap")?;
        let (mut w, mut h) = (12., 20.);
        let mut bitmap = Bitmap::parse(opts, &readings, &mut w, &mut h)?;
        assert_eq!((w, h), (12., 20.));
        assert!(bitmap.strip.is_none());
        assert!(bitmap.image.is_none());
        assert!(!bitmap.update(&readings)?);
        assert!(bitmap.image.is_none());
    }

    let opts = Options::from([
        ("meter".into(), "Bitmap".into()),
        ("measurename".into(), "Test".into()),
    ]);
    let meter = crate::meter::Meter::parse(&opts, None, &readings)?;
    assert_eq!((meter.w, meter.h), (0., 0.));

    let opts = Options::from([
        ("meter".into(), "Bitmap".into()),
        ("measurename".into(), "Test".into()),
        ("w".into(), "12".into()),
        ("h".into(), "20".into()),
        ("padding".into(), "1,2,3,4".into()),
        ("bitmapimage".into(), "missing.png".into()),
        (
            "imagepath".into(),
            dir.path().to_string_lossy().into_owned(),
        ),
    ]);
    let meter = crate::meter::Meter::parse(&opts, None, &readings)?;
    assert_eq!((meter.w, meter.h), (16., 26.));
    Ok(())
}

#[test]
fn extended_hit_region_uses_rainmeter_digits_and_alignment() -> Result<()> {
    for (align, left) in [("Left", 10.), ("Center", -69.), ("Right", -69.)] {
        let (bitmap, _, w, h) = sample(
            &[
                ("bitmapextend", "1"),
                ("bitmapdigits", "4"),
                ("bitmapseparation", "2"),
                ("bitmapalign", align),
            ],
            false,
        )?;
        assert_eq!(w, 38.);
        assert_eq!(
            bitmap.hit_region(10., 20., w, h, [0.; 4]),
            Some([left, 20., 158., 12.])
        );
    }

    let (mut bitmap, mut values, w, h) = sample(
        &[
            ("bitmapextend", "1"),
            ("bitmaptransitionframes", "1"),
            ("bitmapseparation", "1"),
        ],
        false,
    )?;
    values.get_mut("test").unwrap().value = 5.;
    bitmap.update(&values)?;
    assert_eq!(
        bitmap.hit_region(0., 0., w, h, [0.; 4]),
        Some([0., 0., 17., 12.])
    );
    values.get_mut("test").unwrap().value = 25.;
    bitmap.update(&values)?;
    assert_eq!(
        bitmap.hit_region(0., 0., w, h, [0.; 4]),
        Some([0., 0., 26., 12.])
    );
    Ok(())
}

#[test]
fn extended_bitmap_skin_uses_custom_hit_test_and_mouse_regions() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("digits.png");
    RgbaImage::new(80, 12).save(&path)?;
    let ini = crate::ini::Ini::parse(
        format!(
            "[Rainmeter]\nUpdate=-1\n[Data]\nMeasure=Calc\nFormula=0\n[Bitmap]\nMeter=Bitmap\nMeasureName=Data\nBitmapImage={}\nBitmapFrames=10\nBitmapExtend=1\nBitmapDigits=2\nBitmapSeparation=2\nBitmapAlign=Right\nX=100\nY=20\nPadding=1,2,3,4",
            path.display()
        )
        .as_bytes(),
    )?;
    let skin = crate::skin::Skin::from_ini(ini, std::path::Path::new("."))?;
    assert_eq!((skin.layers[0].meter.w, skin.layers[0].meter.h), (22., 18.));
    assert!(skin.shaped_input(0));
    assert_eq!(skin.mouse_regions(0), [[78., 20., 44., 16.]]);
    assert!(skin.hit_test(0, 78., 20.));
    assert!(skin.hit_test(0, 121., 35.));
    assert!(!skin.hit_test(0, 77., 25.));
    assert!(skin.hit_test(0, 122., 25.));
    assert!(skin.hit_test(0, 100., 36.));
    assert!(!skin.hit_test(0, 123., 25.));
    assert!(!skin.hit_test(0, 100., 37.));
    Ok(())
}

#[test]
fn invalid_bitmap_enums_fall_back_and_log() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("digits.png");
    RgbaImage::new(20, 12).save(&path)?;
    let readings = Readings::from([("test".into(), Reading::default())]);
    let opts = Options::from([
        ("measurename".into(), "Test".into()),
        ("bitmapimage".into(), path.to_string_lossy().into_owned()),
        ("bitmapframes".into(), "2".into()),
        ("bitmapalign".into(), "Bogus".into()),
        ("imageflip".into(), "Bogus".into()),
    ]);
    let (mut w, mut h) = (0., 0.);
    let bitmap = Bitmap::parse_named(
        &opts,
        &readings,
        &mut w,
        &mut h,
        "bitmap-enum-fallback-test",
    )?;
    assert_eq!(bitmap.align, Align::Left);
    assert_eq!((w, h), (10., 12.));

    let entries = crate::debug::test_log_entries();
    for message in [
        "BitmapAlign=Bogus is not valid",
        "ImageFlip=Bogus is not valid",
    ] {
        assert!(entries.iter().any(|(source, logged)| {
            source == "bitmap-enum-fallback-test" && logged == message
        }));
    }
    Ok(())
}
