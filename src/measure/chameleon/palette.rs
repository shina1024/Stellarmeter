use image::RgbaImage;

type Color = [f64; 3];

pub(crate) struct Palette {
    pub colors: [[u8; 3]; 9],
    pub luminance: f64,
}

#[derive(Default, Copy, Clone)]
struct Bin {
    rgb: [u64; 3],
    pixels: u32,
    edges: u32,
}

impl Bin {
    fn add(&mut self, rgb: [u8; 3], edges: u32) {
        for (total, channel) in self.rgb.iter_mut().zip(rgb) {
            *total += u64::from(channel);
        }
        self.pixels += 1;
        self.edges += edges;
    }

    fn color(&self) -> Color {
        self.rgb.map(|c| c as f64 / f64::from(self.pixels) / 255.)
    }
}

fn yuv([r, g, b]: Color) -> Color {
    let y = 0.299 * r + 0.587 * g + 0.114 * b;
    [y, 0.492 * (b - y), 0.877 * (r - y)]
}

fn distance(a: Color, b: Color) -> f64 {
    yuv(a)
        .into_iter()
        .zip(yuv(b))
        .map(|(x, y)| (x - y).powi(2))
        .sum::<f64>()
        / 3.
}

fn saturation(rgb: Color) -> f64 {
    let max = rgb.into_iter().fold(0., f64::max);
    let min = rgb.into_iter().fold(1., f64::min);
    if max == 0. {
        0.
    } else {
        (max - min) / (max + min)
    }
}

fn contrast(a: Color, b: Color) -> f64 {
    let luminance = |rgb: Color| {
        let [r, g, b] = rgb.map(|c| {
            if c <= 0.03928 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        });
        0.2126 * r + 0.7152 * g + 0.0722 * b + 0.05
    };
    let (a, b) = (luminance(a), luminance(b));
    a.max(b) / a.min(b)
}

fn readable(fg: Color, bg: Color, bins: &[Bin; 64]) -> Color {
    let ratio = contrast(fg, bg) / 4.;
    if ratio >= 1. {
        return fg;
    }
    let darken = yuv(bg)[0] > 0.5;
    let adjusted = fg.map(|c| {
        if darken {
            c * ratio
        } else {
            (c / ratio).min(1.)
        }
    });
    if contrast(adjusted, bg) >= 4. {
        return adjusted;
    }
    let end = if darken { 0 } else { 63 };
    if bins[end].pixels > 0 {
        bins[end].color()
    } else if darken {
        [0.; 3]
    } else {
        [1.; 3]
    }
}

const IMAGE: [[f64; 6]; 4] = [
    [0.188, 1., -1., 0., 0., 0.],
    [0.234, -0.500, 0.568, 0., 0.260, 0.450],
    [1., 0.619, -0.830, 0.500, 0., 0.],
    [0.886, -0.629, 0.437, 0.483, 0.103, 0.112],
];
const ICON: [[f64; 6]; 4] = [
    [1., 0., 0., 0., 0., 0.],
    [2., 0., 5., 0., 10., 1.],
    [2., 0., 100., 10., 5., 1.],
    [2., 0., 50., 200., 10., 0.5],
];

impl Palette {
    pub fn fallback([bg, fg, bg2, fg2]: [u32; 4]) -> Self {
        let rgb = |rgba: u32| {
            let bytes = rgba.to_be_bytes();
            [bytes[0], bytes[1], bytes[2]]
        };
        let (bg, bg2, fg, fg2) = (rgb(bg), rgb(bg2), rgb(fg), rgb(fg2));
        Self {
            colors: [bg, bg2, fg, fg2, [255; 3], bg, bg2, fg, fg2],
            luminance: 1.,
        }
    }

    #[cfg(test)]
    pub fn sample(image: &RgbaImage, crop: [u32; 4], icon: bool) -> Option<Self> {
        let [x, y, w, h] = crop;
        let right = x.saturating_add(w).min(image.width());
        let bottom = y.saturating_add(h).min(image.height());
        if right <= x || bottom <= y {
            return None;
        }
        Self::sample_rect(
            image,
            [
                i64::from(x),
                i64::from(y),
                i64::from(right),
                i64::from(bottom),
            ],
            icon,
        )
    }

