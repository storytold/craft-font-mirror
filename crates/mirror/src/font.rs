//! Read-only extraction of the facts a manifest records from one font file.

use skrifa::raw::{tables::os2::SelectionFlags, TableProvider};
use skrifa::{string::StringId, FontRef, MetadataProvider};

#[derive(Debug, Clone, PartialEq)]
pub struct Axis {
    pub tag: String,
    pub min: f64,
    pub max: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Instance {
    pub name: String,
    pub coordinates: Vec<(String, f64)>,
}

#[derive(Debug, Clone)]
pub struct FontInfo {
    pub family: String,
    pub copyright: String,
    pub designer: String,
    pub version: String,
    pub postscript: Vec<String>,
    pub license_description: Option<String>,
    pub license_url: Option<String>,
    pub fstype: u16,
    pub italic: bool,
    pub weight: f64,
    pub width: f64,
    pub axes: Vec<Axis>,
    pub instances: Vec<Instance>,
    pub fixed_pitch: bool,
    pub panose: [u8; 10],
    pub codepoints: Vec<u32>,
}

/// What a file is, judged by its first four bytes.
#[derive(Debug, PartialEq, Eq)]
pub enum Format {
    Sfnt,
    Collection,
    Woff,
    Woff2,
    Other,
}

pub fn format_of(bytes: &[u8]) -> Format {
    match bytes.get(..4) {
        Some([0, 1, 0, 0]) | Some(b"OTTO") | Some(b"true") => Format::Sfnt,
        Some(b"ttcf") => Format::Collection,
        Some(b"wOFF") => Format::Woff,
        Some(b"wOF2") => Format::Woff2,
        _ => Format::Other,
    }
}

fn string(font: &FontRef, id: StringId) -> Option<String> {
    let s: String = font
        .localized_strings(id)
        .english_or_first()?
        .chars()
        .collect();
    let s = s.trim().to_string();
    (!s.is_empty()).then_some(s)
}

/// Rounds to two decimals so f32 noise never reaches a manifest.
fn r2(v: f32) -> f64 {
    (f64::from(v) * 100.0).round() / 100.0
}

fn width_percent(class: u16) -> f64 {
    match class {
        1 => 50.0,
        2 => 62.5,
        3 => 75.0,
        4 => 87.5,
        6 => 112.5,
        7 => 125.0,
        8 => 150.0,
        9 => 200.0,
        _ => 100.0,
    }
}

pub fn read(bytes: &[u8]) -> Result<FontInfo, String> {
    let font = FontRef::new(bytes).map_err(|e| format!("not an sfnt font: {e}"))?;
    let os2 = font.os2().map_err(|e| format!("no OS/2 table: {e}"))?;
    let family = string(&font, StringId::TYPOGRAPHIC_FAMILY_NAME)
        .or_else(|| string(&font, StringId::FAMILY_NAME))
        .ok_or("no family name")?;

    let axes: Vec<Axis> = font
        .axes()
        .iter()
        .map(|a| Axis {
            tag: a.tag().to_string(),
            min: r2(a.min_value()),
            max: r2(a.max_value()),
        })
        .collect();
    let tags: Vec<String> = axes.iter().map(|a| a.tag.clone()).collect();
    let mut instances = Vec::new();
    let mut postscript: Vec<String> = string(&font, StringId::POSTSCRIPT_NAME)
        .into_iter()
        .collect();
    for inst in font.named_instances().iter() {
        let name = string(&font, inst.subfamily_name_id()).unwrap_or_default();
        let coordinates = tags
            .iter()
            .cloned()
            .zip(inst.user_coords().map(r2))
            .collect();
        instances.push(Instance { name, coordinates });
        if let Some(ps) = inst.postscript_name_id().and_then(|id| string(&font, id)) {
            postscript.push(ps);
        }
    }

    let weight = axes
        .iter()
        .zip(font.axes().iter())
        .find(|(a, _)| a.tag == "wght")
        .map(|(_, raw)| r2(raw.default_value()))
        .unwrap_or_else(|| f64::from(os2.us_weight_class()));
    let italic = os2.fs_selection().contains(SelectionFlags::ITALIC);
    let fixed_pitch = font
        .post()
        .map(|p| p.is_fixed_pitch() != 0)
        .unwrap_or(false);
    let panose = <[u8; 10]>::try_from(os2.panose_10()).unwrap_or([0; 10]);

    let mut codepoints: Vec<u32> = font.charmap().mappings().map(|(cp, _)| cp).collect();
    codepoints.sort_unstable();
    codepoints.dedup();

    Ok(FontInfo {
        family,
        copyright: string(&font, StringId::COPYRIGHT_NOTICE).unwrap_or_default(),
        designer: string(&font, StringId::DESIGNER).unwrap_or_default(),
        version: string(&font, StringId::VERSION_STRING)
            .map(|v| v.trim_start_matches("Version ").trim().to_string())
            .unwrap_or_default(),
        postscript,
        license_description: string(&font, StringId::LICENSE_DESCRIPTION),
        license_url: string(&font, StringId::LICENSE_URL),
        fstype: os2.fs_type(),
        italic,
        weight,
        width: width_percent(os2.us_width_class()),
        axes,
        instances,
        fixed_pitch,
        panose,
        codepoints,
    })
}

/// Sorted hex ranges: `20-7e,a0-17f`.
pub fn cmap_ranges(codepoints: &[u32]) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut iter = codepoints.iter().copied();
    let Some(first) = iter.next() else {
        return String::new();
    };
    let (mut start, mut end) = (first, first);
    let mut push = |s: u32, e: u32| {
        out.push(if s == e {
            format!("{s:x}")
        } else {
            format!("{s:x}-{e:x}")
        });
    };
    for cp in iter {
        if cp == end + 1 {
            end = cp;
        } else {
            push(start, end);
            (start, end) = (cp, cp);
        }
    }
    push(start, end);
    out.join(",")
}

