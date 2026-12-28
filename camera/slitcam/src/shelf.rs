//! Names, favourites and trash of the captures and results. Files are never renamed: results
//! refer to their source by its path.
use crate::record::{short_name, unique_dir, CAPTURE_FILE};
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

/// Hidden, so that it is not listed in the library.
const TRASH: &str = ".trash";
const TRASH_FILE: &str = "trash.json";
const MARKS_FILE: &str = "library.json";

#[derive(Clone, Default, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Mark {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub favorite: bool,
}

/// By path: relative inside the capture directory (which can then be moved), absolute elsewhere.
pub type Marks = BTreeMap<String, Mark>;

#[derive(Serialize, Deserialize)]
pub struct Trashed {
    /// Directory in the trash
    #[serde(default)]
    pub id: String,
    /// Original place, relative to the capture directory
    from: PathBuf,
    pub name: String,
    /// "capture" or "result"
    pub what: String,
    pub deleted: String,
    #[serde(default)]
    pub bytes: u64,
}

pub struct Shelf {
    root: PathBuf,
    out: PathBuf,
    turn: Mutex<()>,
}

/// Written aside then renamed: a crash cannot lose the existing file.
pub fn write_json(file: &Path, v: &impl Serialize) -> Result<()> {
    let tmp = file.with_extension("json.tmp");
    let ctx = || format!("writing {}", file.display());
    if let Some(d) = file.parent() {
        std::fs::create_dir_all(d).with_context(ctx)?;
    }
    std::fs::write(&tmp, serde_json::to_vec_pretty(v)?).with_context(ctx)?;
    std::fs::rename(&tmp, file).with_context(ctx)
}

/// Total size of a file or directory; links are not followed.
pub fn size_of(p: &Path) -> u64 {
    match std::fs::symlink_metadata(p) {
        Ok(m) if m.is_dir() => std::fs::read_dir(p).into_iter().flatten().flatten().map(|e| size_of(&e.path())).sum(),
        Ok(m) => m.len(),
        Err(_) => 0,
    }
}

/// A single, visible path component.
pub fn plain(name: &str) -> bool {
    let mut c = Path::new(name).components();
    matches!((c.next(), c.next()), (Some(Component::Normal(n)), None) if n == name) && !name.starts_with('.')
}

impl Shelf {
    /// `root`: capture directory; `out`: results, inside it.
    pub fn new(root: &Path, out: &Path) -> Shelf {
        Shelf { root: root.into(), out: out.into(), turn: Mutex::new(()) }
    }

    pub fn key(&self, p: &Path) -> String {
        p.strip_prefix(&self.root).unwrap_or(p).to_string_lossy().into_owned()
    }

