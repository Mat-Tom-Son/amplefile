//! The guided accent solver used for a file window, Chat and Connected Folder.
#[derive(Debug, Clone, Copy)]
pub struct AccentRoles {
    pub text: u32,
    pub soft: u32,
    pub solid: u32,
    pub on_solid: u32,
    pub focus: u32,
    pub on_chosen: u32,
}
impl AccentRoles {
    fn meets_contrast_targets(self, surface: u32) -> bool {
        foreground(self.text, surface, 4.5, 75.)
            && foreground(self.text, self.soft, 4.5, 75.)
            && foreground(self.focus, surface, 3., 45.)
            && foreground(self.on_solid, self.solid, 4.5, 75.)
    }
}

pub fn connected_folder_accent_meets_contrast_targets(color: u32) -> bool {
    // The release audits the folder accent on both default appearance grounds.
    [(0xffffff, true), (0x171a21, false)]
        .into_iter()
        .all(|(surface, light)| {
            // The folder artwork uses the chosen accent directly.
            wcag(color, surface) >= 1.5
                && resolve_accent_roles(color, surface, light).meets_contrast_targets(surface)
        })
}

fn channels(c: u32) -> [f64; 3] {
    [16, 8, 0].map(|s| f64::from((c >> s) & 255) / 255.)
}
fn pack(c: [f64; 3]) -> u32 {
    c.into_iter().fold(0, |word, v| {
        word << 8 | (v.clamp(0., 1.) * 255.).round() as u32
    })
}
pub fn mix_color(f: u32, b: u32, a: f64) -> u32 {
    let fg = channels(f);
    let bg = channels(b);
    pack(std::array::from_fn(|i| fg[i] * a + bg[i] * (1. - a)))
}
fn linear(x: f64) -> f64 {
    if x <= 0.04045 {
        x / 12.92
    } else {
        ((x + 0.055) / 1.055).powf(2.4)
    }
}
fn wcag(a: u32, b: u32) -> f64 {
    let lum = |c| {
        let [r, g, b] = channels(c).map(linear);
        0.2126 * r + 0.7152 * g + 0.0722 * b
    };
    let (a, b) = (lum(a), lum(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}
fn apca(a: u32, b: u32) -> f64 {
    let lum = |c| {
        let [r, g, b] = channels(c).map(|x| x.powf(2.4));
        let y = 0.2126729 * r + 0.7151522 * g + 0.072175 * b;
        if y < 0.022 {
            y + (0.022 - y).powf(1.414)
        } else {
            y
        }
    };
    let (t, b) = (lum(a), lum(b));
    if (b - t).abs() < 0.0005 {
        return 0.;
    }
    if b > t {
        let d = (b.powf(0.56) - t.powf(0.57)) * 1.14;
        if d < 0.1 { 0. } else { (d - 0.027) * 100. }
    } else {
        let d = (b.powf(0.65) - t.powf(0.62)) * 1.14;
        if d > -0.1 { 0. } else { (-d - 0.027) * 100. }
    }
}
struct Identity {
    l: f64,
    chroma: f64,
    cos: f64,
    sin: f64,
}
impl Identity {
    fn new(c: u32) -> Self {
        let [r, g, b] = channels(c).map(linear);
        let l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt();
        let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt();
        let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt();
        let a = 1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s;
        let b = 0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s;
        let chroma = a.hypot(b);
        let hue = if chroma < 0.000001 {
            0.
        } else {
            ((b.atan2(a).to_degrees() + 360.) % 360. * 10000.).round() / 10000.
        };
        let (sin, cos) = hue.to_radians().sin_cos();
        Self {
            l: 0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s,
            chroma: (chroma * 1e6).round() / 1e6,
            cos,
            sin,
        }
    }
    fn color(&self, l: f64) -> u32 {
        let convert = |c: f64| -> [f64; 3] {
            let a = c * self.cos;
            let b = c * self.sin;
            let x = (l + 0.3963377774 * a + 0.2158037573 * b).powi(3);
            let y = (l - 0.1055613458 * a - 0.0638541728 * b).powi(3);
            let z = (l - 0.0894841775 * a - 1.291485548 * b).powi(3);
            [
                4.0767416621 * x - 3.3077115913 * y + 0.2309699292 * z,
                -1.2684380046 * x + 2.6097574011 * y - 0.3413193965 * z,
                -0.0041960863 * x - 0.7034186147 * y + 1.707614701 * z,
            ]
            .map(|v| {
                if v <= 0.0031308 {
                    12.92 * v
                } else {
                    1.055 * v.powf(1. / 2.4) - 0.055
                }
            })
        };
        let mut best = convert(0.);
        let (mut low, mut high) = (0., self.chroma);
        for _ in 0..22 {
            let c = (low + high) / 2.;
            let n = convert(c);
            if n.iter().all(|x| (-0.000001..=1.000001).contains(x)) {
                low = c;
                best = n;
            } else {
                high = c;
            }
        }
        pack(best)
    }
}
fn foreground(c: u32, bg: u32, w: f64, a: f64) -> bool {
    wcag(c, bg) + 1e-6 >= w && apca(c, bg) + 1e-6 >= a
}
pub fn resolve_accent_roles(chosen: u32, surface: u32, light: bool) -> AccentRoles {
    let id = Identity::new(chosen);
    let dir = if light { -1. } else { 1. };
    let initial = if light {
        chosen
    } else {
        id.color(id.l.max(0.64))
    };
    let pick = |bg| {
        [0xffffff, 0x182846]
            .into_iter()
            .filter(|&c| foreground(c, bg, 4.5, 75.))
            .max_by(|&a, &b| {
                let score = |c| (wcag(c, bg) / 4.5).min(apca(c, bg) / 75.);
                score(a).total_cmp(&score(b))
            })
    };
    let l = Identity::new(initial).l;
    let (solid, on_solid) = (0..=250)
        .find_map(|n| {
            let c = if n == 0 {
                initial
            } else {
                id.color((l + dir * f64::from(n) * 0.002).clamp(0.02, 0.98))
            };
            pick(c).map(|on| (c, on))
        })
        .unwrap_or((
            initial,
            if wcag(0xffffff, initial) >= wcag(0x182846, initial) {
                0xffffff
            } else {
                0x182846
            },
        ));
    let soft = mix_color(solid, surface, 0.13);
    let solve = |grounds: &[u32], w, a| {
        let start = id.l.clamp(0.01, 0.99);
        let mut best = initial;
        for n in 0..=500 {
            let x = (start + dir * f64::from(n) * 0.002).clamp(0.01, 0.99);
            best = id.color(x);
            if grounds.iter().all(|&bg| foreground(best, bg, w, a))
                || (light && x <= 0.01)
                || (!light && x >= 0.99)
            {
                break;
            }
        }
        best
    };
    AccentRoles {
        text: solve(&[surface, soft], 4.5, 75.),
        focus: solve(&[surface], 3., 45.),
        solid,
        soft,
        on_solid,
        on_chosen: if wcag(0xffffff, chosen) >= wcag(0x1d1d1f, chosen) {
            0xffffff
        } else {
            0x1d1d1f
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_folder_accent_is_distinguishable_on_both_appearance_grounds() {
        for color in [0xffffff, 0xf5f6f8, 0x000000, 0x171a21] {
            assert!(
                !connected_folder_accent_meets_contrast_targets(color),
                "#{color:06x}"
            );
        }
        for color in [0x0a64d6, 0x9754b2, 0xf43f5e] {
            assert!(
                connected_folder_accent_meets_contrast_targets(color),
                "#{color:06x}"
            );
        }
    }
}
