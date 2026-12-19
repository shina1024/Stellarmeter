use crate::{formula::number, ini::Options, meter::color};
use anyhow::{Result, ensure};
use image::RgbaImage;

pub(super) fn adjust(pixels: &mut RgbaImage, opts: &Options) -> Result<()> {
    let grey = opts.get("greyscale").is_some_and(|s| s == "1");
    let mut tint = color(opts, "imagetint", u32::MAX)?.to_be_bytes();
    if let Some(value) = opts.get("imagealpha") {
        tint[3] = number(value)?.clamp(0., 255.) as u8;
    }
    let mut matrix = [[0f32; 4]; 5];
    let mut custom = false;
    for (i, row) in matrix.iter_mut().enumerate() {
        if let Some(value) = opts.get(&format!("colormatrix{}", i + 1)) {
            let parts = value
                .split(';')
                .map(|s| number(s.trim()))
                .collect::<Result<Vec<_>>>()?;
            ensure!(
                parts.len() == 5 && parts.iter().all(|v| v.is_finite()),
                "ColorMatrix{} requires five values",
                i + 1
            );
            for (slot, item) in row.iter_mut().zip(parts) {
                *slot = item as f32;
            }
            custom = true;
        } else if i < 4 {
            row[i] = f32::from(tint[i]) / 255.;
        }
    }
    if !grey && !custom && tint == [255; 4] {
        return Ok(());
    }
    for pixel in pixels.pixels_mut() {
        let [mut r, mut g, mut b, a] = pixel.0.map(f32::from);
        if grey {
            let value = 0.299 * r + 0.587 * g + 0.114 * b;
            (r, g, b) = (value, value, value);
        }
        for (i, out) in pixel.0.iter_mut().enumerate() {
            let v = r * matrix[0][i]
                + g * matrix[1][i]
                + b * matrix[2][i]
                + a * matrix[3][i]
                + 255. * matrix[4][i];
            *out = v.round().clamp(0., 255.) as u8;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    #[test]
    fn alpha_overrides_tint_and_grey_precedes_the_matrix() -> Result<()> {
        let mut data = RgbaImage::from_pixel(1, 1, Rgba([255, 0, 0, 200]));
        let options = Options::from([
            ("greyscale".into(), "1".into()),
            ("imagetint".into(), "FF800000".into()),
            ("imagealpha".into(), "128".into()),
        ]);
        adjust(&mut data, &options)?;
        assert_eq!(data[(0, 0)].0, [76, 38, 0, 100]);
        Ok(())
    }

    #[test]
    fn matrix_inputs_are_rows_and_offsets_are_normalized() -> Result<()> {
        let mut data = RgbaImage::from_pixel(1, 1, Rgba([150, 65, 50, 200]));
        let mut options = Options::from([
            ("colormatrix1".into(), "0;0;1;0;0".into()),
            ("colormatrix3".into(), "1;0;0;0;0".into()),
            ("colormatrix5".into(), "0;0.2;0;0;1".into()),
        ]);
        adjust(&mut data, &options)?;
        assert_eq!(data[(0, 0)].0, [50, 116, 150, 200]);
        options.insert("colormatrix2".into(), "1;1".into());
        assert!(adjust(&mut data, &options).is_err());
        Ok(())
    }
}
