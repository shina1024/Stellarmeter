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
    fn add(&mut self, rgb: [u8; 3], edge: bool) {
        for (total, channel) in self.rgb.iter_mut().zip(rgb) {
            *total += u64::from(channel);
        }
        self.pixels += 1;
        self.edges += u32::from(edge);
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
        let mut colors = [[0; 3]; 9];
        for (out, rgba) in colors.iter_mut().zip([bg, bg2, fg, fg2]) {
            out.copy_from_slice(&rgba.to_be_bytes()[..3]);
        }
        Self {
            colors,
            luminance: 0.,
        }
    }

    pub fn sample(image: &RgbaImage, crop: [u32; 4], icon: bool) -> Option<Self> {
        let [x, y, w, h] = crop;
        let right = x.saturating_add(w).min(image.width());
        let bottom = y.saturating_add(h).min(image.height());
        if right <= x || bottom <= y {
            return None;
        }
        let mut bins = [Bin::default(); 64];
        let mut total = Bin::default();
        for row in y..bottom {
            for col in x..right {
                let [r, g, b, a] = image.get_pixel(col, row).0;
                if icon && a < 192 {
                    continue;
                }
                let edge = row == y || row + 1 == bottom || col == x || col + 1 == right;
                let index = (r >> 6) << 4 | (g >> 6) << 2 | (b >> 6);
                bins[index as usize].add([r, g, b], edge);
                total.add([r, g, b], edge);
            }
        }
        if total.pixels == 0 {
            return None;
        }
        let mean = total.color();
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
                    f64::from(bin.pixels) / f64::from(total.pixels),
                    f64::from(bin.edges) / f64::from(total.edges.max(1)),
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
            luminance: yuv(mean)[0],
        })
    }
}
