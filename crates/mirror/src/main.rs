//! `craft-font-mirror run`: turn allowlist entries into family manifests and a report.

mod allowlist;
mod fetch;
mod font;
mod licence;
mod pipeline;
#[cfg(test)]
mod testfont;

use allowlist::{Allowlist, Removed};
use clap::{Parser, Subcommand};
use serde_json::json;
use std::path::PathBuf;
use std::time::Instant;

#[derive(Parser)]
#[command(version, about = "Fetch and verify tool for the Craft font mirror")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Fetch allowlist entries at their pins and write manifests and a report.
    Run {
        #[arg(long, default_value = "allowlist.toml")]
        allowlist: PathBuf,
        #[arg(long, default_value = "removed.toml")]
        removed: PathBuf,
        /// Directory the manifests are written to.
        #[arg(long, default_value = "families")]
        families: PathBuf,
        /// A new, empty directory for fetched upstreams (under ~/.cache).
        #[arg(long)]
        work: PathBuf,
        /// Where the JSON report goes.
        #[arg(long)]
        report: PathBuf,
        /// Only these allowlist ids.
        #[arg(long, value_delimiter = ',')]
        only: Vec<String>,
        /// Keep the fetched trees after the run.
        #[arg(long)]
        keep: bool,
    },
}

fn main() {
    let cli = Cli::parse();
    let result = match cli.command {
        Command::Run {
            allowlist,
            removed,
            families,
            work,
            report,
            only,
            keep,
        } => run(&allowlist, &removed, &families, &work, &report, &only, keep),
    };
    if let Err(e) = result {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

fn run(
    allowlist: &std::path::Path,
    removed: &std::path::Path,
    families_dir: &std::path::Path,
    work: &std::path::Path,
    report_path: &std::path::Path,
    only: &[String],
    keep: bool,
) -> Result<(), String> {
    let list = Allowlist::load(allowlist)?;
    let tombstones = Removed::load(removed)?;
    std::fs::create_dir_all(work).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(families_dir).map_err(|e| e.to_string())?;
    let retrieved = chrono::Utc::now()
        .date_naive()
        .format("%Y-%m-%d")
        .to_string();
    let mut entries = Vec::new();

    for up in list
        .upstream
        .iter()
        .filter(|u| only.is_empty() || only.contains(&u.id))
    {
        let started = Instant::now();
        let mut entry = json!({"upstream": up.id, "kind": up.kind.as_str(), "expected_license": up.license, "notes": up.notes});
        if tombstones.contains(&format!("upstream:{}", up.id)) {
            pipeline::put(&mut entry, "error", json!("tombstoned"));
            entries.push(entry);
            continue;
        }
        let fetched = fetch::fetch(up, work);
        let fetch_secs = started.elapsed().as_secs_f64();
        let fetched = match fetched {
            Ok(f) => f,
            Err(e) => {
                pipeline::put(&mut entry, "error", json!(e));
                pipeline::put(&mut entry, "fetch_seconds", json!(round1(fetch_secs)));
                entries.push(entry);
                continue;
            }
        };
        let analysed = pipeline::analyse(
            up,
            &fetched.tree,
            &pipeline::Repo {
                root: fetched.repo.as_deref(),
                error: fetched.repo_error.as_deref(),
            },
            &retrieved,
        );
        pipeline::put(&mut entry, "fetch_seconds", json!(round1(fetch_secs)));
        pipeline::put(
            &mut entry,
            "total_seconds",
            json!(round1(started.elapsed().as_secs_f64())),
        );
        match analysed {
            Err(e) => pipeline::put(&mut entry, "error", json!(e)),
            Ok(a) => {
                pipeline::put(&mut entry, "skipped", json!(a.skipped));
                let mut fams = Vec::new();
                for f in a.families {
                    let removed_hit = tombstones.contains(&format!("family:{}", f.slug))
                        || f.file_shas
                            .iter()
                            .any(|s| tombstones.contains(&format!("file:{s}")));
                    if removed_hit {
                        continue;
                    }
                    if f.manifest.is_null() {
                        fams.push(json!({"family": f.name, "state": f.state, "reasons": f.reasons, "notes": f.notes}));
                        continue;
                    }
                    // Two upstreams can ship the same family name. Never overwrite another upstream's
                    // manifest: the later one is stored as <slug>--<upstream id> for a reviewer.
                    let mut path = families_dir.join(format!("{}.json", f.slug));
                    let mut slug = f.slug.clone();
                    if let Ok(prev) = std::fs::read_to_string(&path) {
                        let owner = serde_json::from_str::<serde_json::Value>(&prev)
                            .ok()
                            .and_then(|v| v["upstream"]["allowlist"].as_str().map(String::from));
                        if owner.as_deref() != Some(up.id.as_str()) {
                            slug = format!("{}--{}", f.slug, up.id);
                            path = families_dir.join(format!("{slug}.json"));
                        }
                    }
                    let mut manifest = f.manifest.clone();
                    manifest["slug"] = json!(slug);
                    let text = pipeline::manifest_text(&manifest)?;
                    std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
                    fams.push(json!({
                        "family": f.name, "slug": slug, "state": f.state, "reasons": f.reasons,
                        "notes": f.notes, "spdx": f.spdx, "files": f.file_shas.len(),
                    }));
                }
                pipeline::put(&mut entry, "families", json!(fams));
            }
        }
        entries.push(entry);
        if !keep {
            let _ = std::fs::remove_dir_all(work.join(&up.id));
        }
    }
    let text = serde_json::to_string_pretty(&json!({"retrieved": retrieved, "entries": entries}))
        .map_err(|e| e.to_string())?;
    std::fs::write(report_path, text + "\n")
        .map_err(|e| format!("{}: {e}", report_path.display()))?;
    summarise(&entries);
    Ok(())
}

fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

fn summarise(entries: &[serde_json::Value]) {
    for e in entries {
        let id = e.get("upstream").and_then(|v| v.as_str()).unwrap_or("?");
        if let Some(err) = e.get("error") {
            println!("{id}: ERROR {err}");
            continue;
        }
        let secs = e
            .get("total_seconds")
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0);
        let fams = e
            .get("families")
            .and_then(|v| v.as_array())
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let count = |s: &str| {
            fams.iter()
                .filter(|f| f.get("state").and_then(|v| v.as_str()) == Some(s))
                .count()
        };
        println!(
            "{id}: {} families (accepted {}, review {}, rejected {}) in {secs}s",
            fams.len(),
            count("accepted"),
            count("review"),
            count("rejected")
        );
    }
}
