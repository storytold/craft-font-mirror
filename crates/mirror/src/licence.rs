//! Licence texts: finding the files, naming the licence, and the SPEC section 4 classes.

use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Class {
    Allow,
    Review,
    Deny,
}

const ALLOW: &[&str] = &[
    "OFL-1.1",
    "Apache-2.0",
    "MIT",
    "Ubuntu-font-1.0",
    "CC0-1.0",
    "LicenseRef-Public-Domain",
    "Bitstream-Vera",
    "LicenseRef-DejaVu",
    "CC-BY-4.0",
];

pub fn class_of(spdx: &str) -> Class {
    let parts: Vec<&str> = spdx.split(" AND ").collect();
    let classes: Vec<Class> = parts.iter().map(|p| class_of_one(p)).collect();
    if classes.contains(&Class::Deny) {
        Class::Deny
    } else if parts.len() == 1 && classes == [Class::Allow] {
        Class::Allow
    } else {
        Class::Review
    }
}

fn class_of_one(id: &str) -> Class {
    if ALLOW.contains(&id) {
        Class::Allow
    } else if id.starts_with("CC-BY-SA")
        || id.starts_with("CC-BY-ND")
        || id.starts_with("CC-BY-NC")
        || id == "LicenseRef-Personal-Use"
    {
        Class::Deny
    } else {
        Class::Review
    }
}

