//! The colors of the window, taken from a rice's palette. Ported from Ricing Manager's `themeOf()`:
//! whatever the palette, text reads at 4.5:1 or better and the main text at 7:1.

/// Main text over the background.
pub const INK_CONTRAST: f64 = 7.0;
/// Any other text, and the accent.
pub const TEXT_CONTRAST: f64 = 4.5;

const BLACK: Color = Color(0, 0, 0);
const WHITE: Color = Color(255, 255, 255);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Color(pub u8, pub u8, pub u8);

impl Color {
    const fn hex(value: u32) -> Self {
        Self((value >> 16) as u8, (value >> 8) as u8, value as u8)
    }

    fn channels(self) -> [f64; 3] {
        [self.0, self.1, self.2].map(|v| f64::from(v) / 255.0)
    }

    fn luminance(self) -> f64 {
        let [r, g, b] = self.channels().map(|v| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) });
        0.2126 * r + 0.7152 * g + 0.0722 * b
    }

    /// 0 (a gray) to 1: how much color there is in it.
    fn chroma(self) -> f64 {
        let [r, g, b] = self.channels();
        r.max(g).max(b) - r.min(g).min(b)
    }

    /// Its place on the color wheel, in degrees.
    fn hue(self) -> f64 {
        let [r, g, b] = self.channels();
        let high = r.max(g).max(b);
        let span = high - r.min(g).min(b);
        if span <= 0.0 {
            return 0.0;
        }
        let sixth = if high == r {
            ((g - b) / span + 6.0) % 6.0
        } else if high == g {
            (b - r) / span + 2.0
        } else {
            (r - g) / span + 4.0
        };
        sixth * 60.0
    }

    fn hue_distance(self, other: Self) -> f64 {
        let apart = (self.hue() - other.hue()).abs();
        apart.min(360.0 - apart)
    }

    fn mixed(self, other: Self, part: f64) -> Self {
        let channel = |from: u8, to: u8| {
            (f64::from(from) + (f64::from(to) - f64::from(from)) * part).round().clamp(0.0, 255.0) as u8
        };
        Self(channel(self.0, other.0), channel(self.1, other.1), channel(self.2, other.2))
    }
}

pub fn contrast(a: Color, b: Color) -> f64 {
    let (a, b) = (a.luminance(), b.luminance());
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// `color` moved toward `toward` until it reads on every one of `grounds`.
fn readable(color: Color, toward: Color, grounds: &[Color], wanted: f64) -> Color {
    (0..=20)
        .map(|step| color.mixed(toward, f64::from(step) / 20.0))
        .find(|c| grounds.iter().all(|ground| contrast(*c, *ground) >= wanted))
        .unwrap_or(toward)
}

/// A rice, as far as the window cares: its palette and its mode.
#[derive(Debug, Clone, Copy)]
pub struct Rice {
    pub id: &'static str,
    pub name: &'static str,
    dark: bool,
    base: Color,
    surface: Color,
    text: Color,
    accent: Color,
    others: &'static [Color],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Look {
    pub dark: bool,
    pub background: Color,
    pub panel: Color,
    pub line: Color,
    pub ink: Color,
    pub dim: Color,
    pub accent: Color,
    pub on_accent: Color,
    pub accent2: Color,
    pub accent3: Color,
    pub alert: Color,
}

/// For who sees badly: nothing here is between black and white but what has to stand out.
pub const HIGH_CONTRAST: Look = Look {
    dark: true,
    background: BLACK,
    panel: Color::hex(0x161616),
    line: Color::hex(0xA8A8A8),
    ink: WHITE,
    dim: Color::hex(0xE4E4E4),
    accent: Color::hex(0xFFD500),
    on_accent: BLACK,
    accent2: Color::hex(0x4DE8FF),
    accent3: Color::hex(0x8CFF7A),
    alert: Color::hex(0xFF9A8F),
};

impl Rice {
    /// The rice with this id; the first one when there is none (a settings file from another version).
    pub fn find(id: &str) -> &'static Rice {
        RICES.iter().find(|rice| rice.id == id).unwrap_or(&RICES[0])
    }

    pub fn look(&self) -> Look {
        let strongest = if self.dark { WHITE } else { BLACK };
        let background = self.base;
        let ink = readable(self.text, strongest, &[background], INK_CONTRAST);

        let apart = contrast(self.surface, background);
        let panel = if apart > 1.02 && apart < 1.6 && contrast(self.surface, ink) >= TEXT_CONTRAST + 1.0 {
            self.surface
        } else if self.dark {
            background.mixed(ink, 0.07)
        } else {
            background.mixed(ink, 0.045)
        };

        let grounds = [background, panel];
        let ink = readable(ink, strongest, &grounds, INK_CONTRAST);
        let colored = |c: Color| readable(c, strongest, &grounds, TEXT_CONTRAST);
        let accent = colored(self.accent);
        let accent2 = colored(self.another(&[self.accent]));
        let accent3 = colored(self.another(&[self.accent, accent2]));

        let deep = accent.mixed(BLACK, 0.88);
        let pale = accent.mixed(WHITE, 0.94);
        Look {
            dark: self.dark,
            background,
            panel,
            line: panel.mixed(ink, if self.dark { 0.15 } else { 0.16 }),
            ink,
            dim: readable(ink.mixed(background, 0.36), ink, &grounds, TEXT_CONTRAST + 0.3),
            accent,
            on_accent: if contrast(deep, accent) >= contrast(pale, accent) { deep } else { pale },
            accent2,
            accent3,
            alert: colored(self.red()),
        }
    }

    /// The next color of the palette that is not one of `used` (nor a gray); without one, the accent turned.
    fn another(&self, used: &[Color]) -> Color {
        for apart in [40.0, 18.0] {
            let found =
                self.others.iter().find(|c| c.chroma() > 0.2 && used.iter().all(|u| u.hue_distance(**c) >= apart));
            if let Some(color) = found {
                return *color;
            }
        }
        let Color(r, g, b) = self.accent;
        if used.len() == 1 { Color(b, r, g) } else { Color(g, b, r) }
    }

    /// The palette's red; without one, a plain red.
    fn red(&self) -> Color {
        const RED: Color = Color::hex(0xE5484D);
        self.others.iter().copied().find(|c| c.chroma() > 0.35 && c.hue_distance(RED) < 16.0).unwrap_or(RED)
    }
}

