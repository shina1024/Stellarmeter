use crate::{
    ini::Options,
    measure::string::{read_float, read_int},
    meter::color,
};
use anyhow::Result;
use image::RgbaImage;

pub(super) fn matrix(opts: &Options) -> Result<Option<[[f32; 4]; 5]>> {
    let mut tint = color(opts, "imagetint", u32::MAX)?.to_be_bytes();
    let default_alpha = i32::from(tint[3]);
    if let Some(value) = opts.get("imagealpha") {
        tint[3] = read_int(value, default_alpha).clamp(0, 255) as u8;
    }
    let mut matrix = [[0f32; 4]; 5];
    let mut custom = false;
    for (i, row) in matrix.iter_mut().enumerate() {
        let parsed = opts
            .get(&format!("colormatrix{}", i + 1))
            .and_then(|value| {
                let mut parts = value.split(';');
                let mut values = [0f32; 5];
                for slot in &mut values {
                    let part = parts.next()?;
                    *slot = read_float(part.trim(), 0.) as f32;
                }
                let trailing = parts.next();
                (trailing.is_none() || (trailing == Some("") && parts.next().is_none()))
                    .then_some(values)
            });
        if let Some(parsed) = parsed {
            *row = [parsed[0], parsed[1], parsed[2], parsed[3]];
            custom = true;
        } else if i < 4 {
            row[i] = f32::from(tint[i]) / 255.;
        }
    }
    Ok((custom || tint != [255; 4]).then_some(matrix))
}

pub(super) fn adjust(pixels: &mut RgbaImage, opts: &Options) -> Result<()> {
    let grey = crate::section::enabled(opts, "greyscale");
    let matrix = matrix(opts)?;
    if !grey && matrix.is_none() {
        return Ok(());
    }
    let matrix = matrix
        .unwrap_or_else(|| std::array::from_fn(|i| std::array::from_fn(|j| f32::from(i == j))));
    for pixel in pixels.pixels_mut() {
        let [mut r, mut g, mut b, a] = pixel.0.map(f32::from);
        if grey {
            let value = 0.299 * r + 0.587 * g + 0.114 * b;
            (r, g, b) = (value, value, value);
        }
        let transformed: [f32; 4] = std::array::from_fn(|i| {
            r * matrix[0][i]
                + g * matrix[1][i]
                + b * matrix[2][i]
                + a * matrix[3][i]
                + 255. * matrix[4][i]
        });
        let alpha = transformed[3].clamp(0., 255.);
        pixel[3] = alpha.round() as u8;
        let stored_alpha = f32::from(pixel[3]);
        for (out, value) in pixel.0[..3].iter_mut().zip(transformed) {
            let value = value.clamp(0., 255.);
            let premultiplied = (value * alpha / 255.).round();
            let straight = if stored_alpha > 0.
                && (value.round() * stored_alpha / 255.).round() != premultiplied
            {
                premultiplied * 255. / stored_alpha
            } else {
                value
            };
            *out = straight.round() as u8;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    #[test]
    fn tint_and_alpha_are_multiplied_before_bgra_quantization() -> Result<()> {
        let mut data = RgbaImage::from_pixel(1, 1, Rgba([118, 228, 196, 255]));
        let options = Options::from([
            ("imagetint".into(), "ED6464".into()),
            ("imagealpha".into(), "190".into()),
        ]);
        adjust(&mut data, &options)?;
        let pixmap = crate::raster::pixmap(data)?;
        assert_eq!(pixmap.data(), &[82, 67, 57, 190]);
        Ok(())
    }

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
        let mut invalid = RgbaImage::from_pixel(1, 1, Rgba([150, 65, 50, 200]));
        options.insert("colormatrix2".into(), "1;1".into());
        adjust(&mut invalid, &options)?;
        assert_eq!(invalid[(0, 0)].0, [50, 116, 150, 200]);
        Ok(())
    }

    #[test]
    fn image_alpha_and_matrix_rows_use_rainmeter_prefix_and_fallback_reads() -> Result<()> {
        let read = |raw: &str| matrix(&Options::from([("imagealpha".into(), raw.into())]));
        assert_eq!(read("abc")?.unwrap()[3][3], 0.);
        assert!((read("150abc")?.unwrap()[3][3] - 150. / 255.).abs() < 1e-6);
        assert!(read("")?.is_none());

        let prefix = matrix(&Options::from([(
            "colormatrix1".into(),
            "0;0;1abc;0;0;".into(),
        )]))?;
        assert_eq!(prefix.unwrap()[0], [0., 0., 1., 0.]);

        let fallback = matrix(&Options::from([
            ("imagetint".into(), "FF0000".into()),
            ("colormatrix1".into(), "0;0;1".into()),
        ]))?;
        assert_eq!(fallback.unwrap()[0], [1., 0., 0., 0.]);
        Ok(())
    }
}
