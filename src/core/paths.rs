//! Folder layout. Everything lives under one root so the whole install is portable.
use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub struct Paths {
    pub root: PathBuf,
}

impl Paths {
    /// `SUNUCUK_HOME` wins, otherwise the folder the executable sits in.
    pub fn discover() -> Result<Self> {
        let root = match std::env::var_os("SUNUCUK_HOME") {
            Some(v) if !v.is_empty() => PathBuf::from(v),
            _ => std::env::current_exe()?.parent().context("exe has no parent folder")?.to_path_buf(),
        };
        Ok(Self { root: std::path::absolute(root)? })
    }

    pub fn ensure(&self) -> Result<()> {
        for d in [
            self.bin(), self.www(), self.logs(), self.tmp(), self.run(), self.data(), self.ssl(), self.shims(),
            self.backup(), self.apache_sites(), self.nginx_sites(), self.etc().join("php"),
        ] {
            std::fs::create_dir_all(&d).with_context(|| format!("cannot create {}", d.display()))?;
        }
        Ok(())
    }

    pub fn config(&self) -> PathBuf { self.root.join("sunucuk.toml") }
    pub fn bin(&self) -> PathBuf { self.root.join("bin") }
    pub fn www(&self) -> PathBuf { self.root.join("www") }
    pub fn logs(&self) -> PathBuf { self.root.join("logs") }
    pub fn tmp(&self) -> PathBuf { self.root.join("tmp") }
    pub fn run(&self) -> PathBuf { self.root.join("tmp").join("run") }
    pub fn data(&self) -> PathBuf { self.root.join("data") }
    pub fn etc(&self) -> PathBuf { self.root.join("etc") }
    pub fn ssl(&self) -> PathBuf { self.etc().join("ssl") }
    pub fn backup(&self) -> PathBuf { self.root.join("backup") }
    pub fn shims(&self) -> PathBuf { self.root.join("usr").join("bin") }
    pub fn apache_sites(&self) -> PathBuf { self.etc().join("apache2").join("sites") }
    pub fn nginx_sites(&self) -> PathBuf { self.etc().join("nginx").join("sites") }
    pub fn procfile(&self) -> PathBuf { self.etc().join("Procfile") }
    pub fn crontab(&self) -> PathBuf { self.etc().join("crontab") }
    pub fn quickapps(&self) -> PathBuf { self.etc().join("quickapps.toml") }
}

/// Forward slashes: accepted by Windows and needed by Apache, nginx, PHP and MySQL configs.
pub fn fwd(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}

/// Write only when content differs, through a temp file, so a crash never leaves half a config.
pub fn write_if_changed(path: &Path, content: &str) -> Result<bool> {
    if std::fs::read_to_string(path).is_ok_and(|old| old == content) {
        return Ok(false);
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("sunucuk-tmp");
    std::fs::write(&tmp, content).with_context(|| format!("cannot write {}", tmp.display()))?;
    std::fs::rename(&tmp, path).with_context(|| format!("cannot replace {}", path.display()))?;
    Ok(true)
}
