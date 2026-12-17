use crate::{ALL_ROLES, Color, Palette, Role::*};

pub const BUILTINS: [&str; 9] = [
    "graphite", "carbon", "midnight", "sakura", "matcha", "paper", "snow", "oled", "gruvbox",
];

/// Core surface and chess colors are kept explicit so a new generator cannot
/// accidentally change a shipped theme. The first two sets mirror tokens.json.
pub fn builtin(id: &str) -> Option<Palette> {
    // Background, panel, chrome, divider, selected, secondary, accent
    // Light and dark squares, arrow, outline, last move
    let (ui, board) = match id {
        "graphite" => (
            [
                0x282c33, 0x2f343e, 0x3b414d, 0x414854, 0x36404f, 0xb3bdcc, 0x91c3ff,
            ],
            [0xa2afbf, 0x68788c, 0x75b8ff, 0x1c406b, 0xbed7fa],
        ),
        "carbon" => (
            [
                0x131519, 0x191c20, 0x191c20, 0x2e3339, 0x22262d, 0xaab1bf, 0xeeb3a4,
            ],
            [0xa4a8ad, 0x656a73, 0xf8997b, 0x6d352b, 0xf6caba],
        ),
        "midnight" => (
            [
                0x101522, 0x171d2c, 0x1e263b, 0x323d57, 0x2b3856, 0xb0bbd8, 0x829fff,
            ],
            [0xa1adca, 0x62719a, 0x91bcff, 0x102752, 0xb8c9fa],
        ),
        "sakura" => (
            [
                0x211b24, 0x2e2530, 0x3a2b3a, 0x534053, 0x4d3344, 0xcbb2c4, 0xf2a7c6,
            ],
            [0xc1a6b0, 0x866779, 0xffc7e4, 0x5d1735, 0xf5c1d9],
        ),
        "matcha" => (
            [
                0x1b211d, 0x252e29, 0x2d3931, 0x425346, 0x364b3d, 0xb3c6b8, 0xa6d5a1,
            ],
            [0xa1b39b, 0x607a66, 0xbbf6b3, 0x0d432d, 0xd7e9ae],
        ),
        "paper" => (
            [
                0xf4f6f9, 0xeceff4, 0xe0e7f0, 0xbac7d7, 0xd1e1f7, 0x475970, 0x366eb3,
            ],
            [0xa3afbc, 0x65768b, 0x205492, 0xf4f8ff, 0xbed7fa],
        ),
        "snow" => (
            [
                0xffffff, 0xf8f8f8, 0xf1edeb, 0xd9cfcb, 0xffe6dc, 0x675955, 0xe67850,
            ],
            [0xb7aba3, 0x816d64, 0xb43e1d, 0xfff3e7, 0xf1c6b3],
        ),
        "oled" => (
            [
                0x000000, 0x080808, 0x101010, 0x333333, 0x252525, 0xbababa, 0xffffff,
            ],
            [0xacacac, 0x6c6c6c, 0xffffff, 0x090909, 0xd8d8d8],
        ),
        "gruvbox" => (
            [
                0x282828, 0x32302f, 0x3c3836, 0x504945, 0x504237, 0xd5c4a1, 0xfe8019,
            ],
            [0xbcab8a, 0x807365, 0xfabd2f, 0x492809, 0xf5ce8a],
        ),
        _ => return None,
    };
    let mut p = Palette([Color::rgb(0); ALL_ROLES.len()]);
    for (role, rgb) in [
        Background, Panel, Chrome, Divider, Selected, Secondary, Accent,
    ]
    .into_iter()
    .zip(ui)
    .chain(
        [Light, Dark, Arrow, Outline, Highlight]
            .into_iter()
            .zip(board),
    ) {
        p[role] = Color::rgb(rgb);
    }
    let light = matches!(id, "paper" | "snow");
    let classic = matches!(id, "graphite" | "carbon");
    p[Text] = Color::rgb(match id {
        "paper" => 0x18263a,
        "snow" => 0x291e1a,
        "gruvbox" => 0xfbf1c7,
        "oled" => 0xffffff,
        _ => 0xe1e6ef,
    });
    p[Focus] = match id {
        "graphite" | "carbon" => Color::rgb(0x96c1fa),
        "snow" => Color::rgb(0xb64321),
        _ => p[Accent],
    };
    p[Button] = if classic {
        Color::rgb(0x1e2838)
    } else {
        p[Panel]
    };
    p[Hover] = if classic {
        Color::rgb(0x26354b)
    } else {
        p[Selected]
    };
    p[Pressed] = if classic {
        Color::rgb(0x192231)
    } else {
        p[Chrome]
    };
    p[Disabled] = if classic {
        Color::rgb(0x939dad)
    } else {
        p[Secondary].mix(p[Panel], 35)
    };
    p[BoardSelected] = p[Accent];
    p[Legal] = Color::rgb(0x233548);
    p[Check] = Color::rgb(0xe18178);
    p[White] = Color::rgb(0xe6ebf0);
    p[Black] = Color::rgb(0x0e1014);
    p[Draw] = Color::rgb(0x63707e);
    p[Evaluation] = p[Accent];
    p[Forecast] = p[Secondary];
    p[Idle] = if classic {
        Color::rgb(0xacb7c8)
    } else {
        p[Secondary]
    };
    p[Capture] = Color::rgb(if light { 0x216c40 } else { 0x93c29e });
    p[Warning] = Color::rgb(if light { 0x8c4a0b } else { 0xe7b578 });
    p[Error] = Color::rgb(if light { 0xaf242c } else { 0xff9991 });
    Some(p)
}
