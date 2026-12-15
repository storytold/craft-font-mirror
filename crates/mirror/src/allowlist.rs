//! `allowlist.toml` and `removed.toml` (SPEC sections 2 and 6).

use serde::Deserialize;
use std::path::Path;

#[derive(Debug, Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    Git,
    ReleaseZip,
    Distro,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Git => "git",
            Kind::ReleaseZip => "release-zip",
            Kind::Distro => "distro",
        }
    }
}

#[derive(Debug, Deserialize, Clone)]
pub struct Upstream {
    pub id: String,
    pub kind: Kind,
    pub url: String,
    pub license: String,
    pub notes: String,
    #[serde(default)]
    pub paths: Vec<String>,
    #[serde(default)]
    pub exclude: Vec<String>,
    pub tag: Option<String>,
    pub commit: Option<String>,
    pub asset: Option<String>,
    pub asset_sha256: Option<String>,
    pub distro: Option<String>,
    pub package: Option<String>,
    pub version: Option<String>,
    pub archive_url: Option<String>,
    pub archive_sha256: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct Allowlist {
    pub schema: u32,
    #[serde(default)]
    pub upstream: Vec<Upstream>,
}

#[derive(Debug, Deserialize, Default)]
pub struct Removed {
    #[serde(default)]
    pub removed: Vec<Tombstone>,
}

#[derive(Debug, Deserialize)]
pub struct Tombstone {
    pub id: String,
}

impl Removed {
    pub fn load(path: &Path) -> Result<Removed, String> {
        match std::fs::read_to_string(path) {
            Ok(text) => toml::from_str(&text).map_err(|e| format!("{}: {e}", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Removed::default()),
            Err(e) => Err(format!("{}: {e}", path.display())),
        }
    }

    pub fn contains(&self, id: &str) -> bool {
        self.removed.iter().any(|t| t.id == id)
    }
}

impl Allowlist {
    pub fn load(path: &Path) -> Result<Allowlist, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let list: Allowlist =
            toml::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        if list.schema != 1 {
            return Err(format!("unsupported allowlist schema {}", list.schema));
        }
        for u in &list.upstream {
            u.validate()?;
        }
        Ok(list)
    }
}

fn is_hex(s: &str, len: usize) -> bool {
    s.len() == len && s.bytes().all(|b| b.is_ascii_hexdigit())
}

impl Upstream {
    fn validate(&self) -> Result<(), String> {
        let id = &self.id;
        let id_ok = (3..=64).contains(&id.len())
            && id
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
        if !id_ok {
            return Err(format!("{id}: id must be a-z0-9- and 3 to 64 characters"));
        }
        if !self.url.starts_with("https://") {
            return Err(format!("{id}: url must be https"));
        }
        let missing = |field: &str| format!("{id}: kind {} needs {field}", self.kind.as_str());
        match self.kind {
            Kind::Git => {
                if !self.commit.as_deref().is_some_and(|c| is_hex(c, 40)) {
                    return Err(missing("commit (40 hex)"));
                }
            }
            Kind::ReleaseZip => {
                self.tag.as_ref().ok_or_else(|| missing("tag"))?;
                self.asset.as_ref().ok_or_else(|| missing("asset"))?;
                if !self.asset_sha256.as_deref().is_some_and(|c| is_hex(c, 64)) {
                    return Err(missing("asset_sha256 (64 hex)"));
                }
            }
            Kind::Distro => {
                for (name, v) in [
                    ("distro", &self.distro),
                    ("package", &self.package),
                    ("version", &self.version),
                    ("archive_url", &self.archive_url),
                ] {
                    v.as_ref().ok_or_else(|| missing(name))?;
                }
                if !self
                    .archive_sha256
                    .as_deref()
                    .is_some_and(|c| is_hex(c, 64))
                {
                    return Err(missing("archive_sha256 (64 hex)"));
                }
            }
        }
        Ok(())
    }
}
