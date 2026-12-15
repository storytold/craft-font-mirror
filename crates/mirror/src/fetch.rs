//! Fetching an upstream at its pin into a fresh directory. Nothing fetched is executed.

use crate::allowlist::{Kind, Upstream};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::process::Command;

const MAX_MEMBERS: usize = 50_000;
const MAX_UNPACKED: u64 = 4 << 30;

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    hex(&h.finalize())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn run(cmd: &mut Command) -> Result<String, String> {
    let out = cmd
        .output()
        .map_err(|e| format!("cannot start {:?}: {e}", cmd.get_program()))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(format!("{:?} failed: {}", cmd.get_program(), err.trim()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn git(dir: &Path) -> Command {
    let mut c = Command::new("git");
    c.arg("-C")
        .arg(dir)
        // No hooks, no LFS filters, no submodules, no local-file transports.
        .args([
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "protocol.file.allow=never",
        ])
        .args([
            "-c",
            "filter.lfs.smudge=",
            "-c",
            "filter.lfs.process=",
            "-c",
            "filter.lfs.required=false",
        ])
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_CONFIG_NOSYSTEM", "1");
    c
}

fn fetch_git(up: &Upstream, tree: &Path) -> Result<(), String> {
    let commit = up.commit.as_deref().ok_or("no commit")?;
    run(git(tree).args(["init", "-q"]))?;
    run(git(tree).args(["remote", "add", "origin", &up.url]))?;
    run(git(tree).args(["fetch", "-q", "--depth", "1", "origin", commit]))?;
    if let Some(tag) = &up.tag {
        let refspec = format!("refs/tags/{tag}:refs/tags/{tag}");
        run(git(tree).args(["fetch", "-q", "--depth", "1", "origin", &refspec]))?;
        let pointed = run(git(tree).args(["rev-parse", &format!("refs/tags/{tag}^{{commit}}")]))?;
        if pointed != commit {
            return Err(format!(
                "tag {tag} points at {pointed}, not the pinned {commit}"
            ));
        }
    }
    run(git(tree).args(["checkout", "-q", "--detach", commit]))?;
    Ok(())
}

/// Shallow clone of `url` at `tag`, checked out into `tree`.
fn fetch_git_tag(url: &str, tag: &str, tree: &Path) -> Result<(), String> {
    run(git(tree).args(["init", "-q"]))?;
    run(git(tree).args(["remote", "add", "origin", url]))?;
    let refspec = format!("refs/tags/{tag}:refs/tags/{tag}");
    run(git(tree).args(["fetch", "-q", "--depth", "1", "origin", &refspec]))?;
    run(git(tree).args([
        "checkout",
        "-q",
        "--detach",
        &format!("refs/tags/{tag}^{{commit}}"),
    ]))?;
    Ok(())
}

fn download(url: &str, to: &Path) -> Result<(), String> {
    if !url.starts_with("https://") {
        return Err(format!("not an https url: {url}"));
    }
    run(Command::new("curl")
        .args([
            "--fail",
            "--location",
            "--silent",
            "--show-error",
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
        ])
        .args([
            "--max-time",
            "900",
            "--max-filesize",
            "1073741824",
            "--output",
        ])
        .arg(to)
        .arg("--")
        .arg(url))?;
    Ok(())
}

fn download_url(up: &Upstream) -> Result<(String, String), String> {
    match up.kind {
        Kind::ReleaseZip => {
            let tag = up.tag.as_deref().ok_or("no tag")?;
            let asset = up.asset.as_deref().ok_or("no asset")?;
            let sha = up.asset_sha256.clone().ok_or("no asset_sha256")?;
            Ok((
                format!(
                    "{}/releases/download/{tag}/{asset}",
                    up.url.trim_end_matches('/')
                ),
                sha,
            ))
        }
        _ => Ok((
            up.archive_url.clone().ok_or("no archive_url")?,
            up.archive_sha256.clone().ok_or("no archive_sha256")?,
        )),
    }
}

/// A member's path inside the extraction root, or an error for anything that could escape it.
fn safe_member(name: &str) -> Result<PathBuf, String> {
    let p = Path::new(name);
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::Normal(part) => out.push(part),
            Component::CurDir => {}
            _ => return Err(format!("unsafe archive member path: {name}")),
        }
    }
    Ok(out)
}

struct Budget {
    members: usize,
    bytes: u64,
}

impl Budget {
    fn take(&mut self, n: u64) -> Result<(), String> {
        self.members += 1;
        self.bytes += n;
        if self.members > MAX_MEMBERS || self.bytes > MAX_UNPACKED {
            return Err("archive exceeds the member or size cap".into());
        }
        Ok(())
    }
}

fn write_member(
    root: &Path,
    rel: &Path,
    reader: &mut dyn Read,
    budget: &mut Budget,
) -> Result<(), String> {
    let dest = root.join(rel);
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let mut file = fs::File::create(&dest).map_err(|e| e.to_string())?;
    let mut limited = reader.take(MAX_UNPACKED.saturating_sub(budget.bytes) + 1);
    let n = std::io::copy(&mut limited, &mut file).map_err(|e| e.to_string())?;
    file.flush().map_err(|e| e.to_string())?;
    budget.take(n)
}

fn unpack_tar<R: Read>(reader: R, root: &Path) -> Result<(), String> {
    let mut archive = tar::Archive::new(reader);
    let mut budget = Budget {
        members: 0,
        bytes: 0,
    };
    for entry in archive.entries().map_err(|e| e.to_string())? {
        let mut entry = entry.map_err(|e| e.to_string())?;
        let kind = entry.header().entry_type();
        let name = entry
            .path()
            .map_err(|e| e.to_string())?
            .to_string_lossy()
            .into_owned();
        let rel = safe_member(&name)?;
        if kind.is_dir() {
            fs::create_dir_all(root.join(&rel)).map_err(|e| e.to_string())?;
        } else if kind.is_file() {
            write_member(root, &rel, &mut entry, &mut budget)?;
        } else if kind.is_symlink() || kind.is_hard_link() {
            return Err(format!("archive holds a link: {name}"));
        }
        // Other member kinds (pax headers, devices) are skipped.
    }
    Ok(())
}

fn unpack_zip(path: &Path, root: &Path) -> Result<(), String> {
    let file = fs::File::open(path).map_err(|e| e.to_string())?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
    let mut budget = Budget {
        members: 0,
        bytes: 0,
    };
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|e| e.to_string())?;
        let name = entry.name().map_err(|e| e.to_string())?.to_string();
        let rel = safe_member(&name)?;
        if entry.is_symlink() {
            return Err(format!("archive holds a link: {name}"));
        }
        if entry.is_dir() {
            fs::create_dir_all(root.join(&rel)).map_err(|e| e.to_string())?;
        } else {
            write_member(root, &rel, &mut entry, &mut budget)?;
        }
    }
    Ok(())
}

