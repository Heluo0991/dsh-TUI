//! Static art/animation assets ported verbatim from the Ink frontend:
//! the 33×33 CuteDeepSeek sprite (CuteDeepSeek.tsx), the Messages-font
//! `DEEPSEEK`/`HARNESS` cell tables (bigfont.ts), the working-activity frame
//! presets (activityFrames.ts), the spinner glyph cycle (SpinnerGlyph.tsx),
//! and the header blue-white ladder (shimmer.ts). The wire carries none of
//! this — it is brand art, not state.

/// Sprite palette (CuteDeepSeek.tsx PALETTE).
pub const PALETTE: &[(&str, (u8, u8, u8))] = &[
    ("1", (99, 123, 187)),
    ("2", (31, 30, 52)),
    ("3", (251, 249, 250)),
    ("4", (49, 54, 104)),
    ("5", (252, 232, 218)),
    ("6", (59, 73, 141)),
    ("7", (39, 40, 72)),
    ("8", (84, 84, 130)),
    ("9", (144, 175, 219)),
    ("A", (78, 98, 167)),
    ("B", (169, 164, 196)),
    ("C", (235, 172, 178)),
    ("D", (240, 196, 194)),
    ("E", (95, 162, 215)),
    ("F", (197, 193, 217)),
    ("G", (218, 214, 230)),
    ("H", (224, 222, 232)),
    ("I", (57, 114, 187)),
    ("J", (70, 133, 199)),
    ("K", (106, 104, 151)),
];

/// 33×33 pixel sprite (`.` transparent) — do not resample.
pub const SPRITE: &[&str] = &[
    ".................................",
    ".................................",
    "........222....222...............",
    ".......4AAA22.23332.22...........",
    "......61..23323333323322.........",
    "......6..23333B333B333332........",
    "........23334411111443332........",
    ".......23F3411111111143F32.......",
    "......233341111111111143332......",
    ".....23334111111111111143332.....",
    ".....23341111111111111114332.....",
    ".....73341911191119111914332.....",
    "....23G41191119991111991A4G32....",
    "....233411116111111611914E2I2....",
    "....2F341116D111116D61114EIE2....",
    ".....77411165611116556114E2J2....",
    "....28841165556161555D6117487....",
    "...2888411422256565222411A4887...",
    "..788884117573555553757116K8882..",
    ".2888.H4112577555557752116G.8882.",
    "..2...246155115555511551162...2..",
    "...22246411CC55C5C55CC11464222...",
    "......76661AD555C555DA16664......",
    ".....21661A77222D22227A16612.....",
    "....211661147324J423241166112....",
    "....212611643342D243346116212....",
    ".....2.61142438H3H83774116.2.....",
    ".......71142423BBB32424117.......",
    "........44257333B33375247........",
    "...........24433333442...........",
    "............244444442............",
    ".............2B222B2.............",
    ".................................",
];

/// One Messages-font row: the glyph text plus per-cell style keys
/// (0 = white ink, 1 = grey bg, 2 = cyan bg, 3 = grey ink, 4 = dark ink).
pub struct MessagesRow {
    pub text: &'static str,
    pub styles: &'static str,
}