    pub fn sample_rect(image: &RgbaImage, rect: [i64; 4], icon: bool) -> Option<Self> {
        let image_w = i64::from(image.width());
        let image_h = i64::from(image.height());
        let rect = if rect[0] > image_w || rect[1] > image_h {
            [0, 0, image_w, image_h]
        } else {
            rect
        };
        let left = rect[0].clamp(0, image_w);
        let top = rect[1].clamp(0, image_h);
        let right = rect[2].clamp(left, image_w);
        let bottom = rect[3].clamp(top, image_h);
        if right <= left || bottom <= top {
            return None;
        }
        let width = (right - left) as u32;
        let height = (bottom - top) as u32;
        let (left, top) = (left as u32, top as u32);
        if width > 256 || height > 256 {
            let scaled_w = width.min(256);
            let scaled_h = height.min(256);
            let pixels = resize_box(image, left, top, width, height, scaled_w, scaled_h);
            Self::sample_pixels(scaled_w, scaled_h, icon, |x, y| {
                pixels[(y * scaled_w + x) as usize]
            })
        } else {
            Self::sample_pixels(width, height, icon, |x, y| {
                image.get_pixel(left + x, top + y).0
            })
        }
    }

    pub fn average_rect(image: &RgbaImage, rect: [i64; 4]) -> Option<Color> {
        let image_w = i64::from(image.width());
        let image_h = i64::from(image.height());
        let left = rect[0].clamp(0, image_w);
        let top = rect[1].clamp(0, image_h);
        let right = rect[2].clamp(left, image_w);
        let bottom = rect[3].clamp(top, image_h);
        if right <= left || bottom <= top {
            return None;
        }
        let mut total = [0u64; 3];
        let mut pixels = 0u64;
        for y in top..bottom {
            for x in left..right {
                let [r, g, b, _] = image.get_pixel(x as u32, y as u32).0;
                total[0] += u64::from(r);
                total[1] += u64::from(g);
                total[2] += u64::from(b);
                pixels += 1;
            }
        }
        Some(total.map(|value| value as f64 / pixels as f64 / 255.))
    }

    pub fn apply_context_average(&mut self, average: Color) {
        let colors = [
            self.colors[0],
            self.colors[1],
            self.colors[2],
            self.colors[3],
        ];
        let [bg1, bg2, fg1, fg2] = colors.map(|rgb| rgb.map(|channel| f64::from(channel) / 255.));
        let bg1_dist = distance(average, bg1);
        let bg2_dist = distance(average, bg2);
        let fg1_dist = distance(average, fg1);
        let fg2_dist = distance(average, fg2);
        if bg2_dist < bg1_dist && bg2_dist < fg1_dist && bg2_dist < fg2_dist {
            self.colors[0] = colors[1];
            self.colors[1] = colors[0];
        } else if fg1_dist < bg1_dist && fg1_dist < fg2_dist {
            self.colors[0] = colors[2];
            self.colors[1] = colors[3];
            self.colors[2] = colors[0];
            self.colors[3] = colors[1];
        } else if fg2_dist < bg1_dist {
            self.colors[0] = colors[3];
            self.colors[1] = colors[2];
            self.colors[2] = colors[0];
            self.colors[3] = colors[1];
        }
    }

