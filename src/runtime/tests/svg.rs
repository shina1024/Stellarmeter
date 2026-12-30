use super::*;
use crate::meter::Kind;

fn init(raw: &str) -> Result<Skin> {
    let mut skin = Skin::from_ini(crate::ini::Ini::parse(raw.as_bytes())?, Path::new("."))?;
    skin.tick(morning())?;
    Ok(skin)
}

fn pixel_at(skin: &Skin, name: &str, x: u32, y: u32) -> [u8; 4] {
    let Kind::Svg(svg) = &layer(skin, name).meter.kind else {
        panic!("expected an SVG meter");
    };
    let image = svg.image.as_ref().unwrap();
    let width = image.size(0).width.0 as u32;
    let bytes = image.as_bytes(0).unwrap();
    let offset = ((y * width + x) * 4) as usize;
    [
        bytes[offset + 2],
        bytes[offset + 1],
        bytes[offset],
        bytes[offset + 3],
    ]
}

fn pixel(skin: &Skin, name: &str) -> [u8; 4] {
    pixel_at(skin, name, 0, 0)
}

fn contains_color(skin: &Skin, name: &str, expected: [u8; 4]) -> bool {
    let Kind::Svg(svg) = &layer(skin, name).meter.kind else {
        panic!("expected an SVG meter");
    };
    let image = svg.image.as_ref().unwrap();
    let width = image.size(0).width.0 as u32;
    let height = image.size(0).height.0 as u32;
    (0..height).any(|y| (0..width).any(|x| pixel_at(skin, name, x, y) == expected))
}

#[test]
fn missing_dynamic_svg_recovers_its_natural_size_and_clears_when_removed() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("dynamic.svg");
    let mut skin = init(&format!(
        "[Rainmeter]\nSkinWidth=100\nSkinHeight=50\n[Icon]\nMeter=SVG\nDynamicVariables=1\nSVGImage={}\n[Background]\nMeter=SVG\nW=20\nH=10\nSolidColor=ff0000\nSVGImage=<svg><path></svg>",
        file.display()
    ))?;
    assert_eq!(layer(&skin, "icon").bounds(), [0, 0, 0, 0]);
    assert_eq!(layer(&skin, "background").bounds(), [0, 0, 20, 10]);
    std::fs::write(
        &file,
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="9" height="7"><rect width="9" height="7" fill="red"/></svg>"#,
    )?;
    skin.execute("[!UpdateMeter Icon]", "icon", morning())?;
    assert_eq!(layer(&skin, "icon").bounds(), [0, 0, 9, 7]);
    assert_eq!(pixel(&skin, "icon"), [255, 0, 0, 255]);
    std::fs::remove_file(&file)?;
    skin.execute("[!UpdateMeter Icon]", "icon", morning())?;
    assert_eq!(layer(&skin, "icon").bounds(), [0, 0, 0, 0]);
    let Kind::Svg(svg) = &layer(&skin, "icon").meter.kind else {
        unreachable!()
    };
    assert!(svg.image.is_none() && svg.document().is_none());
    Ok(())
}

#[test]
fn dynamic_svg_attribute_changes_reload_the_meter() -> Result<()> {
    let mut skin = init(
        r##"
[Rainmeter]
Update=-1
[Variables]
Color=#ff0000
[Shape]
Meter=SVG
W=2
H=2
DynamicVariables=1
SVGImage=<svg xmlns="http://www.w3.org/2000/svg" width="2" height="2"><rect width="2" height="2" fill="white"/></svg>
Attribute=* | fill | #Color#
"##,
    )?;
    assert_eq!(pixel(&skin, "shape"), [255, 0, 0, 255]);
    skin.execute(
        "[!SetVariable Color #00ff00][!UpdateMeter Shape]",
        "shape",
        morning(),
    )?;
    assert_eq!(pixel(&skin, "shape"), [0, 255, 0, 255]);
    Ok(())
}

#[test]
fn bundled_svg_example_renders_file_and_inline_meters_and_clicks_recolor_them() -> Result<()> {
    let mut skin = Skin::load(Path::new("examples/Svg.ini"))?;
    skin.tick(morning())?;
    assert_eq!(pixel_at(&skin, "emblem", 50, 50), [255, 203, 120, 255]);
    assert_eq!(pixel_at(&skin, "badge", 22, 24), [117, 224, 193, 255]);
    let action = layer(&skin, "badge").section.options["leftmouseupaction"].clone();
    assert!(skin.execute(&action, "badge", morning())?.redraw);
    assert_eq!(pixel_at(&skin, "badge", 22, 24), [255, 158, 100, 255]);
    assert!(contains_color(&skin, "emblem", [255, 158, 100, 255]));
    let action = layer(&skin, "badge").section.options["middlemouseupaction"].clone();
    assert!(skin.execute(&action, "badge", morning())?.redraw);
    assert_eq!(pixel_at(&skin, "badge", 22, 24), [117, 224, 193, 255]);
    Ok(())
}
