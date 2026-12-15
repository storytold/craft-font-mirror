//! From a fetched tree to family manifests: SPEC sections 3, 4 and 10.

use crate::allowlist::Upstream;
use crate::fetch::sha256_hex;
use crate::font::{self, FontInfo, Format};
use crate::licence::{self, Class, Found};
use serde_json::{json, Map, Number, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

/// Sets `key` on a JSON object; does nothing for other values.
pub fn put(v: &mut Value, key: &str, x: Value) {
    if let Some(m) = v.as_object_mut() {
        m.insert(key.to_string(), x);
    }
}

pub const RULES_VERSION: u32 = 1;

pub struct Family {
    pub slug: String,
    pub name: String,
    pub state: &'static str,
    pub reasons: Vec<String>,
    pub notes: Vec<String>,
    pub spdx: Option<String>,
    pub manifest: Value,
    pub file_shas: Vec<String>,
}

#[derive(Default)]
pub struct Analysis {
    pub families: Vec<Family>,
    /// Files that were found but not taken, by reason.
    pub skipped: Vec<String>,
}

pub fn slug_of(name: &str) -> String {
    let mut out = String::new();
    for ch in name.to_lowercase().chars() {
        if ch.is_ascii_lowercase() || ch.is_ascii_digit() {
            out.push(ch);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_matches('-').to_string()
}

fn num(v: f64) -> Value {
    if v.fract() == 0.0 && v.abs() < 1e15 {
        Value::Number(Number::from(v as i64))
    } else {
        Number::from_f64(v)
            .map(Value::Number)
            .unwrap_or(Value::Null)
    }
}

fn walk(root: &Path, dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = fs::read_dir(root.join(dir)) else {
        return;
    };
    for entry in rd.flatten() {
        let Ok(ft) = entry.file_type() else { continue };
        let name = entry.file_name();
        let rel = dir.join(&name);
        if ft.is_dir() {
            if name != ".git" {
                walk(root, &rel, out);
            }
        } else if ft.is_file() {
            out.push(rel);
        }
    }
}

fn globs(patterns: &[String]) -> Result<Option<globset::GlobSet>, String> {
    if patterns.is_empty() {
        return Ok(None);
    }
    let mut b = globset::GlobSetBuilder::new();
    for p in patterns {
        b.add(globset::Glob::new(p).map_err(|e| format!("glob {p}: {e}"))?);
    }
    b.build().map(Some).map_err(|e| e.to_string())
}

struct Parsed {
    path: String,
    sha256: String,
    size: usize,
    info: FontInfo,
}

fn file_value(root: &Path, rel: &Path) -> Option<(Value, Vec<u8>)> {
    let bytes = fs::read(root.join(rel)).ok()?;
    let v =
        json!({"path": rel.to_string_lossy(), "sha256": sha256_hex(&bytes), "size": bytes.len()});
    Some((v, bytes))
}

fn first_str(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(Value::as_str).map(str::to_string)
}

/// Names the licence a font's name table gives: ID 13 first, then ID 14.
fn name_table_spdx(info: &FontInfo) -> (Option<String>, bool) {
    let from13 = info
        .license_description
        .as_deref()
        .and_then(licence::identify);
    let from14 = info.license_url.as_deref().and_then(licence::identify);
    let present = info.license_description.is_some() || info.license_url.is_some();
    match (from13, from14) {
        (Some(a), Some(b)) if a != b => (Some(a), false),
        (Some(a), _) | (None, Some(a)) => (Some(a), present),
        (None, None) => (None, false),
    }
}

pub fn analyse(up: &Upstream, root: &Path, retrieved: &str) -> Result<Analysis, String> {
    let include = globs(&up.paths)?;
    let exclude = globs(&up.exclude)?;
    let mut all = Vec::new();
    walk(root, Path::new(""), &mut all);
    all.sort();

    let mut analysis = Analysis::default();
    let mut selected = Vec::new();
    for rel in all {
        let ext = rel
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_lowercase();
        if !["ttf", "otf", "ttc", "otc", "woff", "woff2"].contains(&ext.as_str()) {
            continue;
        }
        let skip = match &include {
            Some(set) => !set.is_match(&rel),
            None => !(ext == "ttf" || ext == "otf"),
        } || exclude.as_ref().is_some_and(|set| set.is_match(&rel));
        if skip {
            if matches!(ext.as_str(), "ttc" | "otc" | "woff" | "woff2") && include.is_none() {
                analysis.skipped.push(format!("format: {}", rel.display()));
            }
            continue;
        }
        selected.push(rel);
    }

    // Family name -> parsed files, files with equal sha256 kept once.
    let mut groups: BTreeMap<String, Vec<Parsed>> = BTreeMap::new();
    let mut seen = std::collections::HashSet::new();
    for rel in &selected {
        let Some((v, bytes)) = file_value(root, rel) else {
            continue;
        };
        if font::format_of(&bytes) != Format::Sfnt {
            analysis.skipped.push(format!("format: {}", rel.display()));
            continue;
        }
        let info = match font::read(&bytes) {
            Ok(i) => i,
            Err(e) => {
                analysis
                    .skipped
                    .push(format!("unreadable: {} ({e})", rel.display()));
                continue;
            }
        };
        let sha256 = first_str(&v, "sha256").unwrap_or_default();
        if !seen.insert(sha256.clone()) {
            continue;
        }
        groups.entry(info.family.clone()).or_default().push(Parsed {
            path: rel.to_string_lossy().into_owned(),
            sha256,
            size: bytes.len(),
            info,
        });
    }

    for (name, files) in groups {
        analysis
            .families
            .push(build_family(up, root, retrieved, name, files));
    }
    Ok(analysis)
}

fn read_text(root: &Path, rel: &Path) -> String {
    fs::read(root.join(rel))
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .unwrap_or_default()
}

fn build_family(
    up: &Upstream,
    root: &Path,
    retrieved: &str,
    name: String,
    files: Vec<Parsed>,
) -> Family {
    let mut reasons: Vec<String> = Vec::new();
    let mut notes: Vec<String> = Vec::new();
    let mut deny = false;
    let reason = |r: &str, reasons: &mut Vec<String>| {
        if !reasons.iter().any(|x| x == r) {
            reasons.push(r.to_string());
        }
    };
    let slug = slug_of(&name);
    let first = files.first();
    let Some(first) = first else {
        return failed(slug, name, "no files");
    };

    // Source 1: the licence file.
    let font_dir = Path::new(&first.path)
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_default();
    let found: Found = licence::find_files(root, &font_dir);
    let mut file_spdx: Option<String> = None;
    let mut licence_file = Value::Null;
    let mut reserved: Vec<String> = Vec::new();
    for (i, rel) in found.licences.iter().enumerate() {
        let text = read_text(root, rel);
        let spdx = licence::identify(&text);
        reserved.extend(licence::reserved_names(&text));
        if i == 0 {
            if let Some((v, _)) = file_value(root, rel) {
                licence_file = v;
            }
            file_spdx = spdx;
        } else if spdx.is_some() && spdx != file_spdx {
            reason("license-mismatch", &mut reasons);
            notes.push(format!(
                "{} names {} but {} names {}",
                found
                    .licences
                    .first()
                    .map(|p| p.display().to_string())
                    .unwrap_or_default(),
                file_spdx.clone().unwrap_or_else(|| "nothing".into()),
                rel.display(),
                spdx.unwrap_or_default()
            ));
        }
    }
    if found.licences.is_empty() {
        reason("no-license-file", &mut reasons);
        deny = true;
    } else if file_spdx.is_none() {
        reason("license-mismatch", &mut reasons);
        notes.push("licence file matches no known licence text".into());
    }

    // Source 2: name tables of every file. Source 3: fsType of every file.
    let mut name_missing = false;
    let mut name_disagree = false;
    let mut fstypes_ok = true;
    for f in &files {
        let (n, present) = name_table_spdx(&f.info);
        if !present && n.is_none() {
            name_missing = true;
        } else if n != file_spdx {
            name_disagree = true;
            notes.push(format!(
                "{}: name table says {} (ID 13/14), licence file says {}",
                f.path,
                n.unwrap_or_else(|| "nothing recognised".into()),
                file_spdx.clone().unwrap_or_else(|| "nothing".into())
            ));
        }
        reserved.extend(licence::reserved_names(&f.info.copyright));
        if f.info.fstype == 2 {
            deny = true;
            reason("fstype", &mut reasons);
            notes.push(format!(
                "{}: fsType 2 (restricted licence embedding)",
                f.path
            ));
            fstypes_ok = false;
        } else if f.info.fstype != 0 {
            reason("fstype", &mut reasons);
            notes.push(format!("{}: fsType {}", f.path, f.info.fstype));
            fstypes_ok = false;
        }
        if f.info.family.contains("Nerd Font") || f.info.copyright.contains("Nerd Fonts") {
            deny = true;
            reason("provenance", &mut reasons);
            notes.push("patched by Nerd Fonts".into());
        }
    }
    if name_missing {
        reason("name-table-license-missing", &mut reasons);
    }
    if name_disagree {
        reason("license-mismatch", &mut reasons);
    }
    if first.info.copyright.is_empty() {
        reason("other", &mut reasons);
        notes.push("empty copyright (name ID 0)".into());
    }
    reserved.sort();
    reserved.dedup();

    // Class and expected licence.
    let spdx = file_spdx.clone();
    if let Some(s) = &spdx {
        match licence::class_of(s) {
            Class::Allow => {}
            Class::Review => reason("license-class-review", &mut reasons),
            Class::Deny => {
                deny = true;
                reason("license-class-review", &mut reasons);
                notes.push(format!("licence {s} is in the DENY class"));
            }
        }
        if *s != up.license {
            reason("license-mismatch", &mut reasons);
            notes.push(format!("allowlist expects {}, found {s}", up.license));
        }
    }
    let agree = spdx.is_some()
        && !name_missing
        && !name_disagree
        && fstypes_ok
        && !reasons.iter().any(|r| r == "license-mismatch");
    let state = if deny {
        "rejected"
    } else if reasons.is_empty() {
        "accepted"
    } else {
        "review"
    };

    // Manifest.
    let mut name_table = Map::new();
    if let Some(v) = &first.info.license_description {
        name_table.insert("id13".into(), json!(v));
    }
    if let Some(v) = &first.info.license_url {
        name_table.insert("id14".into(), json!(v));
    }
    let notice_files: Vec<Value> = found
        .notices
        .iter()
        .filter_map(|(rel, kind)| {
            let (mut v, _) = file_value(root, rel)?;
            put(&mut v, "kind", json!(kind.as_str()));
            Some(v)
        })
        .collect();
    let mut file_values: Vec<Value> = files
        .iter()
        .map(|f| {
            let i = &f.info;
            let mut v = json!({
                "path": f.path,
                "sha256": f.sha256,
                "size": f.size,
                "style": if i.italic { "italic" } else { "normal" },
                "weight": num(i.weight),
                "axes": i.axes.iter().map(|a| json!({"tag": a.tag, "min": num(a.min), "max": num(a.max)})).collect::<Vec<_>>(),
                "postscript": i.postscript,
                "fstype": i.fstype,
                "cmap": font::cmap_ranges(&i.codepoints),
            });
            if i.width != 100.0 {
                put(&mut v, "width", num(i.width));
            }
            if !i.instances.is_empty() {
                put(&mut v, "instances", Value::Array(
                    i.instances
                        .iter()
                        .map(|n| {
                            let coords: Map<String, Value> = n.coordinates.iter().map(|(t, c)| (t.clone(), num(*c))).collect();
                            json!({"name": n.name, "coordinates": coords})
                        })
                        .collect(),
                ));
            }
            if i.copyright != first.info.copyright {
                put(&mut v, "copyright", json!(i.copyright));
            }
            v
        })
        .collect();
    file_values.sort_by_key(|a| first_str(a, "path"));

    let mut pin = json!({
        "allowlist": up.id,
        "kind": up.kind.as_str(),
        "url": up.url,
        "tag": up.tag,
        "commit": up.commit,
    });
    for (k, v) in [
        ("asset", &up.asset),
        ("asset_sha256", &up.asset_sha256),
        ("distro", &up.distro),
        ("package", &up.package),
        ("archive_url", &up.archive_url),
        ("archive_sha256", &up.archive_sha256),
    ] {
        if v.is_some() {
            put(&mut pin, k, json!(v));
        }
    }
    let mut review = json!({"state": state, "by": "auto", "date": retrieved, "rules": RULES_VERSION, "reasons": reasons});
    if state != "accepted" {
        put(&mut review, "by", json!("auto"));
        put(&mut review, "note", json!(notes.join("; ")));
    }
    let manifest = json!({
        "schema": 1,
        "family": name,
        "slug": slug,
        "designer": first.info.designer,
        "categories": font::propose_categories(&first.info),
        "primary_script": font::primary_script(&first.info.codepoints),
        "version": first.info.version,
        "copyright": first.info.copyright,
        "reserved_names": reserved,
        "license": {
            "spdx": spdx,
            "file": licence_file,
            "name_table": name_table,
            "agree": agree,
        },
        "notice_files": notice_files,
        "upstream": pin,
        "retrieved": retrieved,
        "review": review,
        "files": file_values,
    });
    Family {
        slug,
        name,
        state,
        reasons,
        notes,
        spdx,
        manifest,
        file_shas: files.iter().map(|f| f.sha256.clone()).collect(),
    }
}

fn failed(slug: String, name: String, why: &str) -> Family {
    Family {
        slug,
        name,
        state: "review",
        reasons: vec!["other".into()],
        notes: vec![why.into()],
        spdx: None,
        manifest: Value::Null,
        file_shas: Vec::new(),
    }
}

/// Manifest text: two-space indent, sorted keys, final newline.
pub fn manifest_text(v: &Value) -> Result<String, String> {
    let mut s = serde_json::to_string_pretty(v).map_err(|e| e.to_string())?;
    s.push('\n');
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testfont::{build, Spec};

    const OFL_TEXT: &str = "Copyright 2024 The Test Authors\n\nThis Font Software is licensed under the SIL Open Font License, Version 1.1.\nPERMISSION & CONDITIONS ...";

    fn upstream() -> Result<Upstream, String> {
        toml::from_str(
            r#"id = "test-upstream"
kind = "git"
url = "https://example.org/test"
commit = "0000000000000000000000000000000000000000"
license = "OFL-1.1"
notes = "test""#,
        )
        .map_err(|e| e.to_string())
    }

    /// Writes one font and one licence file into a fresh directory and analyses it.
    fn run(case: &str, spec: &Spec, licence: Option<&str>) -> Result<Family, String> {
        let root = std::env::temp_dir().join(format!(
            "craft-font-mirror-test-{}-{case}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("fonts")).map_err(|e| e.to_string())?;
        fs::write(root.join("fonts/Test-Regular.ttf"), build(spec)).map_err(|e| e.to_string())?;
        if let Some(text) = licence {
            fs::write(root.join("OFL.txt"), text).map_err(|e| e.to_string())?;
        }
        let result = analyse(&upstream()?, &root, "2026-12-15");
        let _ = fs::remove_dir_all(&root);
        result?
            .families
            .into_iter()
            .next()
            .ok_or_else(|| "no family".to_string())
    }

    #[test]
    fn licence_sources_decide_the_state() -> Result<(), String> {
        let good = Spec {
            family: "Test Sans",
            copyright: "Copyright 2024 The Test Authors",
            id13: Some(
                "This Font Software is licensed under the SIL Open Font License, Version 1.1.",
            ),
            id14: Some("https://openfontlicense.org"),
            fstype: 0,
            chars: &[0x41, 0x42, 0x43, 0x61],
        };
        let ok = run("ok", &good, Some(OFL_TEXT))?;
        assert_eq!(
            (ok.state, ok.reasons.is_empty()),
            ("accepted", true),
            "{:?}",
            ok.notes
        );
        assert_eq!(ok.slug, "test-sans");
        let files = ok
            .manifest
            .get("files")
            .and_then(Value::as_array)
            .map(Vec::len);
        assert_eq!(files, Some(1));
        assert_eq!(
            ok.manifest
                .get("files")
                .and_then(|f| f.get(0))
                .and_then(|f| f.get("cmap"))
                .and_then(Value::as_str),
            Some("41-43,61")
        );

        let silent = Spec {
            id13: None,
            id14: None,
            ..good
        };
        let r = run("silent", &silent, Some(OFL_TEXT))?;
        assert_eq!(r.state, "review");
        assert!(r
            .reasons
            .contains(&"name-table-license-missing".to_string()));

        let restricted = Spec { fstype: 2, ..good };
        assert_eq!(
            run("fstype2", &restricted, Some(OFL_TEXT))?.state,
            "rejected"
        );

        let disagree = run(
            "sa",
            &good,
            Some("Creative Commons Attribution-ShareAlike 4.0 International"),
        )?;
        assert_eq!(disagree.state, "rejected");
        assert!(disagree.reasons.contains(&"license-mismatch".to_string()));

        assert_eq!(run("nofile", &good, None)?.state, "rejected");
        Ok(())
    }
}