    fn sample_pixels(
        width: u32,
        height: u32,
        icon: bool,
        pixel: impl Fn(u32, u32) -> [u8; 4],
    ) -> Option<Self> {
        let mut bins = [Bin::default(); 64];
        let mut total = Bin::default();
        let mut pixel_count = 1.;
        let mut edge_count = 1.;
        let mut luminance_sum = [0f32; 3];
        let mut luminance_count = 0u32;
        for row in 0..height {
            let edge_line = row == 0 || row + 1 == height;
            for col in 0..width {
                let [r, g, b, a] = pixel(col, row);
                if icon && a < 192 {
                    continue;
                }
                for (sum, channel) in luminance_sum.iter_mut().zip([r, g, b]) {
                    *sum += f32::from(channel) / 255.;
                }
                luminance_count += 1;
                let index = (r >> 6) << 4 | (g >> 6) << 2 | (b >> 6);
                bins[index as usize].add([r, g, b], u32::from(edge_line));
                total.add([r, g, b], 0);
            }
            if edge_line {
                edge_count += f64::from(width);
            } else {
                // libChameleon counts the leftmost and rightmost pixels separately,
                // including both increments when a one-pixel-wide image overlaps.
                for col in [0, width - 1] {
                    let [r, g, b, a] = pixel(col, row);
                    if icon && a < 192 {
                        continue;
                    }
                    let index = (r >> 6) << 4 | (g >> 6) << 2 | (b >> 6);
                    bins[index as usize].edges += 1;
                }
                edge_count += 2.;
            }
            pixel_count += f64::from(width);
        }
        if total.pixels == 0 {
            return None;
        }
        let mean = total.color();
        let luminance = {
            let count = luminance_count as f32;
            let [r, g, b] = luminance_sum.map(|sum| sum / count);
            0.299f32 * r + 0.587f32 * g + 0.114f32 * b
        };
        let mut chosen = [mean; 4];
        let mut used = [false; 64];
        let weights = if icon { ICON } else { IMAGE };
        for (slot, weights) in weights.iter().enumerate() {
            let mut best = 0.;
            let mut winner = None;
            for (i, bin) in bins.iter().enumerate() {
                if used[i] || bin.pixels == 0 || (slot == 2 && bin.edges == 0) {
                    continue;
                }
                let color = bin.color();
                let features = [
                    f64::from(bin.pixels) / pixel_count,
                    f64::from(bin.edges) / edge_count,
                    distance(color, chosen[0]),
                    distance(color, chosen[1]),
                    saturation(color),
                    contrast(color, chosen[0]) / 21.,
                ];
                let score = features
                    .iter()
                    .zip(weights)
                    .map(|(a, b)| a * b)
                    .sum::<f64>();
                if score > best {
                    best = score;
                    winner = Some(i);
                }
            }
            if let Some(i) = winner {
                chosen[slot] = bins[i].color();
                used[i] = true;
            } else if slot >= 2 {
                chosen[slot] = chosen[slot - 2];
            }
        }
        let [bg, mut fg, mut bg2, mut fg2] = chosen;
        if !icon {
            fg = readable(fg, bg, &bins);
            fg2 = readable(fg2, bg, &bins);
            if contrast(fg, bg2).min(contrast(fg2, bg2)) < 4. / 1.3 {
                bg2 = bg;
            }
        }
        let mut colors = [bg, bg2, fg, fg2, mean, bg, bg2, fg, fg2];
        colors[5..].sort_by(|a, b| yuv(*b)[0].total_cmp(&yuv(*a)[0]));
        Some(Self {
            colors: colors.map(|rgb| rgb.map(|c| (c * 255.) as u8)),
            luminance: f64::from(luminance),
        })
    }
}

#[derive(Clone, Copy)]
struct Contributor {
    n0: i32,
    n1: i32,
}

struct Filter {
    contributors: Vec<Contributor>,
    coefficients: Vec<Vec<f32>>,
    margin: i32,
}

fn box_kernel(x: f32, scale: f32) -> f32 {
    let half = scale / 2.;
    let t = 0.5 + half;
    let x = x.abs();
    if x >= t {
        0.
    } else {
        let r = 0.5 - half;
        if x <= r { 1. } else { (t - x) / scale }
    }
}

fn box_filter(input: usize, output: usize) -> Filter {
    let input = input as i32;
    let output = output as i32;
    let scale = output as f32 / input as f32;
    let support = 0.5 + scale / 2.;
    let coefficient_width = (support * 2.).ceil() as i32;
    let pixel_width = (support * 2. / scale).ceil() as i32;
    let margin = pixel_width / 2;
    let count = input + margin * 2;
    let radius = support / scale;
    let mut contributors = Vec::with_capacity(count as usize);
    let mut coefficients = vec![vec![0.; coefficient_width as usize]; count as usize];
    for index in 0..count {
        let center = (index - margin) as f32 + 0.5;
        let out_center = center * scale;
        let first = ((center - radius) * scale + 0.5).floor() as i32;
        let last = ((center + radius) * scale - 0.5).floor() as i32;
        for offset in 0..=last - first {
            let out_center_pixel = (offset + first) as f32 + 0.5;
            coefficients[index as usize][offset as usize] =
                box_kernel(out_center_pixel - out_center, scale) * scale;
        }
        let mut n1 = last;
        while n1 >= first && coefficients[index as usize][(n1 - first) as usize] == 0. {
            n1 -= 1;
        }
        contributors.push(Contributor { n0: first, n1 });
    }
    for out in 0..output {
        let mut total = 0.;
        for (index, contributor) in contributors.iter().enumerate() {
            if out >= contributor.n0 && out <= contributor.n1 {
                total += coefficients[index][(out - contributor.n0) as usize];
            } else if out < contributor.n0 {
                break;
            }
        }
        if total != 0. {
            let normalization = 1. / total;
            for (index, contributor) in contributors.iter().enumerate() {
                if out >= contributor.n0 && out <= contributor.n1 {
                    coefficients[index][(out - contributor.n0) as usize] *= normalization;
                } else if out < contributor.n0 {
                    break;
                }
            }
        }
    }
    for (contributor, coefficients) in contributors.iter_mut().zip(coefficients.iter_mut()) {
        let mut skip = 0;
        while skip < coefficient_width as usize && coefficients[skip] == 0. {
            skip += 1;
        }
        contributor.n0 += skip as i32;
        while contributor.n0 < 0 {
            contributor.n0 += 1;
            skip += 1;
        }
        let range = contributor.n1 - contributor.n0 + 1;
        let count = coefficient_width.min(range).max(0) as usize;
        for index in 0..count {
            if index + skip >= coefficient_width as usize {
                break;
            }
            coefficients[index] = coefficients[index + skip];
        }
        contributor.n1 = contributor.n1.min(output - 1);
    }
    Filter {
        contributors,
        coefficients,
        margin,
    }
}

