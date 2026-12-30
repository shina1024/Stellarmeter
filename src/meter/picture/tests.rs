use super::*;
use crate::measure::Reading;
use image::{Rgba, RgbaImage};

#[test]
fn invalid_preserve_aspect_ratio_falls_back_to_stretch() -> Result<()> {
    let opts = Options::from([("preserveaspectratio".into(), "(1+".into())]);
    assert!(matches!(Fit::parse(&opts)?, Fit::Fill));
    Ok(())
}

#[test]
fn measure_names_override_static_files_and_compose_numbered_templates() -> Result<()> {
    let values = Readings::from([
        (
            "theme".into(),
            Reading {
                text: Some("Sun".into()),
                ..Default::default()
            },
        ),
        (
            "count".into(),
            Reading {
                value: 12.,
                ..Default::default()
            },
        ),
    ]);
    let mut opts = Options::from([
        ("imagename".into(), "ignored.png".into()),
        ("measurename".into(), "Theme".into()),
        ("measurename2".into(), "Count".into()),
    ]);
    let bindings = bindings(&opts, &values)?;
    assert_eq!(filename(&opts, &bindings, &values)?, "Sun");
    opts.insert("imagename".into(), "%1-%2.png".into());
    assert_eq!(filename(&opts, &bindings, &values)?, "Sun-12.png");
    Ok(())
}

#[test]
fn missing_images_clear_auto_dimensions_and_recover_when_created() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("pending.png");
    let opts = Options::from([
        ("imagename".into(), path.to_string_lossy().into_owned()),
        ("w".into(), "20".into()),
        ("dynamicvariables".into(), "1".into()),
    ]);
    let values = Readings::new();
    let mut pic = Picture::parse(&opts, &values, &mut 20., &mut 0.)?;
    assert_eq!(pic.update(&opts, &values)?, Some((20., 0.)));
    assert!(pic.image.is_none());
    assert_eq!(pic.update(&opts, &values)?, None);
    RgbaImage::new(10, 8).save(&path)?;
    assert_eq!(pic.update(&opts, &values)?, Some((20., 16.)));
    assert!(pic.image.is_some());
    std::fs::remove_file(&path)?;
    assert_eq!(pic.update(&opts, &values)?, Some((20., 0.)));
    assert!(pic.image.is_none());
    std::fs::write(&path, b"corrupt PNG")?;
    assert!(pic.update(&opts, &values).is_err());
    Ok(())
}

#[test]
fn missing_mask_displays_the_unmasked_image() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("source.png");
    RgbaImage::new(11, 17).save(&path)?;
    let opts = Options::from([
        ("imagename".into(), path.to_string_lossy().into_owned()),
        (
            "maskimagename".into(),
            dir.path()
                .join("missing.png")
                .to_string_lossy()
                .into_owned(),
        ),
    ]);
    let (mut w, mut h) = (0., 0.);
    let pic = Picture::parse(&opts, &Readings::new(), &mut w, &mut h)?;
    assert_eq!((w, h), (11., 17.));
    assert!(pic.image.is_some());
    Ok(())
}

#[test]
fn a_bound_picture_changes_at_update_and_reuses_unchanged_frames() -> Result<()> {
    let directory = tempfile::tempdir()?;
    RgbaImage::from_pixel(10, 16, Rgba([26, 43, 71, 255])).save(directory.path().join("0.png"))?;
    RgbaImage::from_pixel(18, 6, Rgba([81, 14, 33, 255])).save(directory.path().join("1.png"))?;
    let mut values = Readings::from([("state".into(), Reading::default())]);
    let opts = Options::from([
        (
            "imagepath".into(),
            directory.path().to_string_lossy().into_owned(),
        ),
        ("measurename".into(), "State".into()),
        ("imagerotate".into(), "90".into()),
    ]);
    let (mut w, mut h) = (0., 0.);
    let mut picture = Picture::parse(&opts, &values, &mut w, &mut h)?;
    assert_eq!(picture.update(&opts, &values)?, Some((16., 10.)));
    let first = picture.image.as_ref().unwrap().clone();
    assert_eq!(&first.as_bytes(0).unwrap()[..4], &[71, 43, 26, 255]);
    assert_eq!(picture.update(&opts, &values)?, None);
    assert!(Arc::ptr_eq(&first, picture.image.as_ref().unwrap()));
    values.get_mut("state").unwrap().value = 1.;
    assert_eq!(picture.update(&opts, &values)?, Some((6., 18.)));
    assert_ne!(picture.image.as_ref().unwrap().id, first.id);
    values.get_mut("state").unwrap().text = Some(String::new());
    assert_eq!(picture.update(&opts, &values)?, Some((0., 0.)));
    assert_eq!(picture.update(&opts, &values)?, None);
    assert!(picture.image.is_none());
    Ok(())
}

#[test]
fn hardcoded_files_load_before_the_first_update_and_respect_aspect() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let data = RgbaImage::from_pixel(24, 12, Rgba([210, 70, 31, 255]));
    for ext in ["png", "bmp", "jpg", "tiff", "gif", "webp", "ico"] {
        let file = directory.path().join(format!("sample.{ext}"));
        if ext == "jpg" {
            image::DynamicImage::ImageRgba8(data.clone())
                .to_rgb8()
                .save(&file)?;
        } else {
            data.save(&file)?;
        }
        let opts = Options::from([
            ("imagename".into(), file.to_string_lossy().into_owned()),
            ("w".into(), "72".into()),
            ("imagecrop".into(), "2,1,20,10".into()),
            ("imagetint".into(), "FFFFFFFF".into()),
        ]);
        let (mut w, mut h) = (72., 0.);
        let picture = Picture::parse(&opts, &Readings::default(), &mut w, &mut h)?;
        assert!(picture.image.is_some());
        assert_eq!((w, h), (72., 36.));
    }
    Ok(())
}