fn normalise(text: &str) -> String {
    text.to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Names the licence in a licence file or a name-table string. `None` when nothing is recognised.
/// Several different licences in one text give `A AND B`.
pub fn identify(text: &str) -> Option<String> {
    let t = normalise(text);
    let has = |s: &str| t.contains(s);
    let mut found: Vec<&str> = Vec::new();
    let restricted = has("non-commercial")
        || has("noncommercial")
        || has("personal use only")
        || has("free for personal use");
    if restricted && !has("creativecommons.org/licenses/by-sa") {
        found.push("LicenseRef-Personal-Use");
    }
    if has("sil open font license")
        || has("open font license") && has("1.1")
        || has("scripts.sil.org/ofl")
        || has("openfontlicense.org")
    {
        found.push(if has("version 1.0") && !has("version 1.1") {
            "LicenseRef-OFL-1.0"
        } else {
            "OFL-1.1"
        });
    }
    if has("apache license") && has("2.0") || has("apache.org/licenses/license-2.0") {
        found.push("Apache-2.0");
    }
    if has("ubuntu font licence") || has("ubuntu-font-licence") {
        found.push("Ubuntu-font-1.0");
    }
    if has("cc0 1.0")
        || has("creativecommons.org/publicdomain/zero")
        || has("creative commons zero")
    {
        found.push("CC0-1.0");
    }
    if has("attribution-sharealike") || has("creativecommons.org/licenses/by-sa") {
        found.push("CC-BY-SA-4.0");
    } else if has("attribution-noncommercial") || has("creativecommons.org/licenses/by-nc") {
        found.push("CC-BY-NC-4.0");
    } else if has("attribution-noderivatives") || has("creativecommons.org/licenses/by-nd") {
        found.push("CC-BY-ND-4.0");
    } else if has("attribution 4.0") || has("creativecommons.org/licenses/by/4.0") {
        found.push("CC-BY-4.0");
    }
    if has("dejavu") && has("bitstream vera") {
        found.push("LicenseRef-DejaVu");
    } else if has("bitstream vera") {
        found.push("Bitstream-Vera");
    }
    if has("ipa font license") {
        found.push("IPA");
    }
    if has("latex project public license") || has("lppl") {
        found.push("LPPL-1.3c");
    }
    if has("gust font license") {
        found.push("LicenseRef-GUST-Font");
    }
    if has("arphic public license") {
        found.push("LicenseRef-Arphic");
    }
    if has("general public license") && has("font exception") {
        found.push("GPL-2.0-or-later WITH Font-exception-2.0");
    }
    if has("this is free and unencumbered software") {
        found.push("Unlicense");
    }
    let font_licence_header = found.contains(&"OFL-1.1") || found.contains(&"Ubuntu-font-1.0");
    if !font_licence_header
        && !found.contains(&"Apache-2.0")
        && (has("mit license") || has("permission is hereby granted, free of charge, to any person obtaining a copy of this software") || has("opensource.org/licenses/mit"))
    {
        found.push("MIT");
    }
    if !found.contains(&"MIT")
        && !font_licence_header
        && has("redistribution and use in source and binary forms")
    {
        found.push(if has("neither the name") {
            "BSD-3-Clause"
        } else {
            "BSD-2-Clause"
        });
    }
    if found.is_empty() && (has("public domain") && (has("dedicate") || has("dedicated"))) {
        found.push("LicenseRef-Public-Domain");
    }
    found.dedup();
    if found.is_empty() {
        None
    } else {
        Some(found.join(" AND "))
    }
}

/// Reserved Font Names a copyright or licence notice declares ("with Reserved Font Name X").
pub fn reserved_names(text: &str) -> Vec<String> {
    let lower = text.to_lowercase();
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(pos) = lower
        .get(from..)
        .and_then(|s| s.find("with reserved font name"))
    {
        let start = from + pos + "with reserved font name".len();
        from = start;
        let rest = text.get(start..).unwrap_or("");
        let rest = rest.strip_prefix('s').unwrap_or(rest);
        let phrase = rest.split(['.', ')', '\n', ';']).next().unwrap_or("");
        for name in phrase.split(" and ").flat_map(|p| p.split(',')) {
            let name = name
                .trim()
                .trim_matches(['"', '\'', '\u{201c}', '\u{201d}'])
                .trim();
            if !name.is_empty() && name.len() < 80 && !out.iter().any(|n: &String| n == name) {
                out.push(name.to_string());
            }
        }
    }
    out.sort();
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum NoticeKind {
    Notice,
    Fontlog,
    Authors,
}

impl NoticeKind {
    pub fn as_str(self) -> &'static str {
        match self {
            NoticeKind::Notice => "notice",
            NoticeKind::Fontlog => "fontlog",
            NoticeKind::Authors => "authors",
        }
    }
}

#[derive(Debug, Default)]
pub struct Found {
    /// Licence files of the nearest directory that has any, best first (relative to the tree root).
    pub licences: Vec<PathBuf>,
    pub notices: Vec<(PathBuf, NoticeKind)>,
}

fn is_text_name(lower: &str) -> bool {
    let ext = lower.rsplit_once('.').map(|(_, e)| e);
    matches!(
        ext,
        None | Some("txt") | Some("md") | Some("markdown") | Some("rst")
    )
}

fn licence_rank(lower: &str) -> Option<u8> {
    let stem = lower.split('.').next().unwrap_or(lower);
    if lower.contains("faq") || stem.ends_with("-sources") {
        return None;
    }
    match stem {
        s if s.starts_with("ofl") => Some(0),
        s if s.starts_with("ufl") || s.starts_with("ubuntu") => Some(0),
        s if s.starts_with("license") || s.starts_with("licence") => Some(1),
        s if s.starts_with("copying") || s.starts_with("copyright") => Some(2),
        _ => None,
    }
}

fn notice_kind(lower: &str) -> Option<NoticeKind> {
    let stem = lower.split('.').next().unwrap_or(lower);
    match stem {
        "notice" => Some(NoticeKind::Notice),
        "fontlog" => Some(NoticeKind::Fontlog),
        "authors" | "contributors" => Some(NoticeKind::Authors),
        _ => None,
    }
}

/// Looks for licence and notice files from `font_dir` (relative to `root`) up to `root`.
pub fn find_files(root: &Path, font_dir: &Path) -> Found {
    let mut found = Found::default();
    let mut dir = font_dir.to_path_buf();
    loop {
        let mut here: Vec<(u8, PathBuf)> = Vec::new();
        if let Ok(rd) = fs::read_dir(root.join(&dir)) {
            for entry in rd.flatten() {
                let Ok(ft) = entry.file_type() else { continue };
                if !ft.is_file() {
                    continue;
                }
                let name = entry.file_name().to_string_lossy().into_owned();
                let lower = name.to_lowercase();
                if !is_text_name(&lower) {
                    continue;
                }
                let rel = dir.join(&name);
                if let Some(rank) = licence_rank(&lower) {
                    here.push((rank, rel));
                } else if let Some(kind) = notice_kind(&lower) {
                    if !found.notices.iter().any(|(_, k)| *k == kind) {
                        found.notices.push((rel, kind));
                    }
                }
            }
        }
        if found.licences.is_empty() && !here.is_empty() {
            here.sort();
            found.licences = here.into_iter().map(|(_, p)| p).collect();
        }
        if !dir.pop() {
            break;
        }
    }
    found.notices.sort();
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_the_common_licences() {
        let ofl = "Copyright 2020 The X Project Authors\n\nThis Font Software is licensed under the SIL Open Font License, Version 1.1.";
        assert_eq!(identify(ofl).as_deref(), Some("OFL-1.1"));
        assert_eq!(
            identify("Licensed under the Apache License, Version 2.0").as_deref(),
            Some("Apache-2.0")
        );
        assert_eq!(
            identify("https://creativecommons.org/licenses/by-sa/4.0/").as_deref(),
            Some("CC-BY-SA-4.0")
        );
        assert_eq!(
            identify("free for personal use only"),
            Some("LicenseRef-Personal-Use".into())
        );
        assert_eq!(identify("lorem ipsum"), None);
    }

    #[test]
    fn classes_follow_the_spec() {
        assert_eq!(class_of("OFL-1.1"), Class::Allow);
        assert_eq!(class_of("CC-BY-SA-4.0"), Class::Deny);
        assert_eq!(class_of("OFL-1.1 AND Apache-2.0"), Class::Review);
        assert_eq!(class_of("IPA"), Class::Review);
    }

    #[test]
    fn reserved_font_names_are_read() {
        let n = reserved_names(
            "Copyright 2010 Foo (https://foo.org), with Reserved Font Name \"Foo Sans\".",
        );
        assert_eq!(n, vec!["Foo Sans".to_string()]);
    }
}
