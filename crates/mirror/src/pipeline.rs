//! From a fetched tree to family manifests: SPEC sections 3, 4 and 10.

use crate::allowlist::{Kind, Upstream};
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

pub const RULES_VERSION: u32 = 2;

/// Reason codes that are recorded but don't stop an automatic acceptance.
const INFORMATIONAL: &[&str] = &["name-table-license-absent"];

/// The upstream repository at a `release-zip` entry's tag, where its licence files are found
/// when the archive has none.
pub struct Repo<'a> {
    pub root: Option<&'a Path>,
    /// Why there is no `root`.
    pub error: Option<&'a str>,
}

/// OS/2 `fsType` values that pass: installable embedding (0) and editable embedding (8).
fn fstype_passes(v: u16) -> bool {
    v == 0 || v == 8
}

/// A path whose file name the font store can write. A port of craft-libs' `check_path`, with
/// `is_relative_path` and `safe_file_name`, in `crates/font-store/src/source.rs` (rev 4c6975c):
/// the store leaves out a file whose name has other characters, and refuses the whole index for
/// a hidden, over-long or dot-ended name. Folder names are not checked.
fn store_can_write(path: &str) -> bool {
    const MAX_STR: usize = 1024;
    const MAX_FILE_NAME: usize = 200;
    let relative = !(path.is_empty()
        || path.len() > MAX_STR
        || path.contains('\\')
        || path.chars().any(char::is_control)
        || path
            .split('/')
            .any(|s| s.is_empty() || s == "." || s == ".."));
    let name = path.rsplit('/').next().unwrap_or(path);
    relative
        && !name.is_empty()
        && name.len() <= MAX_FILE_NAME
        && !name.starts_with(['.', ' '])
        && !name.ends_with(['.', ' '])
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-[],.+()&#~ ".contains(&b))
}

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
    let out = out.trim_matches('-').to_string();
    if out.is_empty() {
        // A name with no ASCII letters or digits (a non-Latin family) still needs a stable file name.
        return format!("family-{}", &sha256_hex(name.as_bytes())[..8]);
    }
    out
}

