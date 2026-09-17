//! Theme palette resolution. The bridge bootstrap ships every palette as
//! `{key: "rgb(r,g,b)" | "ansi:name"}` (theme.ts values); this module parses
//! them into iocraft colors and answers lookups by semantic name.

use iocraft::prelude::Color;
use std::collections::HashMap;

/// Parse one wire color value: `rgb(r,g,b)`, `ansi:<name>`, or a bare name.
/// Unknown values yield `None` so callers fall back to no-color.
pub fn parse_color(value: &str) -> Option<Color> {
    let v = value.trim();
    if let Some(inner) = v.strip_prefix("rgb(").and_then(|s| s.strip_suffix(')')) {
        let mut parts = inner.split(',').map(|p| p.trim().parse::<u8>());
        let (Ok(r), Ok(g), Ok(b)) = (parts.next()?, parts.next()?, parts.next()?) else {
            return None;
        };
        return Some(Color::Rgb { r, g, b });
    }
    named_color(v.strip_prefix("ansi:").unwrap_or(v))
}

fn named_color(name: &str) -> Option<Color> {
    Some(match name.to_ascii_lowercase().as_str() {
        "black" => Color::Black,
        "red" => Color::Red,
        "darkred" => Color::DarkRed,
        "green" => Color::Green,
        "darkgreen" => Color::DarkGreen,
        "yellow" => Color::Yellow,
        "darkyellow" => Color::DarkYellow,
        "blue" => Color::Blue,
        "darkblue" => Color::DarkBlue,
        "magenta" => Color::Magenta,
        "darkmagenta" => Color::DarkMagenta,
        "cyan" => Color::Cyan,
        "darkcyan" => Color::DarkCyan,
        "white" => Color::White,
        "grey" | "gray" => Color::Grey,
        "darkgrey" | "darkgray" => Color::DarkGrey,
        _ => return None,
    })
}

/// One resolved palette — the wire `{key: color}` map plus the theme name.
#[derive(Debug, Clone, Default)]
pub struct Palette {
    colors: HashMap<String, Color>,
}

impl Palette {
    pub fn from_wire(wire: &HashMap<String, String>) -> Self {
        let colors = wire
            .iter()
            .filter_map(|(key, value)| parse_color(value).map(|c| (key.clone(), c)))
            .collect();
        Self { colors }
    }

    /// Look up a semantic color; `None` means "default terminal color".
    pub fn get(&self, key: &str) -> Option<Color> {
        self.colors.get(key).copied()
    }

    /// Parse a wire `rgb(...)` color to an `(r,g,b)` triple for shimmer math.
    pub fn rgb(&self, key: &str) -> Option<(u8, u8, u8)> {
        match self.get(key)? {
            Color::Rgb { r, g, b } => Some((r, g, b)),
            _ => None,
        }
    }
}

/// All shipped palettes + the active theme name. `themeForced`/`themeName`
/// arrive resolved bridge-side (env > persisted pref); when the bridge
/// reports `themeForced: null` the startup OSC 11 probe already happened
/// Rust-side and `name` carries the detected pick.
#[derive(Debug, Clone, Default)]
pub struct Themes {
    pub name: String,
    pub palettes: HashMap<String, Palette>,
}

impl Themes {
    pub fn active(&self) -> Palette {
        self.palettes
            .get(&self.name)
            .cloned()
            .or_else(|| self.palettes.get("dark").cloned())
            .unwrap_or_default()
    }

    /// Hot-swap (the `ui/theme` notification carries the resolved palette).
    pub fn set_active(&mut self, name: String, palette: HashMap<String, String>) {
        self.palettes
            .insert(name.clone(), Palette::from_wire(&palette));
        self.name = name;
    }
}