pub fn unpack(archive: &Path, root: &Path) -> Result<(), String> {
    let name = archive
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_lowercase();
    let open = || fs::File::open(archive).map_err(|e| e.to_string());
    if name.ends_with(".zip") {
        unpack_zip(archive, root)
    } else if name.ends_with(".tar.gz") || name.ends_with(".tgz") {
        unpack_tar(flate2::read::GzDecoder::new(open()?), root)
    } else if name.ends_with(".tar.xz") || name.ends_with(".txz") {
        unpack_tar(xz2::read::XzDecoder::new(open()?), root)
    } else if name.ends_with(".tar.bz2") || name.ends_with(".tbz2") {
        unpack_tar(bzip2::read::BzDecoder::new(open()?), root)
    } else {
        Err(format!("unknown archive type: {name}"))
    }
}

/// What a fetch produced.
pub struct Fetched {
    /// The tree the font files are read from.
    pub tree: PathBuf,
    /// `release-zip` only: the upstream repository at the entry's tag, where the licence and
    /// notice files are looked for.
    pub repo: Option<PathBuf>,
    /// Why `repo` is missing (no such tag, no repository).
    pub repo_error: Option<String>,
}

/// Fetches `up` into `work/<id>/tree` (a `release-zip` also into `work/<id>/repo`).
/// `work/<id>` must not exist.
pub fn fetch(up: &Upstream, work: &Path) -> Result<Fetched, String> {
    let base = work.join(&up.id);
    if base.exists() {
        return Err(format!(
            "{} already exists; the directory must be new",
            base.display()
        ));
    }
    let tree = base.join("tree");
    fs::create_dir_all(&tree).map_err(|e| e.to_string())?;
    let mut repo = None;
    let mut repo_error = None;
    match up.kind {
        Kind::Git => fetch_git(up, &tree)?,
        Kind::ReleaseZip | Kind::Distro => {
            let (url, want) = download_url(up)?;
            let file_name = url.rsplit('/').next().unwrap_or("archive");
            let archive = base.join(file_name);
            download(&url, &archive)?;
            let bytes = fs::read(&archive).map_err(|e| e.to_string())?;
            let got = sha256_hex(&bytes);
            if got != want.to_lowercase() {
                return Err(format!(
                    "archive sha256 is {got}, the allowlist pins {want}"
                ));
            }
            unpack(&archive, &tree)?;
            if up.kind == Kind::ReleaseZip {
                let dir = base.join("repo");
                let tag = up.tag.as_deref().ok_or("no tag")?;
                let cloned = fs::create_dir_all(&dir)
                    .map_err(|e| e.to_string())
                    .and_then(|()| fetch_git_tag(&up.url, tag, &dir));
                match cloned {
                    Ok(()) => repo = Some(dir),
                    Err(e) => repo_error = Some(e),
                }
            }
        }
    }
    Ok(Fetched {
        tree,
        repo,
        repo_error,
    })
}