/// A proposal only; a reviewer sets the final categories.
pub fn propose_categories(info: &FontInfo) -> Vec<&'static str> {
    let [kind, serif, ..] = info.panose;
    if info.fixed_pitch || info.panose.get(3) == Some(&9) {
        return vec!["MONOSPACE"];
    }
    match (kind, serif) {
        (3, _) => vec!["HANDWRITING"],
        (4, _) => vec!["DISPLAY"],
        (2, 2..=10) => vec!["SERIF"],
        (2, 11..=15) => vec!["SANS_SERIF"],
        _ => Vec::new(),
    }
}

/// ISO 15924 code of the script with the most code points in the font.
pub fn primary_script(codepoints: &[u32]) -> &'static str {
    const BLOCKS: &[(&str, u32, u32)] = &[
        ("Latn", 0x41, 0x24f),
        ("Latn", 0x1e00, 0x1eff),
        ("Grek", 0x370, 0x3ff),
        ("Cyrl", 0x400, 0x52f),
        ("Armn", 0x530, 0x58f),
        ("Hebr", 0x590, 0x5ff),
        ("Arab", 0x600, 0x6ff),
        ("Arab", 0x750, 0x77f),
        ("Deva", 0x900, 0x97f),
        ("Beng", 0x980, 0x9ff),
        ("Thai", 0xe00, 0xe7f),
        ("Geor", 0x10a0, 0x10ff),
        ("Hang", 0x1100, 0x11ff),
        ("Hang", 0xac00, 0xd7af),
        ("Hira", 0x3040, 0x309f),
        ("Kana", 0x30a0, 0x30ff),
        ("Hani", 0x4e00, 0x9fff),
    ];
    let mut best = ("Latn", 0usize);
    for script in [
        "Latn", "Grek", "Cyrl", "Armn", "Hebr", "Arab", "Deva", "Beng", "Thai", "Geor", "Hang",
        "Hira", "Kana", "Hani",
    ] {
        let n = codepoints
            .iter()
            .filter(|cp| {
                BLOCKS
                    .iter()
                    .any(|(s, lo, hi)| *s == script && (*lo..=*hi).contains(cp))
            })
            .count();
        if n > best.1 {
            best = (script, n);
        }
    }
    best.0
}