fn resize_box(
    image: &RgbaImage,
    left: u32,
    top: u32,
    width: u32,
    height: u32,
    out_w: u32,
    out_h: u32,
) -> Vec<[u8; 4]> {
    let horizontal = (out_w != width).then(|| box_filter(width as usize, out_w as usize));
    let vertical = (out_h != height).then(|| box_filter(height as usize, out_h as usize));
    let mut output = vec![[0.; 4]; (out_w * out_h) as usize];
    let mut row = vec![[0.; 4]; out_w as usize];
    let vertical_count = vertical
        .as_ref()
        .map_or(height as i32, |filter| filter.contributors.len() as i32);
    let vertical_margin = vertical.as_ref().map_or(0, |filter| filter.margin);
    for y_index in 0..vertical_count {
        let in_y = (y_index - vertical_margin).clamp(0, height as i32 - 1) as u32;
        row.fill([0.; 4]);
        if let Some(filter) = &horizontal {
            for (x_index, contributor) in filter.contributors.iter().enumerate() {
                let in_x = (x_index as i32 - filter.margin).clamp(0, width as i32 - 1) as u32;
                let pixel = image.get_pixel(left + in_x, top + in_y).0;
                let pixel = pixel.map(|channel| f32::from(channel) / 255.);
                if contributor.n0 <= contributor.n1 {
                    for out_x in contributor.n0..=contributor.n1 {
                        let coefficient =
                            filter.coefficients[x_index][(out_x - contributor.n0) as usize];
                        let target = &mut row[out_x as usize];
                        for channel in 0..4 {
                            target[channel] += pixel[channel] * coefficient;
                        }
                    }
                }
            }
        } else {
            for x in 0..out_w {
                let pixel = image.get_pixel(left + x, top + in_y).0;
                row[x as usize] = pixel.map(|channel| f32::from(channel) / 255.);
            }
        }
        if let Some(filter) = &vertical {
            let contributor = filter.contributors[y_index as usize];
            if contributor.n0 <= contributor.n1 {
                for out_y in contributor.n0..=contributor.n1 {
                    let coefficient =
                        filter.coefficients[y_index as usize][(out_y - contributor.n0) as usize];
                    let start = (out_y as u32 * out_w) as usize;
                    for (target, source) in
                        output[start..start + out_w as usize].iter_mut().zip(&row)
                    {
                        for channel in 0..4 {
                            target[channel] += source[channel] * coefficient;
                        }
                    }
                }
            }
        } else {
            let start = (in_y * out_w) as usize;
            output[start..start + out_w as usize].copy_from_slice(&row);
        }
    }
    output
        .into_iter()
        .map(|pixel| pixel.map(|channel| ((channel * 255. + 0.5) as i32).clamp(0, 255) as u8))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fallback_matches_chameleon_defaults() {
        let palette = Palette::fallback([0x102030ff, 0xa0b0c0ff, 0x405060ff, 0xd0e0f0ff]);
        assert_eq!(
            palette.colors,
            [
                [0x10, 0x20, 0x30],
                [0x40, 0x50, 0x60],
                [0xA0, 0xB0, 0xC0],
                [0xD0, 0xE0, 0xF0],
                [0xFF; 3],
                [0x10, 0x20, 0x30],
                [0x40, 0x50, 0x60],
                [0xA0, 0xB0, 0xC0],
                [0xD0, 0xE0, 0xF0],
            ]
        );
        assert_eq!(palette.luminance, 1.);
    }

    #[test]
    fn context_average_swaps_pairs_in_chameleon_order() {
        let colors = [[10, 10, 10], [80, 80, 80], [200, 200, 200], [140, 140, 140]];
        let to_color = |rgb: [u8; 3]| rgb.map(|channel| f64::from(channel) / 255.);
        let palette = |rgb: [u8; 3]| {
            let mut palette = Palette {
                colors: [
                    colors[0], colors[1], colors[2], colors[3], [0; 3], [0; 3], [0; 3], [0; 3],
                    [0; 3],
                ],
                luminance: 0.5,
            };
            palette.apply_context_average(to_color(rgb));
            palette.colors
        };
        assert_eq!(
            palette([10, 10, 10])[..4],
            [colors[0], colors[1], colors[2], colors[3]]
        );
        assert_eq!(
            palette([80, 80, 80])[..4],
            [colors[1], colors[0], colors[2], colors[3]]
        );
        assert_eq!(
            palette([200, 200, 200])[..4],
            [colors[2], colors[3], colors[0], colors[1]]
        );
        assert_eq!(
            palette([140, 140, 140])[..4],
            [colors[3], colors[2], colors[0], colors[1]]
        );
        let mut dark = Palette {
            colors: [
                [200, 200, 200],
                [100, 100, 100],
                [250, 250, 250],
                [50, 50, 50],
                [0; 3],
                [0; 3],
                [0; 3],
                [0; 3],
                [0; 3],
            ],
            luminance: 0.5,
        };
        dark.apply_context_average([0.; 3]);
        assert_eq!(
            dark.colors[..4],
            [
                [50, 50, 50],
                [250, 250, 250],
                [200, 200, 200],
                [100, 100, 100],
            ]
        );
    }

    #[test]
    fn average_rect_uses_true_pixel_mean() {
        let image = RgbaImage::from_fn(2, 2, |x, y| {
            if x == 0 && y == 0 {
                image::Rgba([255, 0, 0, 255])
            } else {
                image::Rgba([0, 0, 0, 255])
            }
        });
        let average = Palette::average_rect(&image, [0, 0, 2, 2]).unwrap();
        assert!((average[0] - 0.25).abs() < 1e-12);
        assert_eq!(&average[1..], &[0., 0.]);
    }

    #[test]
    fn large_png_sampling_matches_chameleon_1_6_5() {
        let image = RgbaImage::from_fn(512, 300, |x, y| {
            let mut r = (x * 7 + y * 3) % 256;
            let mut g = (x * 13 + y * 5) % 256;
            let mut b = (x * 17 + y * 11) % 256;
            if (100..180).contains(&x) && (60..140).contains(&y) {
                (r, g, b) = (240, 30, 20);
            } else if (x / 32 + y / 32) % 2 == 0 {
                r = (r + 20).min(255);
                b = b.saturating_sub(15);
            }
            image::Rgba([r as u8, g as u8, b as u8, 255])
        });
        let palette = Palette::sample_rect(&image, [0, 0, 512, 300], false).unwrap();
        assert_eq!(palette.colors[0], [0x9E, 0x9F, 0x9E]);
        assert_eq!(palette.colors[1], [0x60, 0xDA, 0x9E]);
        assert_eq!(palette.colors[2], [0x61, 0x0D, 0x09]);
        assert_eq!(palette.colors[3], [0x26, 0x24, 0x24]);
        assert_eq!(palette.colors[4], [0x8D, 0x7B, 0x74]);
        assert_eq!(palette.colors[5], [0x60, 0xDA, 0x9E]);
        assert_eq!(palette.colors[8], [0x26, 0x24, 0x24]);
        assert!((palette.luminance - 0.50179).abs() < 0.00002);
    }

    #[test]
    fn transparent_icon_sampling_matches_chameleon_1_6_5() {
        let image = RgbaImage::from_fn(8, 8, |x, y| {
            let color = match (x, y) {
                (1..=2, 1..=2) => [255, 0, 0, 255],
                (3..=4, 3..=4) => [0, 0, 255, 255],
                (5..=6, 5..=6) => [0, 255, 0, 255],
                (7, 0) => [255, 255, 0, 192],
                (0, 7) => [128, 128, 128, 128],
                _ => [0, 0, 0, 0],
            };
            image::Rgba(color)
        });
        let palette = Palette::sample_rect(&image, [0, 0, 8, 8], true).unwrap();
        assert_eq!(palette.colors[0], [0, 0, 255]);
        assert_eq!(palette.colors[1], [0, 0, 255]);
        assert_eq!(palette.colors[2], [255, 255, 0]);
        assert_eq!(palette.colors[3], [255, 0, 0]);
        assert_eq!(palette.colors[4], [0x62, 0x62, 0x4E]);
        assert_eq!(palette.colors[5], [255, 255, 0]);
        assert_eq!(palette.colors[6], [255, 0, 0]);
        assert_eq!(palette.colors[7], [0, 0, 255]);
        assert_eq!(palette.colors[8], [0, 0, 255]);
        assert!((palette.luminance - 0.37585).abs() < 0.00001);
    }
}