/// The two brand words exactly as rendered by `bangen/111.html`.
pub const MESSAGES_DEEPSEEK: &[MessagesRow] = &[
    MessagesRow {
        text: "▀██▀▀█▀▄  ▀██▀▀▀█▄ ▀██▀▀▀█▄ ▀██▀▀▀█▄ ▄▄▄▀▀█▄ ▀██▀▀▀█▄ ▀██▀▀▀█▄ ▀██▀  ▄▄ ",
        styles: "100110203310011100310011100310011100340011003100111003100111003100133403",
    },
    MessagesRow {
        text: "▓██  ▀▀██ ▓██  ▀▀▀ ▓██  ▀▀▀ ▓██ ▄▄█▀ ██▀ ▀▀▀ ▓██  ▀▀▀ ▓██  ▀▀▀ ▓██ ▄▄█▀ ",
        styles: "400333100340033433340033433340034001300334333400334333400334333400340013",
    },
    MessagesRow {
        text: "▒██   ▓██ ▒█▄▀▀    ▒█▄▀▀    ▒█▄▀▀▀▀  ▀▀█▄▄▄  ▒█▄▀▀    ▒█▄▀▀    ▒█▀▄█▀▀  ",
        styles: "400333400340211333340211333340211133331000033402113333402113333402001333",
    },
    MessagesRow {
        text: "░██  ▄▄██ ░██      ░██      ░██       ▀▀▀▀▄█ ░██      ░██      ░██▀▀█▄  ",
        styles: "400334000340033333340033333340033333334331203400333333400333333400310033",
    },
    MessagesRow {
        text: "▄██▄▄██▀▀ ▄██▄▄▄█▀ ▄██▄▄▄█▀ ▄██▄     ██▄▄▄█▀ ▄██▄▄▄█▀ ▄██▄▄▄█▀ ▄██▄▄▄██▄",
        styles: "000000013300000001300000001300003333300000013000000013000000013000041000",
    },
    MessagesRow {
        text: "▀▀▀▀▀▀▀   ▀▀▀▀▀▀▀  ▀▀▀▀▀▀▀  ▀▀▀▀     ▀▀▀▀▀▀  ▀▀▀▀▀▀▀  ▀▀▀▀▀▀▀  ▀▀▀▀▀▀▀▀▀",
        styles: "333333333333333333333333333333333333333333333333333333333333333333343333",
    },
];

pub const MESSAGES_HARNESS: &[MessagesRow] = &[
    MessagesRow {
        text: "▀██▀▒▀██▀     ▄▄█▄    ▀██▀▀██▄    ▄    ▓▀█▀ ▀██▀▀▀█▄ ▄▄▄▀▀█▄ ▄▄▄▀▀█▄",
        styles: "10014100133333400033331001100033330333341013100111003400110034001100",
    },
    MessagesRow {
        text: "▓██  ▓██     ▓█▄▀█▄   ▓██ ▒▐█▀   ░▄█▄   ▒█  ▓██  ▀▀▀ ██▀ ▀▀▀ ██▀ ▀▀▀",
        styles: "40033400333334021003334003400133342003334033400334333003343330033433",
    },
    MessagesRow {
        text: "▒█▄▀▀▀██    ▒██▀█▀█   ▒██▄▄█▀    ▒█▀▀█▄ ░█  ▒█▄▀▀    ▀▀█▄▄▄  ▀▀█▄▄▄ ",
        styles: "40211100333340034103334000001333340310034033402113333310000333100003",
    },
    MessagesRow {
        text: "░██  ▒██   ░██▀▀▀▀██  ░██▀▀▄█▄   ░█ ▀▀▀█▄█  ░██       ▀▀▀▀▄█  ▀▀▀▀▄█",
        styles: "40033400333400111100334003120033340343100033400333333343312033433120",
    },
    MessagesRow {
        text: "▄██▄▄▄██▄ ▄██▄▄ ▄▄██▄ ▄██▄▀▀▀██▄ ▄█▄  ▀▀▀█  ▄██▄▄▄█▀ ██▄▄▄█▀ ██▄▄▄█▀",
        styles: "00004000030001034000030000431000300033431033000000013000000130000001",
    },
    MessagesRow {
        text: "▀▀▀▀▀▀▀▀▀ ▀▀▀▀▀ ▀▀▀▀  ▀▀▀▀  ▀▀▀▀ ▀▀▀    ▀▀  ▀▀▀▀▀▀▀  ▀▀▀▀▀▀▀  ▀▀▀▀▀▀ ",
        styles: "33334333333333334333333333334333333333334333333333333333333333333333",
    },
];

/// Messages palette: white ink, grey shading, dark shade, cyan accent
/// (independent of the TUI theme — bigfont.ts keeps the source colors).
pub const MESSAGES_WHITE: (u8, u8, u8) = (255, 255, 255);
pub const MESSAGES_GREY: (u8, u8, u8) = (170, 170, 170);
pub const MESSAGES_DARK: (u8, u8, u8) = (85, 85, 85);
pub const MESSAGES_CYAN: (u8, u8, u8) = (0, 170, 170);

