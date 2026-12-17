//! Original GazChess artwork, AGPL-3.0-only. Classic embeds the application's existing
//! SVGs. Staunton, Minimal and Pixel are drawn here. Outline and Mono use the same
//! silhouettes as Minimal with different strokes, fills and interior detail.

macro_rules! classic {
    ($($p:literal),*) => {[$(include_str!(concat!($p,".svg"))),*]};
}

const CLASSIC: [&str; 12] = classic!(
    "wp", "wn", "wb", "wr", "wq", "wk", "bp", "bn", "bb", "br", "bq", "bk"
);

// Each pair contains the silhouette and the engraving. Order matches board.rs.
const STAUNTON: [(&str, &str); 6] = [
    (
        "M19 44Q25 37 25 29Q18 27 23 24A9 9 0 1 1 37 24Q42 27 35 29Q35 37 41 44Z",
        "M23 25Q30 27 37 25M25 29H35",
    ),
    (
        "M15 44Q16 37 25 31L28 25L16 32L9 29L10 24L21 12L19 5L27 9Q48 9 48 39L45 44Z",
        "M33 13Q45 21 41 39M30 22L28 25M22 18L24 17M13 26H14M31 18Q37 27 25 39",
    ),
    (
        "M15 44Q25 40 22 35C8 27 26 15 28 12A4 4 0 1 1 32 12C34 15 52 27 38 35Q35 40 45 44Z",
        "M37 18L29 27M20 32Q30 29 40 32M22 36H38M23 39H37",
    ),
    (
        "M15 44L20 39L21 24L13 19V8H20V14H26V8H34V14H40V8H47V19L39 24L40 39L45 44Z",
        "M14 19H46M21 24H39M20 38H40M19 41H41",
    ),
    (
        "M15 44Q23 39 17 33L9 18L21 26L19 13L27 22L30 9L33 22L41 13L39 26L51 18L43 33Q37 39 45 44Z",
        "M16 31Q30 25 44 31M18 35Q30 31 42 35M19 39H41",
    ),
    (
        "M15 44Q22 38 16 32C3 20 17 11 27 21L28 13H23V9H28V4H32V9H37V13H32L33 21C43 11 57 20 44 32Q38 38 45 44Z",
        "M27 21L30 25L33 21M30 25V30M16 32Q30 27 44 32M18 36Q30 32 42 36M19 39H41",
    ),
];

const MINIMAL: [(&str, &str); 6] = [
    (
        "M15 47L25 29A10 10 0 1 1 35 29L45 47Z",
        "M25 29Q30 31 35 29",
    ),
    ("M15 47L29 25L16 32L9 25L24 10V6Q47 11 47 47Z", "M23 19H25"),
    (
        "M14 47L22 35Q11 24 30 7Q49 24 38 35L46 47Z",
        "M37 16L29 26M22 35H38",
    ),
    (
        "M14 47L19 26L13 21V10H20V16H26V10H34V16H40V10H47V21L41 26L46 47Z",
        "M19 26H41",
    ),
    ("M17 47L8 16L22 26L30 8L38 26L52 16L43 47Z", "M17 39H43"),
    (
        "M16 47L11 21H27V15H21V10H27V5H33V10H39V15H33V21H49L44 47Z",
        "M19 29H41M24 37H36",
    ),
];

// Twelve units across, including the stepped plinth. No font or external pixel sprites.
const PIXEL: [(&str, &str); 6] = [
    (
        "M3 10V8H4V7H5V6H4V5H3V3H4V2H8V3H9V5H8V6H7V7H8V8H9V10Z",
        "M4 6H8",
    ),
    (
        "M3 10V8H4V7H5V5H4V6H2V5H1V4H2V3H3V2H4V0H5V1H8V2H9V3H10V5H11V10Z",
        "M4 3H5M7 3H8V4H9V8",
    ),
    (
        "M2 10V9H4V7H3V6H2V4H3V3H4V2H5V0H7V2H8V3H9V4H10V6H9V7H8V9H10V10Z",
        "M8 3H7V4H6V5M4 7H8",
    ),
    (
        "M2 10V9H3V5H2V4H1V1H3V3H5V1H7V3H9V1H11V4H10V5H9V9H10V10Z",
        "M3 5H9M3 9H9",
    ),
    (
        "M3 10V8H2V6H1V2H2V3H3V4H4V3H5V1H7V3H8V4H9V3H10V2H11V6H10V8H9V10Z",
        "M3 8H9",
    ),
    (
        "M3 10V8H2V7H1V4H5V3H4V2H5V0H7V2H8V3H7V4H11V7H10V8H9V10Z",
        "M6 4V6M3 8H9",
    ),
];

pub fn draw(style: &str, index: usize) -> String {
    if style == "classic" {
        let (_, raw) = CLASSIC[index].split_once('>').unwrap();
        return raw.split_once("</svg>").unwrap().0.to_owned();
    }
    let white = index < 6;
    let kind = index % 6;
    let (main, ink) = if white {
        ("#fcfbf5", "#151a22")
    } else {
        ("#151a22", "#fcfbf5")
    };
    if style == "pixel" {
        let (body, detail) = PIXEL[kind];
        return format!(
            r#"<g transform="translate(6 6) scale(4)" shape-rendering="crispEdges" fill="{main}" stroke="{ink}" stroke-width="1"><path d="{body}"/><path fill="none" d="{detail}"/><path d="M2 10H10V12H2Z"/></g>"#
        );
    }
    if style == "staunton" {
        let (body, detail) = STAUNTON[kind];
        let beads = if kind == 4 {
            r#"<circle cx="9" cy="17" r="3"/><circle cx="19" cy="12" r="3"/><circle cx="30" cy="8" r="3"/><circle cx="41" cy="12" r="3"/><circle cx="51" cy="17" r="3"/>"#
        } else {
            ""
        };
        let edge = if white { "#25212b" } else { "#090b12" };
        let enamel = if white { "#fff1d3" } else { "#28202c" };
        return format!(
            r#"<g stroke="{edge}" fill="{enamel}" stroke-width="2.35" stroke-linecap="round" stroke-linejoin="round"><path d="{body}"/>{beads}<path d="M15 43H45Q50 44 47 48Q52 50 50 54H10Q8 50 13 48Q10 44 15 43Z"/><path d="{detail}M14 48H46" fill="none" stroke="{ink}" stroke-width="1.85"/></g>"#
        );
    }
    let (body, detail) = MINIMAL[kind];
    let base = "M15 52H45";
    match style {
        "outline" => format!(
            r#"<g fill="none" stroke-linejoin="round" stroke-linecap="round"><path stroke="{ink}" stroke-width="6" d="{body}{detail}{base}"/><path stroke="{main}" stroke-width="3.3" d="{body}{detail}{base}"/></g>"#
        ),
        "mono" => format!(
            r#"<path fill="{main}" d="{body}M12 49H48V54H12Z"/><path fill="none" stroke="{ink}" stroke-width="3" d="{detail}"/>"#
        ),
        _ => format!(
            r#"<g fill="{main}" stroke="{ink}" stroke-width="2.6" stroke-linejoin="round" stroke-linecap="round"><path d="{body}"/><path fill="none" d="{detail}"/><path stroke="{main}" stroke-width="4" d="{base}"/></g>"#
        ),
    }
}

pub const SETS: [(&str, &str); 6] = [
    ("classic", "GazChess Classic"),
    ("staunton", "Staunton"),
    ("minimal", "Minimal"),
    ("pixel", "Pixel"),
    ("outline", "Outline"),
    ("mono", "Mono"),
];