    fn read(&self) -> Result<Marks> {
        let f = self.out.join(MARKS_FILE);
        match std::fs::read(&f) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Marks::new()),
            r => r.map_err(anyhow::Error::from).and_then(|b| Ok(serde_json::from_slice(&b)?)),
        }
        .with_context(|| format!("reading {}", f.display()))
    }

    /// Names and favourites are a comfort: an unreadable file must not hide the footage.
    pub fn marks(&self) -> Marks {
        self.read().unwrap_or_default()
    }

    /// Changes what is given. An empty name brings the original one back.
    pub fn mark(&self, paths: &[PathBuf], favorite: Option<bool>, name: Option<&str>) -> Result<()> {
        let name = name.map(str::trim);
        if name.is_some_and(|n| n.chars().count() > 100 || n.chars().any(char::is_control)) {
            bail!("a name can have 100 characters at most, on one line");
        }
        let _turn = self.turn.lock().unwrap();
        let mut all = self.read()?;
        for p in paths {
            let m = all.entry(self.key(p)).or_default();
            if let Some(f) = favorite {
                m.favorite = f;
            }
            if let Some(n) = name {
                m.name = Some(n.to_string()).filter(|n| !n.is_empty());
            }
        }
        all.retain(|_, m| *m != Mark::default());
        write_json(&self.out.join(MARKS_FILE), &all)
    }

    /// What goes away with a set: its capture directory, or a file alone. None when it is not in
    /// the capture directory (other footage is never modified) or shares its folder with others.
    pub fn unit(&self, set: &Path) -> Option<PathBuf> {
        set.strip_prefix(&self.root).ok()?;
        let folder = set.is_dir();
        let dir = if folder { set } else { set.parent()? };
        let own = dir.file_name().is_some_and(|n| n.to_str().is_some_and(|n| short_name(n) != n)) || dir.join(CAPTURE_FILE).is_file();
        if own && dir != self.root && !self.out.starts_with(dir) {
            Some(dir.into())
        } else {
            (!folder).then(|| set.into())
        }
    }

    /// Moves to the trash, on the same disk: instant whatever the size. Returns its id there.
    pub fn discard(&self, unit: &Path, what: &str, name: &str) -> Result<String> {
        let from = unit.strip_prefix(&self.root).context("only captures and results made here can be deleted")?.to_path_buf();
        let base = unit.file_name().context("not deletable")?;
        // capture.json is written at the end of a recording, possibly by another slitcam.
        if what == "capture" && !unit.join(CAPTURE_FILE).is_file() {
            let recent = |p: &Path| std::fs::metadata(p).and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().map_or(true, |e| e < Duration::from_secs(10)));
            let inside = std::fs::read_dir(unit).into_iter().flatten().flatten().any(|e| recent(&e.path()));
            if recent(unit) || inside {
                bail!("\"{name}\" is being recorded or copied: try again in a few seconds");
            }
        }
        let _turn = self.turn.lock().unwrap();
        let (dir, id) = unique_dir(&self.root.join(TRASH), "")?;
        let t = Trashed { id: id.clone(), from, name: name.into(), what: what.into(), deleted: chrono::Local::now().to_rfc3339(), bytes: size_of(unit) };
        // A directory of its own: the original can never clash with the description.
        let r = write_json(&dir.join(TRASH_FILE), &t).and_then(|_| {
            std::fs::create_dir(dir.join("content"))?;
            std::fs::rename(unit, dir.join("content").join(base)).with_context(|| format!("moving \"{name}\" to the trash"))
        });
        if let Err(e) = r {
            let _ = std::fs::remove_dir(dir.join("content"));
            let _ = std::fs::remove_file(dir.join(TRASH_FILE));
            let _ = std::fs::remove_dir(&dir);
            return Err(e);
        }
        Ok(id)
    }

    fn trashed(&self, id: &str) -> Result<(PathBuf, Trashed)> {
        let dir = self.root.join(TRASH).join(id);
        if !plain(id) || !dir.join(TRASH_FILE).is_file() {
            bail!("\"{id}\" is not in the trash");
        }
        let mut t: Trashed = serde_json::from_slice(&std::fs::read(dir.join(TRASH_FILE))?)?;
        t.id = id.into();
        Ok((dir, t))
    }

    /// Latest first.
    pub fn trash(&self) -> Vec<Trashed> {
        let mut v: Vec<Trashed> = std::fs::read_dir(self.root.join(TRASH)).into_iter().flatten().flatten()
            .filter_map(|e| Some(self.trashed(e.file_name().to_str()?).ok()?.1)).collect();
        v.sort_by(|a, b| b.id.cmp(&a.id));
        v
    }

    pub fn restore(&self, id: &str) -> Result<()> {
        let _turn = self.turn.lock().unwrap();
        let (dir, t) = self.trashed(id)?;
        if t.from.components().any(|c| !matches!(c, Component::Normal(_))) {
            bail!("damaged description in the trash");
        }
        let to = self.root.join(&t.from);
        if to.symlink_metadata().is_ok() {
            bail!("{} exists again: move it first", to.display());
        }
        if let Some(p) = to.parent() {
            std::fs::create_dir_all(p)?;
        }
        std::fs::rename(dir.join("content").join(t.from.file_name().context("no name")?), &to).with_context(|| format!("restoring \"{}\"", t.name))?;
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    /// Deletes for good.
    pub fn erase(&self, id: &str) -> Result<()> {
        let _turn = self.turn.lock().unwrap();
        let (dir, t) = self.trashed(id)?;
        // The description goes last: an interrupted deletion stays visible in the trash.
        let content = dir.join("content");
        if content.is_dir() {
            std::fs::remove_dir_all(content).with_context(|| format!("deleting \"{}\"", t.name))?;
        }
        std::fs::remove_dir_all(dir)?;
        let mut all = self.read()?;
        let gone = t.from.to_string_lossy();
        let n = all.len();
        all.retain(|k, _| !(Path::new(k).starts_with(&*gone) && !self.root.join(k).exists()));
        if all.len() != n {
            write_json(&self.out.join(MARKS_FILE), &all)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trash_and_marks() {
        let root = std::env::temp_dir().join(format!("slitcam-shelf-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let out = root.join("studio");
        let s = Shelf::new(&root, &out);
        let cap = root.join("2026-12-28_16-34-08_9cc93b42_train");
        std::fs::create_dir_all(&cap).unwrap();
        std::fs::create_dir_all(root.join("mine")).unwrap();
        std::fs::write(cap.join("train.ser"), [0; 100]).unwrap();
        std::fs::write(root.join("mine/a.mp4"), [1; 10]).unwrap();

        // What a deletion would take
        assert_eq!(s.unit(&cap.join("train.ser")), Some(cap.clone()));
        assert_eq!(s.unit(&cap), Some(cap.clone()));
        assert_eq!(s.unit(&root.join("mine/a.mp4")), Some(root.join("mine/a.mp4")));
        for other in [root.join("mine"), root.clone(), "/elsewhere/a.mp4".into()] {
            assert_eq!(s.unit(&other), None);
        }

        // No capture.json yet, and just written
        assert!(s.discard(&cap, "capture", "train").unwrap_err().to_string().contains("being recorded"));
        std::fs::write(cap.join(CAPTURE_FILE), "{}").unwrap();

        let ser = cap.join("train.ser");
        s.mark(&[ser.clone()], Some(true), Some("  Blue train ")).unwrap();
        assert!(s.mark(&[ser.clone()], None, Some("a\nb")).is_err());
        let key = "2026-12-28_16-34-08_9cc93b42_train/train.ser";
        assert_eq!(s.marks()[key], Mark { name: Some("Blue train".into()), favorite: true });

        let id = s.discard(&cap, "capture", "Blue train").unwrap();
        assert!(!cap.exists());
        assert_eq!(s.trash().iter().map(|t| (t.id.as_str(), t.bytes, t.name.as_str())).collect::<Vec<_>>(), [(id.as_str(), 102, "Blue train")]);
        // Never over something else
        std::fs::create_dir(&cap).unwrap();
        assert!(s.restore(&id).is_err());
        std::fs::remove_dir(&cap).unwrap();
        s.restore(&id).unwrap();
        assert!(ser.is_file() && s.trash().is_empty() && s.marks()[key].favorite);

        for bad in ["", ".", "..", "../mine", "/", "mine", "x/y"] {
            assert!(s.erase(bad).is_err() && s.restore(bad).is_err(), "{bad}");
        }
        let id = s.discard(&cap, "capture", "Blue train").unwrap();
        s.erase(&id).unwrap();
        assert!(!cap.exists() && s.trash().is_empty() && s.marks().is_empty() && root.join("mine/a.mp4").is_file());
        std::fs::remove_dir_all(root).unwrap();
    }
}