pub const MESSAGES_CONVERGE_MS: f64 = 1_600.0;
pub const MESSAGES_FOCUS_MS: f64 = 350.0;
pub const MESSAGES_RIPPLE_MS: f64 = 1_000.0;
pub const SWEEP_WINDOW: f64 = 8.0;

/// Header blue-white ladder (shimmer.ts).
pub const BRAND: (u8, u8, u8) = (77, 107, 254);
pub const ICE: (u8, u8, u8) = (147, 190, 255);
pub const FLASH: (u8, u8, u8) = (198, 216, 248);

/// The `·✢*✶✻✽` spinner cycle (SpinnerGlyph's forward+backward frames).
pub const SPINNER_FRAMES: &[&str] = &[
    "·",
    "✢\u{FE0E}",
    "*",
    "✶\u{FE0E}",
    "✻\u{FE0E}",
    "✽\u{FE0E}",
    "✻\u{FE0E}",
    "✶\u{FE0E}",
    "*",
    "✢\u{FE0E}",
];

/// One working-activity preset (activityFrames.ts FRAME_PRESETS).
pub struct FramePreset {
    pub frames: &'static [&'static str],
    pub interval_ms: u64,
}

/// All presets, keyed by name (verbatim port — the `/activity` picker lists them).
pub fn frame_preset(name: &str) -> Option<FramePreset> {
    let preset = match name {
        "claude" => FramePreset {
            frames: &[
                "·",
                "✢\u{FE0E}",
                "*",
                "✶\u{FE0E}",
                "✻\u{FE0E}",
                "✽\u{FE0E}",
                "✻\u{FE0E}",
                "✶\u{FE0E}",
                "*",
                "✢\u{FE0E}",
            ],
            interval_ms: 150,
        },
        "star2" => FramePreset {
            frames: &[
                "✶\u{FE0E}",
                "✸\u{FE0E}",
                "✹\u{FE0E}",
                "✺\u{FE0E}",
                "✹\u{FE0E}",
                "✷\u{FE0E}",
            ],
            interval_ms: 140,
        },
        "sand" => FramePreset {
            frames: &[
                "⠁", "⠂", "⠄", "⡀", "⡈", "⡐", "⡠", "⣀", "⣁", "⣂", "⣄", "⣌", "⣔", "⣤", "⣥", "⣦",
                "⣮", "⣶", "⣷", "⣿", "⡿", "⠿", "⢟", "⠟", "⡛", "⠛", "⠫", "⢋", "⠋", "⠍", "⡉", "⠉",
                "⠑", "⠡", "⢁",
            ],
            interval_ms: 120,
        },
        "triangle" => FramePreset {
            frames: &["◢", "◣", "◤", "◥"],
            interval_ms: 180,
        },
        "box" => FramePreset {
            frames: &["▖", "▘", "▝", "▗"],
            interval_ms: 180,
        },
        "box2" => FramePreset {
            frames: &["▌", "▀", "▐", "▄"],
            interval_ms: 180,
        },
        "corners" => FramePreset {
            frames: &["◰", "◳", "◲", "◱"],
            interval_ms: 190,
        },
        "point" => FramePreset {
            frames: &["∙∙∙", "●∙∙", "∙●∙", "∙∙●", "∙∙∙"],
            interval_ms: 190,
        },
        "layer" => FramePreset {
            frames: &["-", "=", "≡"],
            interval_ms: 220,
        },
        "flip" => FramePreset {
            frames: &["_", "_", "-", "`", "`", "'", "´", "-", "_", "_", "_"],
            interval_ms: 140,
        },
        "aesthetic" => FramePreset {
            frames: &[
                "▰▱▱▱▱▱▱",
                "▰▰▱▱▱▱▱",
                "▰▰▰▱▱▱▱",
                "▰▰▰▰▱▱▱",
                "▰▰▰▰▰▱▱",
                "▰▰▰▰▰▰▱",
                "▰▰▰▰▰▰▰",
                "▰▱▱▱▱▱▱",
            ],
            interval_ms: 140,
        },
        "hamburger" => FramePreset {
            frames: &["☱", "☲", "☴"],
            interval_ms: 220,
        },
        "moon" => FramePreset {
            frames: &["◐", "◓", "◑", "◒"],
            interval_ms: 240,
        },
        "comet" => FramePreset {
            frames: &[
                "●    ", " ●   ", "  ●  ", "   ● ", "    ●", "   ● ", "  ●  ", " ●   ",
            ],
            interval_ms: 160,
        },
        "breathe" => FramePreset {
            frames: &["▁", "▃", "▅", "▇", "▅", "▃"],
            interval_ms: 210,
        },
        "dots" => FramePreset {
            frames: &["⣾", "⣷", "⣯", "⣟", "⡿", "⢿", "⣻", "⣽"],
            interval_ms: 140,
        },
        "arrow" => FramePreset {
            frames: &["←", "↖", "↑", "↗", "→", "↘", "↓", "↙"],
            interval_ms: 160,
        },
        "spark" => FramePreset {
            frames: &["·", "∘", "°", "✧", "°", "∘"],
            interval_ms: 240,
        },
        "bar" => FramePreset {
            frames: &[
                "▏", "▎", "▍", "▌", "▋", "▊", "▉", "█", "▉", "▊", "▋", "▌", "▍", "▎",
            ],
            interval_ms: 120,
        },
        "braille" => FramePreset {
            frames: &["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"],
            interval_ms: 120,
        },
        "arc" => FramePreset {
            frames: &["◜", "◠", "◝", "◞", "◡", "◟"],
            interval_ms: 160,
        },
        "circle" => FramePreset {
            frames: &["◴", "◷", "◶", "◵"],
            interval_ms: 190,
        },
        "grow" => FramePreset {
            frames: &[".", "o", "O", "0", "O", "o"],
            interval_ms: 210,
        },
        "noise" => FramePreset {
            frames: &["▓", "▒", "░", "▒"],
            interval_ms: 160,
        },
        "bounce" => FramePreset {
            frames: &["⠁", "⠂", "⠄", "⡀", "⢀", "⠠", "⠐", "⠈"],
            interval_ms: 140,
        },
        "rainbow" => FramePreset {
            frames: &[
                "▁", "▂", "▃", "▄", "▅", "▆", "▇", "█", "▇", "▆", "▅", "▄", "▃", "▂",
            ],
            interval_ms: 120,
        },
        "dqpb" => FramePreset {
            frames: &["d", "q", "p", "b"],
            interval_ms: 210,
        },
        "toggle" => FramePreset {
            frames: &["⊶", "⊷"],
            interval_ms: 300,
        },
        _ => return None,
    };
    Some(preset)
}