/// The slug a family's manifest is written under. Two upstreams can ship the same family name, and
/// one must never overwrite the other's manifest: when `<slug>.json` already belongs to a different
/// upstream, the later one is stored as `<slug>--<upstream id>` for a reviewer.
pub fn manifest_slug(families_dir: &Path, slug: &str, upstream_id: &str) -> String {
    let owner = fs::read_to_string(families_dir.join(format!("{slug}.json")))
        .ok()
        .map(|prev| {
            serde_json::from_str::<Value>(&prev).ok().and_then(|v| {
                v.get("upstream")?
                    .get("allowlist")?
                    .as_str()
                    .map(String::from)
            })
        });
    match owner {
        Some(o) if o.as_deref() != Some(upstream_id) => format!("{slug}--{upstream_id}"),
        _ => slug.to_string(),
    }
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

pub fn analyse(
    up: &Upstream,
    root: &Path,
    repo: &Repo,
    retrieved: &str,
) -> Result<Analysis, String> {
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
            .push(build_family(up, root, repo, retrieved, name, files));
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
    repo: &Repo,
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
    let found_zip: Found = licence::find_files(root, &font_dir);
    let in_zip = up.kind == Kind::ReleaseZip;
    let repo_root = repo.root.filter(|_| in_zip);
    let found_repo: Found = repo_root
        .map(|r| licence::find_files(r, Path::new("")))
        .unwrap_or_default();
    // The archive's own licence file wins; else the repository at the tag.
    let (lic_root, licences, lic_source): (&Path, &[PathBuf], Option<&str>) =
        match repo_root.filter(|_| found_zip.licences.is_empty()) {
            Some(r) if !found_repo.licences.is_empty() => {
                (r, &found_repo.licences, Some("repository at tag"))
            }
            _ => (root, &found_zip.licences, in_zip.then_some("zip")),
        };
    // Notice files likewise, a kind from the archive first.
    let mut notices: Vec<(&Path, &PathBuf, licence::NoticeKind, Option<&str>)> = found_zip
        .notices
        .iter()
        .map(|(p, k)| (root, p, *k, in_zip.then_some("zip")))
        .collect();
    if let Some(r) = repo_root {
        for (p, k) in &found_repo.notices {
            if !notices.iter().any(|(_, _, nk, _)| nk == k) {
                notices.push((r, p, *k, Some("repository at tag")));
            }
        }
    }
    notices.sort_by(|a, b| a.1.cmp(b.1));
    let repo_unavailable = in_zip && repo_root.is_none();
    if repo_unavailable {
        reason("provenance", &mut reasons);
        notes.push(format!(
            "repository at tag {}: {}",
            up.tag.as_deref().unwrap_or("?"),
            repo.error.unwrap_or("not fetched")
        ));
    }
    let mut file_spdx: Option<String> = None;
    let mut licence_file = Value::Null;
    let mut reserved: Vec<String> = Vec::new();
    for (i, rel) in licences.iter().enumerate() {
        let text = read_text(lic_root, rel);
        let spdx = licence::identify(&text);
        reserved.extend(licence::reserved_names(&text));
        if i == 0 {
            if let Some((mut v, _)) = file_value(lic_root, rel) {
                if let Some(s) = lic_source {
                    put(&mut v, "source", json!(s));
                }
                licence_file = v;
            }
            file_spdx = spdx;
        } else if spdx.is_some() && spdx != file_spdx {
            reason("license-mismatch", &mut reasons);
            notes.push(format!(
                "{} names {} but {} names {}",
                licences
                    .first()
                    .map(|p| p.display().to_string())
                    .unwrap_or_default(),
                file_spdx.clone().unwrap_or_else(|| "nothing".into()),
                rel.display(),
                spdx.unwrap_or_default()
            ));
        }
    }
    if licences.is_empty() {
        // Without the repository at the tag the licence file can't be ruled out: review.
        if !repo_unavailable {
            reason("no-license-file", &mut reasons);
            deny = true;
        }
    } else if file_spdx.is_none() {
        reason("license-mismatch", &mut reasons);
        notes.push("licence file matches no known licence text".into());
    }

    // Source 2: name tables of every file. Source 3: fsType of every file.
    let mut name_missing = false;
    let mut name_disagree = false;
    let mut fstypes_ok = true;
    let fstype_values: std::collections::BTreeSet<u16> =
        files.iter().map(|f| f.info.fstype).collect();
    if fstype_values.len() > 1 {
        reason("fstype", &mut reasons);
        notes.push(format!(
            "fsType differs across the family: {fstype_values:?}"
        ));
        fstypes_ok = false;
    }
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
        } else if !fstype_passes(f.info.fstype) {
            reason("fstype", &mut reasons);
            notes.push(format!("{}: fsType {}", f.path, f.info.fstype));
            fstypes_ok = false;
        }
        if !store_can_write(&f.path) {
            reason("file-name", &mut reasons);
            notes.push(format!(
                "{}: the font store cannot write this file name",
                f.path
            ));
        }
        if f.info.family.contains("Nerd Font") || f.info.copyright.contains("Nerd Fonts") {
            deny = true;
            reason("provenance", &mut reasons);
            notes.push("patched by Nerd Fonts".into());
        }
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
    // Name table without IDs 13 and 14: tolerated when the licence file names the licence the
    // allowlist expects, in the ALLOW class.
    if name_missing {
        let tolerated = spdx
            .as_deref()
            .is_some_and(|s| s == up.license && licence::class_of(s) == Class::Allow);
        if tolerated {
            reason("name-table-license-absent", &mut reasons);
        } else {
            reason("name-table-license-missing", &mut reasons);
        }
    }
    let agree = spdx.is_some()
        && !name_missing
        && !name_disagree
        && fstypes_ok
        && !reasons.iter().any(|r| r == "license-mismatch");
    let state = if deny {
        "rejected"
    } else if reasons.iter().all(|r| INFORMATIONAL.contains(&r.as_str())) {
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
    let notice_files: Vec<Value> = notices
        .iter()
        .filter_map(|(base, rel, kind, source)| {
            let (mut v, _) = file_value(base, rel)?;
            put(&mut v, "kind", json!(kind.as_str()));
            if let Some(s) = source {
                put(&mut v, "source", json!(s));
            }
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
    const OFL_13: &str =
        "This Font Software is licensed under the SIL Open Font License, Version 1.1.";
    const APACHE_13: &str = "Licensed under the Apache License, Version 2.0";

    const GOOD: Spec = Spec {
        family: "Test Sans",
        copyright: "Copyright 2024 The Test Authors",
        id13: Some(OFL_13),
        id14: Some("https://openfontlicense.org"),
        fstype: 0,
        chars: &[0x41, 0x42, 0x43, 0x61],
    };

    fn upstream(kind: &str) -> Result<Upstream, String> {
        let extra = if kind == "release-zip" {
            "tag = \"v1\"\nasset = \"a.zip\"\nasset_sha256 = \"0000000000000000000000000000000000000000000000000000000000000000\"\n"
        } else {
            "commit = \"0000000000000000000000000000000000000000\"\n"
        };
        toml::from_str(&format!(
            "id = \"test-upstream\"\nkind = \"{kind}\"\nurl = \"https://example.org/test\"\n{extra}license = \"OFL-1.1\"\nnotes = \"test\"\n"
        ))
        .map_err(|e| e.to_string())
    }

    /// Fonts and an optional licence go in the fetched tree; `repo_licence` is the licence of
    /// the repository at the tag (`None`: the repository could not be fetched).
    struct Case<'a> {
        kind: &'a str,
        fonts: Vec<Spec<'a>>,
        tree_licence: Option<&'a str>,
        repo_licence: Option<&'a str>,
        /// Paths of the fonts in the tree; `fonts/Test-<i>.ttf` when empty.
        paths: &'a [&'a str],
    }

    impl<'a> Case<'a> {
        fn git(fonts: Vec<Spec<'a>>, licence: Option<&'a str>) -> Self {
            Case {
                kind: "git",
                fonts,
                tree_licence: licence,
                repo_licence: None,
                paths: &[],
            }
        }
    }

    fn run(name: &str, case: &Case) -> Result<Family, String> {
        let dir = std::env::temp_dir().join(format!(
            "craft-font-mirror-test-{}-{name}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        let (tree, repo) = (dir.join("tree"), dir.join("repo"));
        fs::create_dir_all(&tree).map_err(|e| e.to_string())?;
        fs::create_dir_all(&repo).map_err(|e| e.to_string())?;
        for (i, spec) in case.fonts.iter().enumerate() {
            let path = match case.paths.get(i) {
                Some(p) => tree.join(p),
                None => tree.join(format!("fonts/Test-{i}.ttf")),
            };
            if let Some(dir) = path.parent() {
                fs::create_dir_all(dir).map_err(|e| e.to_string())?;
            }
            fs::write(path, build(spec)).map_err(|e| e.to_string())?;
        }
        if let Some(text) = case.tree_licence {
            fs::write(tree.join("OFL.txt"), text).map_err(|e| e.to_string())?;
        }
        let have_repo = case.kind == "release-zip" && case.repo_licence.is_some();
        if let Some(text) = case.repo_licence {
            fs::write(repo.join("OFL.txt"), text).map_err(|e| e.to_string())?;
            fs::write(repo.join("FONTLOG.txt"), "log").map_err(|e| e.to_string())?;
        }
        let r = Repo {
            root: have_repo.then_some(repo.as_path()),
            error: Some("no such tag"),
        };
        let result = analyse(&upstream(case.kind)?, &tree, &r, "2026-12-15");
        let _ = fs::remove_dir_all(&dir);
        result?
            .families
            .into_iter()
            .next()
            .ok_or_else(|| "no family".to_string())
    }

    fn one(name: &str, spec: Spec, licence: Option<&str>) -> Result<Family, String> {
        run(name, &Case::git(vec![spec], licence))
    }

    fn has(f: &Family, reason: &str) -> bool {
        f.reasons.iter().any(|r| r == reason)
    }

    #[test]
    fn licence_sources_decide_the_state() -> Result<(), String> {
        let ok = one("ok", GOOD, Some(OFL_TEXT))?;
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
        assert_eq!(
            ok.manifest.pointer("/review/rules"),
            Some(&json!(RULES_VERSION))
        );

        let disagree = one(
            "sa",
            GOOD,
            Some("Creative Commons Attribution-ShareAlike 4.0 International"),
        )?;
        assert_eq!(disagree.state, "rejected");
        assert!(has(&disagree, "license-mismatch"));

        assert_eq!(one("nofile", GOOD, None)?.state, "rejected");
        Ok(())
    }

    #[test]
    fn a_file_name_the_font_store_cannot_write_needs_review() -> Result<(), String> {
        let at = |path| Case {
            paths: std::slice::from_ref(path),
            ..Case::git(vec![GOOD], Some(OFL_TEXT))
        };
        let folder = run("cjk-folder", &at(&"888song宋體/Song-LT_TC.ttf"))?;
        assert_eq!(folder.state, "accepted", "{:?}", folder.notes);
        let file = run("cjk-file", &at(&"888song宋體/888宋体-LT_TC.ttf"))?;
        assert_eq!(file.state, "review");
        assert!(has(&file, "file-name"));
        Ok(())
    }

    #[test]
    fn fstype_8_passes_and_other_values_do_not() -> Result<(), String> {
        let with = |fstype| Spec { fstype, ..GOOD };
        let editable = one("fs8", with(8), Some(OFL_TEXT))?;
        assert_eq!(editable.state, "accepted", "{:?}", editable.notes);
        assert_eq!(one("fs4", with(4), Some(OFL_TEXT))?.state, "review");
        assert_eq!(one("fs100", with(0x100), Some(OFL_TEXT))?.state, "review");
        assert_eq!(one("fs108", with(0x108), Some(OFL_TEXT))?.state, "review");
        assert_eq!(one("fs2", with(2), Some(OFL_TEXT))?.state, "rejected");

        let mixed = run(
            "fsmixed",
            &Case::git(
                vec![
                    with(0),
                    Spec {
                        chars: &[0x41, 0x42],
                        ..with(8)
                    },
                ],
                Some(OFL_TEXT),
            ),
        )?;
        assert_eq!(mixed.state, "review");
        assert!(has(&mixed, "fstype"));
        Ok(())
    }

    #[test]
    fn a_silent_name_table_is_tolerated_only_for_the_expected_allowed_licence() -> Result<(), String>
    {
        let silent = || Spec {
            id13: None,
            id14: None,
            ..GOOD
        };
        let r = one("silent", silent(), Some(OFL_TEXT))?;
        assert_eq!(r.state, "accepted", "{:?}", r.notes);
        assert_eq!(r.reasons, vec!["name-table-license-absent".to_string()]);
        assert_eq!(r.manifest.pointer("/review/by"), Some(&json!("auto")));

        // A licence other than the allowlist entry's.
        let other = one("silent-apache", silent(), Some(APACHE_13))?;
        assert_eq!(other.state, "review");
        assert!(has(&other, "name-table-license-missing"));

        // An empty copyright or an fsType that doesn't pass still sends it to review.
        let bare = Spec {
            copyright: "",
            ..silent()
        };
        assert_eq!(one("silent-nocopy", bare, Some(OFL_TEXT))?.state, "review");
        let fs4 = Spec {
            fstype: 4,
            ..silent()
        };
        assert_eq!(one("silent-fs4", fs4, Some(OFL_TEXT))?.state, "review");

        // Name IDs that name a different licence: review, as before.
        let named = Spec {
            id13: Some(APACHE_13),
            id14: None,
            ..GOOD
        };
        let r = one("named", named, Some(OFL_TEXT))?;
        assert_eq!(r.state, "review");
        assert!(has(&r, "license-mismatch"));
        Ok(())
    }

    #[test]
    fn a_release_zip_takes_its_licence_from_the_repository_at_the_tag() -> Result<(), String> {
        let zip = |tree_licence, repo_licence| Case {
            kind: "release-zip",
            fonts: vec![GOOD],
            tree_licence,
            repo_licence,
            paths: &[],
        };
        let source = |f: &Family| {
            f.manifest
                .pointer("/license/file/source")
                .and_then(Value::as_str)
                .map(str::to_string)
        };
        let from_repo = run("zip-repo", &zip(None, Some(OFL_TEXT)))?;
        assert_eq!(from_repo.state, "accepted", "{:?}", from_repo.notes);
        assert_eq!(source(&from_repo).as_deref(), Some("repository at tag"));
        assert_eq!(
            from_repo.manifest.pointer("/notice_files/0/source"),
            Some(&json!("repository at tag"))
        );

        let from_zip = run("zip-zip", &zip(Some(OFL_TEXT), Some(OFL_TEXT)))?;
        assert_eq!(source(&from_zip).as_deref(), Some("zip"));

        // The tag can't be fetched: review for provenance, not a rejection for a missing file.
        let no_tag = run("zip-notag", &zip(None, None))?;
        assert_eq!(no_tag.state, "review");
        assert!(has(&no_tag, "provenance"));
        assert!(!has(&no_tag, "no-license-file"));

        // A git entry has no `source`.
        assert_eq!(source(&one("git-nosource", GOOD, Some(OFL_TEXT))?), None);
        Ok(())
    }

    fn scratch_dir(tag: &str) -> Result<PathBuf, String> {
        let dir = std::env::temp_dir().join(format!("mirror-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        Ok(dir)
    }

    fn write_manifest(dir: &Path, slug: &str, upstream: &str) -> Result<String, String> {
        let text = json!({"slug": slug, "upstream": {"allowlist": upstream}}).to_string();
        fs::write(dir.join(format!("{slug}.json")), &text).map_err(|e| e.to_string())?;
        Ok(text)
    }

    #[test]
    fn a_second_upstream_with_the_same_slug_gets_its_own_file() -> Result<(), String> {
        let dir = scratch_dir("collide")?;
        let first = write_manifest(&dir, "test-sans", "alpha")?;
        assert_eq!(manifest_slug(&dir, "test-sans", "beta"), "test-sans--beta");
        let after = fs::read_to_string(dir.join("test-sans.json")).map_err(|e| e.to_string())?;
        assert_eq!(after, first);
        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn the_same_upstream_overwrites_its_own_manifest() -> Result<(), String> {
        let dir = scratch_dir("same")?;
        write_manifest(&dir, "test-sans", "alpha")?;
        assert_eq!(manifest_slug(&dir, "test-sans", "alpha"), "test-sans");
        assert_eq!(manifest_slug(&dir, "other-family", "beta"), "other-family");
        let _ = fs::remove_dir_all(&dir);
        Ok(())
    }

    #[test]
    fn a_non_latin_name_gets_a_stable_distinct_hashed_slug() -> Result<(), String> {
        let a = slug_of("宋體");
        let hex = a.strip_prefix("family-").ok_or("missing family- prefix")?;
        assert_eq!(hex.len(), 8);
        assert!(hex.bytes().all(|b| b.is_ascii_hexdigit()));
        assert_eq!(a, slug_of("宋體"));
        assert_ne!(a, slug_of("黑體"));
        Ok(())
    }
}