#[test]
fn auto_size_truncates_and_uses_padding_for_aspect_ratio() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("sample.png");
    RgbaImage::new(12, 7).save(&path)?;
    let name = path.to_string_lossy().into_owned();

    let opts = Options::from([
        ("imagename".into(), name.clone()),
        ("w".into(), "20".into()),
        ("padding".into(), "2,0,3,0".into()),
    ]);
    let (mut w, mut h) = (20., 0.);
    let picture = Picture::parse(&opts, &Readings::new(), &mut w, &mut h)?;
    assert!(picture.image.is_some());
    assert_eq!((w, h), (25., 14.));

    let opts = Options::from([
        ("imagename".into(), name),
        ("h".into(), "20".into()),
        ("padding".into(), "0,2,0,3".into()),
    ]);
    let (mut w, mut h) = (0., 20.);
    Picture::parse(&opts, &Readings::new(), &mut w, &mut h)?;
    assert_eq!((w, h), (42., 25.));
    Ok(())
}

#[test]
fn mask_missing_uses_configured_aspect_and_one_dimension_stretches() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("sample.png");
    RgbaImage::new(20, 10).save(&path)?;
    let missing_mask = directory.path().join("missing.png");
    let mask_path = directory.path().join("mask.png");
    RgbaImage::new(20, 10).save(&mask_path)?;

    let opts = Options::from([
        ("imagename".into(), path.to_string_lossy().into_owned()),
        ("w".into(), "10".into()),
        ("h".into(), "10".into()),
        (
            "maskimagename".into(),
            missing_mask.to_string_lossy().into_owned(),
        ),
        ("preserveaspectratio".into(), "1".into()),
    ]);
    let (mut w, mut h) = (10., 10.);
    let picture = Picture::parse(&opts, &Readings::new(), &mut w, &mut h)?;
    assert_eq!(picture.fit, Fit::Contain);
    assert!(!picture.stretch);

    let mut one_axis = opts.clone();
    one_axis.remove("h");
    let (mut w, mut h) = (10., 0.);
    let picture = Picture::parse(&one_axis, &Readings::new(), &mut w, &mut h)?;
    assert_eq!(picture.fit, Fit::Fill);

    let opts = Options::from([
        ("imagename".into(), path.to_string_lossy().into_owned()),
        ("w".into(), "10".into()),
        (
            "maskimagename".into(),
            mask_path.to_string_lossy().into_owned(),
        ),
        ("preserveaspectratio".into(), "1".into()),
    ]);
    let (mut w, mut h) = (10., 10.);
    let picture = Picture::parse(&opts, &Readings::new(), &mut w, &mut h)?;
    assert_eq!(picture.fit, Fit::Fill);
    Ok(())
}

#[test]
fn zero_auto_dimension_draws_nothing_without_failing() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("wide.png");
    RgbaImage::new(100, 1).save(&path)?;
    let opts = Options::from([
        ("imagename".into(), path.to_string_lossy().into_owned()),
        ("w".into(), "1".into()),
    ]);
    let (mut w, mut h) = (1., 0.);
    let picture = Picture::parse(&opts, &Readings::new(), &mut w, &mut h)?;
    assert_eq!((w, h), (1., 0.));
    assert!(picture.image.is_none());
    Ok(())
}

#[test]
fn explicit_zero_dimensions_are_defined_and_missing_images_clear_only_undefined_axes() -> Result<()>
{
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("sample.png");
    RgbaImage::new(10, 8).save(&path)?;
    let name = path.to_string_lossy().into_owned();

    let opts = Options::from([
        ("imagename".into(), name.clone()),
        ("w".into(), "0".into()),
        ("padding".into(), "2,0,3,0".into()),
    ]);
    let (mut w, mut h) = (0., 0.);
    let picture = Picture::parse(&opts, &Readings::new(), &mut w, &mut h)?;
    assert_eq!((w, h), (5., 4.));
    assert!(picture.image.is_none());

    let opts = Options::from([
        ("imagename".into(), name),
        ("w".into(), "0".into()),
        ("h".into(), "0".into()),
        ("padding".into(), "2,0,3,0".into()),
    ]);
    let (mut w, mut h) = (0., 0.);
    let picture = Picture::parse(&opts, &Readings::new(), &mut w, &mut h)?;
    assert_eq!((w, h), (5., 0.));
    assert!(picture.image.is_none());

    let missing = directory.path().join("missing.png");
    let opts = Options::from([
        ("imagename".into(), missing.to_string_lossy().into_owned()),
        ("w".into(), "20".into()),
        ("padding".into(), "2,0,3,0".into()),
    ]);
    let (mut w, mut h) = (20., 0.);
    let picture = Picture::parse(&opts, &Readings::new(), &mut w, &mut h)?;
    assert_eq!((w, h), (25., 0.));
    assert!(picture.image.is_none());
    Ok(())
}