/// The pi extension's default preset (activityFrames.ts DEFAULT_PRESET).
pub const DEFAULT_PRESET: &str = "moon";

/// Every selectable preset name, `random` first (the picker order).
pub const PRESET_NAMES: &[&str] = &[
    "random",
    "claude",
    "star2",
    "sand",
    "triangle",
    "box",
    "box2",
    "corners",
    "point",
    "layer",
    "flip",
    "aesthetic",
    "hamburger",
    "moon",
    "comet",
    "breathe",
    "dots",
    "arrow",
    "spark",
    "bar",
    "braille",
    "arc",
    "circle",
    "grow",
    "noise",
    "bounce",
    "rainbow",
    "dqpb",
    "toggle",
];

/// Resolve a preset name; `random` picks one via `seed` (resolve once per
/// turn and hold it — mirrors resolvePreset's once-per-process pick).
pub fn resolve_preset(name: Option<&str>, seed: usize) -> FramePreset {
    match name {
        Some("random") => {
            let names: Vec<&str> = PRESET_NAMES
                .iter()
                .copied()
                .filter(|n| *n != "random")
                .collect();
            frame_preset(names[seed % names.len()]).unwrap()
        }
        Some(n) => frame_preset(n).unwrap_or_else(|| frame_preset(DEFAULT_PRESET).unwrap()),
        None => frame_preset(DEFAULT_PRESET).unwrap(),
    }
}
