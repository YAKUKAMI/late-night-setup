//! Colours run from 0 to 1 per channel.
pub type Rgb = [f32; 3];

pub const DEFAULT: [Rgb; 2] = [[0.804, 0.333, 0.922], [0.333, 0.196, 1.0]];
pub const WHITE: Rgb = [1.0; 3];

pub fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

pub fn to_hsl([r, g, b]: Rgb) -> [f32; 3] {
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let (d, l) = (max - min, (max + min) / 2.0);
    if d == 0.0 {
        return [0.0, 0.0, l];
    }
    let h = if max == r {
        ((g - b) / d + 6.0) % 6.0
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    [h * 60.0, d / (1.0 - (2.0 * l - 1.0).abs()), l]
}

pub fn from_hsl(h: f32, s: f32, l: f32) -> Rgb {
    [0.0, 8.0, 4.0].map(|n: f32| {
        let k = (n + h / 30.0).rem_euclid(12.0);
        l - s * l.min(1.0 - l) * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0)
    })
}

/// Two strongest hues of a 48 x 48 cover, brightened enough to read as light.
pub fn of_cover(pixels: &[Rgb]) -> Option<[Rgb; 2]> {
    let mut hues = [0f32; 24];
    for &pixel in pixels {
        let [h, s, l] = to_hsl(pixel);
        if s > 0.25 && l > 0.05 && l < 0.92 {
            hues[(h / 15.0) as usize % 24] += s * (1.0 - (2.0 * l - 1.0).abs());
        }
    }
    let strongest = |hues: &[f32; 24]| (0..24).rev().max_by(|&a, &b| hues[a].total_cmp(&hues[b])).unwrap_or(0);
    let first = strongest(&hues);
    if hues[first] < 5.0 {
        return None;
    }
    let others = std::array::from_fn(|i| {
        let gap = i.abs_diff(first).min(24 - i.abs_diff(first));
        if gap >= 2 { hues[i] } else { 0.0 }
    });
    let best = strongest(&others);
    let second = if others[best] > hues[first] * 0.08 { best } else { (first + 22) % 24 };
    Some([from_hsl(first as f32 * 15.0 + 7.0, 0.95, 0.62), from_hsl(second as f32 * 15.0 + 7.0, 0.95, 0.56)])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hsl_round_trips() {
        for color in [[0.8, 0.3, 0.1], [0.1, 0.9, 0.4], [0.2, 0.2, 0.7]] {
            let [h, s, l] = to_hsl(color);
            for (a, b) in from_hsl(h, s, l).iter().zip(color) {
                assert!((a - b).abs() < 1e-4);
            }
        }
    }

    #[test]
    fn a_cover_gives_its_two_main_hues_and_a_grey_one_gives_none() {
        let mut pixels = vec![[0.8, 0.1, 0.1]; 1500];
        pixels.extend(vec![[0.1, 0.2, 0.8]; 804]);
        let [first, second] = of_cover(&pixels).unwrap();
        assert!(first[0] > first[2] && second[2] > second[0]);
        assert!(of_cover(&[[0.5; 3]; 2304]).is_none());
    }
}