const fn rice(
    id: &'static str,
    name: &'static str,
    dark: bool,
    [base, surface, text, accent]: [u32; 4],
    others: &'static [Color],
) -> Rice {
    Rice {
        id,
        name,
        dark,
        base: Color::hex(base),
        surface: Color::hex(surface),
        text: Color::hex(text),
        accent: Color::hex(accent),
        others,
    }
}

/// Ricing Manager's official rices. The first is what Navi wears until someone picks another.
pub const RICES: [Rice; 9] = [
    rice(
        "blink",
        "Blink",
        true,
        [0x0C0C0F, 0x1A1A20, 0xF2F2F6, 0xC9C9D6],
        &[Color::hex(0x8E93B8), Color::hex(0xE39AA8)],
    ),
    rice(
        "tokyo-midnight",
        "Tokyo Midnight",
        true,
        [0x1A1B26, 0x24283B, 0xC0CAF5, 0x7AA2F7],
        &[Color::hex(0xBB9AF7), Color::hex(0x7DCFFF), Color::hex(0xF7768E)],
    ),
    rice(
        "diva-stage",
        "Diva Stage",
        true,
        [0x0B1026, 0x161D3D, 0xE8FCFF, 0x2CD5C4],
        &[Color::hex(0xFF4FA3), Color::hex(0x7B5CFF)],
    ),
    rice(
        "mocha-kawaii",
        "Mocha Kawaii",
        true,
        [0x1E1E2E, 0x2A2B40, 0xCDD6F4, 0xF5C2E7],
        &[Color::hex(0xCBA6F7), Color::hex(0x94E2D5), Color::hex(0xFAB387)],
    ),
    rice(
        "ember-pulse",
        "Ember Pulse",
        true,
        [0x282828, 0x32302F, 0xEBDBB2, 0xFE8019],
        &[Color::hex(0xFABD2F), Color::hex(0xFB4934), Color::hex(0x8EC07C)],
    ),
    rice(
        "fjord-frost",
        "Fjord Frost",
        true,
        [0x2E3440, 0x3B4252, 0xECEFF4, 0x88C0D0],
        &[Color::hex(0x81A1C1), Color::hex(0xB48EAD), Color::hex(0xEBCB8B)],
    ),
    rice(
        "sakura-dawn",
        "Sakura Dawn",
        false,
        [0xFAF4ED, 0xFFFAF3, 0x575279, 0xB4637A],
        &[Color::hex(0xD7827E), Color::hex(0x907AA9), Color::hex(0x286983)],
    ),
    rice(
        "lilac-paper",
        "Lilac Paper",
        false,
        [0xF7F4FD, 0xFFFFFF, 0x3C3266, 0x7A56CF],
        &[Color::hex(0xC2508F), Color::hex(0xD9774A)],
    ),
    rice(
        "matcha-garden",
        "Matcha Garden",
        false,
        [0xF5F5E9, 0xFDFDF6, 0x36452B, 0x5B7F3A],
        &[Color::hex(0x93B265), Color::hex(0xB5673E), Color::hex(0x7C5A86)],
    ),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_rice_reads_well() {
        for rice in &RICES {
            let look = rice.look();
            for ground in [look.background, look.panel] {
                assert!(contrast(look.ink, ground) >= INK_CONTRAST, "{}: ink", rice.id);
                for (what, color) in [
                    ("dim", look.dim),
                    ("accent", look.accent),
                    ("accent2", look.accent2),
                    ("accent3", look.accent3),
                    ("alert", look.alert),
                ] {
                    assert!(contrast(color, ground) >= TEXT_CONTRAST, "{}: {what}", rice.id);
                }
            }
            assert!(contrast(look.on_accent, look.accent) >= TEXT_CONTRAST, "{}: on accent", rice.id);
            assert_ne!(look.panel, look.background, "{}: the panel is seen", rice.id);
        }
    }

    #[test]
    fn high_contrast_is_what_it_says() {
        let look = HIGH_CONTRAST;
        for ground in [look.background, look.panel] {
            assert!(contrast(look.ink, ground) >= 15.0 && contrast(look.dim, ground) >= 12.0);
            for color in [look.accent, look.accent2, look.accent3, look.alert, look.line] {
                assert!(contrast(color, ground) >= INK_CONTRAST, "{color:?}");
            }
        }
        assert!(contrast(look.on_accent, look.accent) >= 12.0);
    }

    #[test]
    fn a_palette_that_reads_is_kept_as_it_is() {
        let look = Rice::find("tokyo-midnight").look();
        assert_eq!(look.background, Color::hex(0x1A1B26));
        assert_eq!(look.panel, Color::hex(0x24283B));
        assert_eq!(look.accent, Color::hex(0x7AA2F7));
        assert_eq!(look.alert, Color::hex(0xF7768E));
    }

    #[test]
    fn an_unknown_rice_is_the_first_one() {
        assert_eq!(Rice::find("does-not-exist").id, RICES[0].id);
    }
}
