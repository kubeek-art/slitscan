//! Studio: sets found in the library folders, instant preview, recipes and render queue.
use crate::formats::encode_jpeg;
use crate::image::{Img, Px};
use crate::motion;
use crate::record::{short_name, Axis, CAPTURE_FILE};
use crate::shelf::{plain, size_of, write_json, Shelf, Trashed};
use crate::source::{self, natural_cmp, pool, Source, SourceKind};
use crate::proxy::Proxy;
use crate::studio::{self, Fit, Merge, Mode, Plan, Planet, Progress, Recipe, RECIPE_FILE};
use anyhow::{anyhow, bail, Context, Result};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::UNIX_EPOCH;

/// Folder of the results, inside the capture directory.
pub const RESULTS: &str = "studio";

#[derive(Clone, Serialize)]
pub struct SetInfo {
    /// "<library number>/<relative path>": the page never handles real paths.
    pub id: String,
    pub name: String,
    pub kind: SourceKind,
    /// Number of images, for a folder
    pub images: Option<usize>,
    pub bytes: u64,
    pub mtime: u64,
    /// False for a single still, a DNG or an empty capture: nothing to scan.
    pub usable: bool,
    /// Frames, size and rate written by slitcam with the capture
    pub capture: Option<serde_json::Value>,
    /// Given by the user, instead of `name`
    pub label: Option<String>,
    pub favorite: bool,
    pub deletable: bool,
    #[serde(skip)]
    path: PathBuf,
}

pub struct Open {
    pub id: String,
    pub src: Source,
    pub proxy: Proxy,
    loaded: AtomicU64,
    finished: AtomicBool,
    stop: AtomicBool,
    error: Mutex<Option<String>>,
}

enum Task {
    Render { path: PathBuf, recipes: Vec<(String, Recipe)> },
    Planet { file: PathBuf, planet: Planet, like: Recipe },
}

#[derive(Default)]
struct JobState {
    progress: Progress,
    stop: AtomicBool,
    started: AtomicBool,
    finished: AtomicBool,
    error: Mutex<Option<String>>,
    files: Mutex<Vec<String>>,
}

struct Queued {
    id: u64,
    label: String,
    /// File or folder being read
    input: PathBuf,
    state: Arc<JobState>,
}

pub struct Studio {
    roots: Vec<PathBuf>,
    pub out: PathBuf,
    open: Mutex<Option<Arc<Open>>>,
    jobs: Mutex<Vec<Queued>>,
    queue: crossbeam_channel::Sender<(Task, Arc<JobState>)>,
    next_job: AtomicU64,
    thumbs: Mutex<HashMap<String, Arc<Vec<u8>>>>,
    thumb_turn: Mutex<()>,
    recipes_file: Mutex<PathBuf>,
    shelf: Shelf,
}

#[derive(Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum What {
    Capture,
    Result,
}

fn mtime(m: &std::fs::Metadata) -> u64 {
    m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs())
}

fn scan(root: usize, base: &Path, dir: &Path, skip: &Path, depth: u32, out: &mut Vec<SetInfo>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let (mut images, mut bytes) = (0, 0);
    // A capture made by slitcam goes by the name of its directory.
    let capture = std::fs::read(dir.join(CAPTURE_FILE)).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok());
    if capture.as_ref().is_some_and(|c| c["recording"]["format"] == "slitscan") {
        return; // already a result
    }
    let kept_fps = |c: &serde_json::Value| Some(c["capture"]["fps"].as_f64()?.min(c["recording"]["fps"].as_f64().unwrap_or(f64::MAX)) / c["recording"]["every"].as_f64().unwrap_or(1.0));
    let about = capture.as_ref().map(|c| serde_json::json!({
        "frames": c["frames"], "w": c["capture"]["format"]["w"], "h": c["capture"]["format"]["h"], "fps": kept_fps(c), "format": c["recording"]["format"], "error": c["error"],
    }));
    let before = out.len();
    let mut push = |path: PathBuf, kind, images, bytes, mtime, usable| {
        let Ok(rel) = path.strip_prefix(base) else { return };
        let rel = rel.to_string_lossy().into_owned();
        let own = path.parent().and_then(|p| p.strip_prefix(base).ok()).filter(|_| capture.is_some() && path != dir);
        let name = if let Some(p) = own { p.to_string_lossy().into_owned() } else if rel.is_empty() { base.file_name().map_or("images".into(), |n| n.to_string_lossy().into_owned()) } else { rel.clone() };
        out.push(SetInfo { id: format!("{root}/{rel}"), name, kind, images, bytes, mtime, usable, capture: about.clone(), label: None, favorite: false, deletable: false, path });
    };
    let mut dirs = vec![];
    for e in entries.flatten() {
        let path = e.path();
        // Symbolic links are not followed: they could lead out of the library.
        let (Ok(t), name) = (e.file_type(), e.file_name()) else { continue };
        if name.to_string_lossy().starts_with('.') {
            continue;
        }
        if t.is_dir() {
            if path != skip {
                dirs.push(path);
            }
        } else if t.is_file() {
            if source::is_image(&path) {
                images += 1;
                bytes += e.metadata().map_or(0, |m| m.len());
            } else if let (Some(kind), Ok(m)) = (source::file_kind(&path), e.metadata()) {
                push(path, kind, None, m.len(), mtime(&m), true);
            }
        }
    }
    if images > 1 {
        let t = std::fs::metadata(dir).map_or(0, |m| mtime(&m));
        push(dir.to_path_buf(), SourceKind::Images, Some(images), bytes, t, true);
    }
    // A still or a DNG sequence: listed so that it can be managed.
    if capture.is_some() && out.len() == before {
        let t = std::fs::metadata(dir).map_or(0, |m| mtime(&m));
        let rel = dir.strip_prefix(base).map_or(String::new(), |r| r.to_string_lossy().into_owned());
        out.push(SetInfo { id: format!("{root}/{rel}"), name: rel, kind: SourceKind::Images, images: Some(images), bytes: size_of(dir), mtime: t, usable: false, capture: about, label: None, favorite: false, deletable: false, path: dir.into() });
    }
    if depth > 0 {
        for d in dirs {
            scan(root, base, &d, skip, depth - 1, out);
        }
    }
}

fn rgb(w: usize, h: usize, v: Vec<u8>) -> Img {
    Img { w, h, ch: 3, px: Px::U8(v) }
}

/// Longest side of a preview, in pixels.
const PREVIEW: usize = 1600;

/// Approximate result of a recipe, computed from the proxy only.
pub fn preview(o: &Open, r: &Recipe) -> Result<(Img, Plan)> {
    let (s, x) = (&o.src, &o.proxy);
    let p = Plan::new(r, s)?;
    let mut img = match r.mode {
        Mode::Frames => bail!("a frame export has no preview"),
        Mode::Slitscan => {
            let one = p.length();
            let len = one * r.repeat as usize;
            let t = len.min(PREVIEW);
            let row = r.axis == Axis::Row;
            let along = if row { x.w } else { x.h };
            let mut out = vec![0u8; t * along * 3];
            for k in 0..t {
                let at = ((k as f64 + 0.5) * len as f64 / t as f64) as usize % one;
                let (j, px) = p.locate(at, r.reverse);
                let Some(f) = x.frame(p.start + j * p.step) else { continue };
                if row {
                    let y = (px / x.sy).min(x.h - 1);
                    out[k * along * 3..(k + 1) * along * 3].copy_from_slice(&f[y * x.w * 3..(y + 1) * x.w * 3]);
                } else {
                    let c = (px / x.sx).min(x.w - 1);
                    for y in 0..along {
                        let (a, b) = ((y * t + k) * 3, (y * x.w + c) * 3);
                        out[a..a + 3].copy_from_slice(&f[b..b + 3]);
                    }
                }
            }
            let i = if row { rgb(along, t, out) } else { rgb(t, along, out) };
            if p.turned { i.transposed() } else { i }
        }
        Mode::Average => {
            // A median needs sorting: 201 frames spread over the range are enough to judge.
            let skip = if r.merge == Merge::Median { p.n.div_ceil(201) } else { 1 };
            let mut seen = u64::MAX;
            let frames: Vec<&[u8]> = (0..p.n).step_by(skip as usize).filter_map(|j| {
                let i = p.start + j * p.step;
                if i / x.step == seen {
                    return None;
                }
                seen = i / x.step;
                x.frame(i)
            }).collect();
            if frames.is_empty() {
                bail!("still loading");
            }
            let k = (r.blur as usize).div_ceil(x.sx.max(x.sy)).min(x.w.min(x.h));
            let blurred: Vec<Vec<u8>>;
            let frames = if r.blur > 1 && k > 1 {
                blurred = frames.par_iter().map(|f| studio::blur(f, x.w, x.h, 3, k)).collect();
                blurred.iter().map(|f| &f[..]).collect()
            } else {
                frames
            };
            let mut out = vec![0u8; x.w * x.h * 3];
            const B: usize = 1536;
            out.par_chunks_mut(B).enumerate().for_each(|(b, o)| {
                let from = b * B;
                match r.merge {
                    Merge::Mean => {
                        let mut sum = vec![0u32; o.len()];
                        for f in &frames {
                            sum.iter_mut().zip(&f[from..]).for_each(|(s, v)| *s += *v as u32);
                        }
                        o.iter_mut().zip(sum).for_each(|(o, s)| *o = (s / frames.len() as u32) as u8);
                    }
                    Merge::Min => {
                        o.fill(255);
                        frames.iter().for_each(|f| o.iter_mut().zip(&f[from..]).for_each(|(o, v)| *o = (*o).min(*v)));
                    }
                    Merge::Max => frames.iter().for_each(|f| o.iter_mut().zip(&f[from..]).for_each(|(o, v)| *o = (*o).max(*v))),
                    Merge::Median => {
                        let mut v = vec![0u8; frames.len()];
                        for (i, o) in o.iter_mut().enumerate() {
                            v.iter_mut().zip(&frames).for_each(|(v, f)| *v = f[from + i]);
                            *o = *v.select_nth_unstable(frames.len() / 2).1;
                        }
                    }
                }
            });
            rgb(x.w, x.h, out)
        }
    };
    if let Some(pl) = &r.planet {
        img = studio::planet(&img, pl, Some(720));
    }
    Ok((img, p))
}

impl Open {
    fn start(id: String, src: Source) -> Result<Arc<Open>> {
        let proxy = Proxy::new(&src, Proxy::budget());
        let o = Arc::new(Open { id, src, proxy, loaded: AtomicU64::new(0), finished: AtomicBool::new(false), stop: AtomicBool::new(false), error: Mutex::new(None) });
        let me = o.clone();
        std::thread::Builder::new().name("proxy".into()).spawn(move || {
            source::lower_priority();
            let (s, x) = (&me.src, &me.proxy);
            let r = x.load(s, 0, s.count - 1, &me.stop, || {
                me.loaded.fetch_add(1, Relaxed);
            });
            if let Err(e) = r {
                if !me.stop.load(Relaxed) {
                    *me.error.lock().unwrap() = Some(format!("{e:#}"));
                }
            }
            me.finished.store(true, Relaxed);
        })?;
        Ok(o)
    }

    pub fn describe(&self) -> serde_json::Value {
        let s = &self.src;
        serde_json::json!({
            "id": self.id, "kind": s.kind(), "w": s.w, "h": s.h, "frames": s.count, "fps": s.fps, "deep": s.deep,
            "loaded": self.loaded.load(Relaxed), "to_load": self.proxy.frames.len(), "finished": self.finished.load(Relaxed),
            "error": *self.error.lock().unwrap(),
        })
    }

    /// Reduced frame, or None while it is not loaded yet.
    pub fn frame(&self, i: u64) -> Option<Img> {
        self.proxy.frame(i).map(|f| rgb(self.proxy.w, self.proxy.h, f.to_vec()))
    }
}

impl Studio {
    pub fn new(captures: &Path, library: &[PathBuf]) -> Result<Arc<Studio>> {
        let mut roots = vec![];
        for d in std::iter::once(captures).chain(library.iter().map(|p| p.as_path())) {
            let c = d.canonicalize().with_context(|| format!("library folder {}", d.display()))?;
            if !c.is_dir() {
                bail!("{} is not a folder", d.display());
            }
            if !roots.contains(&c) {
                roots.push(c);
            }
        }
        let out = roots[0].join(RESULTS);
        let (queue, rx) = crossbeam_channel::unbounded::<(Task, Arc<JobState>)>();
        let s = Arc::new(Studio {
            recipes_file: Mutex::new(out.join("recipes.json")),
            shelf: Shelf::new(&roots[0], &out),
            roots, out: out.clone(), open: Mutex::new(None), jobs: Default::default(), queue, next_job: AtomicU64::new(1),
            thumbs: Default::default(), thumb_turn: Mutex::new(()),
        });
        std::thread::Builder::new().name("render".into()).spawn(move || {
            source::lower_priority();
            for (task, st) in rx {
                st.started.store(true, Relaxed);
                let r = if st.stop.load(Relaxed) {
                    Err(anyhow!("cancelled"))
                } else {
                    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match task {
                        Task::Render { path, recipes } => studio::render(&Source::open(&path)?, &recipes, &out, &st.progress, &st.stop),
                        Task::Planet { file, planet, like } => studio::planet_file(&file, &planet, &out, like.ext, like.quality).map(|p| vec![p]),
                    })).unwrap_or_else(|_| Err(anyhow!("internal error while rendering")))
                };
                match r {
                    Ok(f) => *st.files.lock().unwrap() = f.iter().filter_map(|p| Some(p.file_name()?.to_string_lossy().into_owned())).collect(),
                    Err(e) => *st.error.lock().unwrap() = Some(format!("{e:#}")),
                }
                st.finished.store(true, Relaxed);
            }
        })?;
        Ok(s)
    }

    pub fn sets(&self) -> Vec<SetInfo> {
        let mut v = vec![];
        for (i, r) in self.roots.iter().enumerate() {
            scan(i, r, r, &self.out, 3, &mut v);
        }
        v.sort_by(|a, b| natural_cmp(&a.id, &b.id));
        let marks = self.shelf.marks();
        for s in &mut v {
            if let Some(m) = marks.get(&self.shelf.key(&s.path)) {
                (s.label, s.favorite) = (m.name.clone(), m.favorite);
            }
            s.deletable = self.shelf.unit(&s.path).is_some();
        }
        v
    }

    /// Paths and names of the asked items. All of them must exist.
    fn items(&self, what: What, ids: &[String]) -> Result<Vec<(PathBuf, String)>> {
        if ids.is_empty() {
            bail!("nothing selected");
        }
        let sets = if what == What::Capture { self.sets() } else { vec![] };
        let marks = self.shelf.marks();
        ids.iter().map(|id| {
            if what == What::Capture {
                let s = sets.iter().find(|s| s.id == *id).ok_or_else(|| anyhow!("unknown capture \"{id}\""))?;
                return Ok((s.path.clone(), s.label.clone().unwrap_or(s.name.clone())));
            }
            let p = self.result_dir(id)?;
            let name = marks.get(&self.shelf.key(&p)).and_then(|m| m.name.clone());
            Ok((p, name.unwrap_or_else(|| id.trim_start_matches("studio/").into())))
        }).collect()
    }

    pub fn mark(&self, what: What, ids: &[String], favorite: Option<bool>, name: Option<&str>) -> Result<()> {
        let p: Vec<PathBuf> = self.items(what, ids)?.into_iter().map(|i| i.0).collect();
        self.shelf.mark(&p, favorite, name)
    }

    /// Moves to the trash. Returns the ids to give to `restore`.
    pub fn discard(&self, what: What, ids: &[String]) -> Result<Vec<String>> {
        let mut units: Vec<(PathBuf, String)> = vec![];
        for (p, name) in self.items(what, ids)? {
            let u = if what == What::Result { p } else {
                self.shelf.unit(&p).with_context(|| format!("\"{name}\" was not recorded here: slitcam never deletes other footage"))?
            };
            if self.jobs.lock().unwrap().iter().any(|j| !j.state.finished.load(Relaxed) && j.input.starts_with(&u)) {
                bail!("a render is using \"{name}\": wait for it or cancel it");
            }
            if !units.iter().any(|x| x.0 == u) {
                units.push((u, name));
            }
        }
        let mut cur = self.open.lock().unwrap();
        if let Some(o) = cur.take_if(|o| units.iter().any(|u| o.src.path.starts_with(&u.0))) {
            o.stop.store(true, Relaxed);
        }
        drop(cur);
        units.iter().map(|(u, name)| self.shelf.discard(u, if what == What::Capture { "capture" } else { "result" }, name)).collect()
    }

    pub fn trash(&self) -> Vec<Trashed> {
        self.shelf.trash()
    }

    pub fn restore(&self, ids: &[String]) -> Result<()> {
        ids.iter().try_for_each(|i| self.shelf.restore(i))
    }

    /// Deletes for good what is in the trash.
    pub fn erase(&self, ids: &[String]) -> Result<()> {
        ids.iter().try_for_each(|i| self.shelf.erase(i))
    }

    /// Only what a scan finds can be opened, whatever the page asks for.
    fn find(&self, id: &str) -> Result<SetInfo> {
        self.sets().into_iter().find(|s| s.id == id).ok_or_else(|| anyhow!("unknown set \"{id}\""))
    }

    pub fn open(&self, id: &str) -> Result<Arc<Open>> {
        let set = self.find(id)?;
        if !set.usable {
            bail!("\"{}\" is a still or a format that the Studio cannot read", set.name);
        }
        let mut cur = self.open.lock().unwrap();
        if let Some(o) = &*cur {
            if o.id == id && o.error.lock().unwrap().is_none() && set.mtime == o_mtime(&o.src.path) && !changed(&o.src, &set) {
                return Ok(o.clone());
            }
            o.stop.store(true, Relaxed);
        }
        *cur = None; // frees the previous proxy before sizing the new one
        let o = Open::start(id.into(), Source::open(&set.path)?)?;
        *cur = Some(o.clone());
        Ok(o)
    }

    pub fn current(&self, id: &str) -> Result<Arc<Open>> {
        self.open.lock().unwrap().clone().filter(|o| o.id == id).ok_or_else(|| anyhow!("this set is no longer open"))
    }

    pub fn state(&self) -> serde_json::Value {
        let jobs: Vec<_> = self.jobs.lock().unwrap().iter().rev().map(|j| {
            let s = &j.state;
            serde_json::json!({
                "id": j.id, "label": j.label, "started": s.started.load(Relaxed), "finished": s.finished.load(Relaxed),
                "done": s.progress.done.load(Relaxed), "total": s.progress.total.load(Relaxed), "missing": s.progress.missing.load(Relaxed),
                "error": *s.error.lock().unwrap(), "files": *s.files.lock().unwrap(),
            })
        }).collect();
        let open = self.open.lock().unwrap().as_ref().map(|o| o.describe());
        serde_json::json!({ "open": open, "jobs": jobs, "paused": source::held() })
    }

    pub fn busy(&self) -> bool {
        self.jobs.lock().unwrap().iter().any(|j| !j.state.finished.load(Relaxed))
    }

    fn enqueue(&self, label: String, task: Task) -> Result<()> {
        let input = match &task {
            Task::Render { path, .. } => path.clone(),
            Task::Planet { file, .. } => file.clone(),
        };
        let state = Arc::new(JobState::default());
        let mut jobs = self.jobs.lock().unwrap();
        if jobs.iter().filter(|j| !j.state.finished.load(Relaxed)).count() >= 50 {
            bail!("too many renders are waiting");
        }
        if jobs.len() >= 60 {
            if let Some(i) = jobs.iter().position(|j| j.state.finished.load(Relaxed)) {
                jobs.remove(i);
            }
        }
        jobs.push(Queued { id: self.next_job.fetch_add(1, Relaxed), label, input, state: state.clone() });
        self.queue.send((task, state)).map_err(|_| anyhow!("the render thread has stopped"))
    }

    /// Checks the recipes right away when the set is open, so that mistakes show immediately.
    pub fn render(&self, id: &str, recipes: Vec<(String, Recipe)>) -> Result<()> {
        if recipes.is_empty() || recipes.len() > 30 {
            bail!("between 1 and 30 recipes can be rendered together");
        }
        let set = self.find(id)?;
        if let Ok(o) = self.current(id) {
            for (n, r) in &recipes {
                // The speed may only be measured by the render itself.
                let r = if r.curve.is_empty() { Recipe { fit: Fit::Off, ..r.clone() } } else { r.clone() };
                Plan::new(&r, &o.src).with_context(|| format!("recipe \"{n}\""))?;
            }
        }
        let stem = set.label.clone().unwrap_or_else(|| Path::new(&set.name).file_stem().map_or(String::new(), |s| short_name(&s.to_string_lossy()).to_string()));
        let stem = if stem.is_empty() { "capture".into() } else { stem };
        let names: Vec<String> = recipes.iter().map(|r| r.0.clone()).filter(|n| !n.is_empty()).collect();
        let label = if names.is_empty() { stem.clone() } else { format!("{stem}: {}", names.join(", ")) };
        let recipes = recipes.into_iter().map(|(n, r)| (if n.is_empty() { stem.clone() } else { format!("{stem}_{n}") }, r)).collect();
        self.enqueue(label, Task::Render { path: set.path, recipes })
    }

    /// Stops reading sources while the returned value lives, once the work in hand is over.
    pub fn suspend(&self) -> source::Hold {
        let h = source::Hold::new();
        let loading = self.open.lock().unwrap().as_ref().is_some_and(|o| !o.finished.load(Relaxed));
        if loading || self.busy() {
            std::thread::sleep(std::time::Duration::from_millis(400));
        }
        h
    }

    pub fn cancel(&self, id: u64) {
        if let Some(j) = self.jobs.lock().unwrap().iter().find(|j| j.id == id) {
            j.state.stop.store(true, Relaxed);
        }
    }

    pub fn close(&self) {
        self.jobs.lock().unwrap().iter().for_each(|j| j.state.stop.store(true, Relaxed));
        if let Some(o) = &*self.open.lock().unwrap() {
            o.stop.store(true, Relaxed);
        }
    }

    /// Directory of a result: "studio/<name>", or "<name>" for a slitscan recorded live.
    fn result_dir(&self, id: &str) -> Result<PathBuf> {
        let made = id.strip_prefix(RESULTS).and_then(|r| r.strip_prefix('/'));
        let (dir, file) = match made {
            Some(d) => (self.out.join(d), RECIPE_FILE),
            None => (self.roots[0].join(id), CAPTURE_FILE),
        };
        if !plain(made.unwrap_or(id)) || !dir.join(file).is_file() || made.is_none() && live(&dir).is_none() {
            bail!("unknown result \"{id}\"");
        }
        Ok(dir)
    }

    /// Latest results first, from their .json files: made in the Studio, or recorded live.
    pub fn results(&self) -> Vec<serde_json::Value> {
        let dirs = |d: &Path| -> Vec<String> {
            std::fs::read_dir(d).into_iter().flatten().flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
                .map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| plain(n)).collect()
        };
        let marks = self.shelf.marks();
        let made = dirs(&self.out).into_iter().filter_map(|dir| {
            let p = self.out.join(&dir).join(RECIPE_FILE);
            let t = mtime(&std::fs::metadata(&p).ok()?);
            let mut j: serde_json::Value = serde_json::from_slice(&std::fs::read(p).ok()?).ok()?;
            let src = PathBuf::from(j["source"]["path"].as_str()?);
            j["set"] = self.roots.iter().enumerate().find_map(|(i, r)| Some(format!("{i}/{}", src.strip_prefix(r).ok()?.to_string_lossy()))).into();
            // A projection comes from another result, named after its directory.
            j["source"] = src.file_name()?.to_string_lossy().into();
            j["type"] = j["recipe"]["mode"].as_str().unwrap_or("planet").into();
            j["mtime"] = t.into();
            j["used"]["files"].take(); // can be long, and the page does not need it
            Some((dir.clone(), format!("{RESULTS}/{dir}"), j))
        });
        let live = dirs(&self.roots[0]).into_iter().filter(|d| d != RESULTS).filter_map(|dir| {
            let p = self.roots[0].join(&dir);
            let c = live(&p)?;
            let t = mtime(&std::fs::metadata(p.join(CAPTURE_FILE)).ok()?);
            Some((dir.clone(), dir, serde_json::json!({ "type": "live", "files": c["files"], "mtime": t, "source": "live capture", "used": { "count": c["frames"] } })))
        });
        let mut v: Vec<_> = made.chain(live).collect();
        v.sort_by(|a, b| b.0.cmp(&a.0)); // names start with the date
        v.into_iter().map(|(dir, id, mut j)| {
            let m = marks.get(&id).cloned().unwrap_or_default();
            j["bytes"] = size_of(&self.roots[0].join(&id)).into();
            j["dir"] = dir.into();
            j["id"] = id.into();
            j["label"] = m.name.into();
            j["favorite"] = m.favorite.into();
            j
        }).collect()
    }

    /// `file` is "<result id>/<file>", as listed by `results`.
    fn result_image(&self, file: &str) -> Result<PathBuf> {
        let p = file.rsplit_once('/').filter(|(_, f)| plain(f) && source::is_image(Path::new(f)))
            .and_then(|(d, f)| Some(self.result_dir(d).ok()?.join(f))).filter(|p| p.is_file());
        p.ok_or_else(|| anyhow!("unknown result \"{file}\""))
    }

    pub fn project(&self, file: &str, planet: Planet, like: Recipe) -> Result<()> {
        let p = self.result_image(file)?;
        self.enqueue(format!("{}: planet", file.split('/').next_back().unwrap_or(file)), Task::Planet { file: p, planet, like })
    }

    /// JPEG thumbnail of a set or a result.
    pub fn thumb(&self, set: Option<&str>, result: Option<&str>) -> Result<Arc<Vec<u8>>> {
        enum From {
            Set(PathBuf),
            Result(PathBuf),
        }
        let (key, what) = match (set, result) {
            (Some(id), _) => {
                let s = self.find(id)?;
                (format!("s{id}@{}", s.mtime), if s.usable { From::Set(s.path) } else { From::Result(one_image(&s.path)?) })
            }
            (_, Some(f)) => (format!("r{f}"), From::Result(self.result_image(f)?)),
            _ => bail!("nothing asked"),
        };
        let hit = || self.thumbs.lock().unwrap().get(&key).cloned();
        if let Some(t) = hit() {
            return Ok(t);
        }
        let _one_at_a_time = self.thumb_turn.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(t) = hit() {
            return Ok(t);
        }
        let img = match what {
            From::Set(p) => {
                let s = Source::open(&p)?;
                s.small_frame(s.count / 2, 200)?
            }
            From::Result(p) => {
                let i = source::load_image(&p)?;
                let (ch, deep) = source::layout_of(&i);
                let i = source::to_img(i, ch, deep);
                let (sx, sy) = (i.w.div_ceil(400), i.h.div_ceil(200));
                i.reduced(sx.max(sy).min(i.w), sx.max(sy).min(i.h))
            }
        };
        let j = Arc::new(encode_jpeg(&img, 80)?);
        let mut t = self.thumbs.lock().unwrap();
        if t.len() > 500 {
            t.clear();
        }
        t.insert(key, j.clone());
        Ok(j)
    }

    pub fn recipes(&self) -> Result<BTreeMap<String, Recipe>> {
        read_recipes(&self.recipes_file.lock().unwrap())
    }

    /// Saves a recipe, or removes it when None.
    pub fn save_recipe(&self, name: &str, r: Option<Recipe>) -> Result<BTreeMap<String, Recipe>> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 60 {
            bail!("a recipe name needs 1 to 60 characters");
        }
        let file = self.recipes_file.lock().unwrap();
        let mut all = read_recipes(&file)?;
        match r {
            // A measured curve belongs to one set; a single value was typed by the user.
            Some(mut r) => {
                if r.curve.len() > 1 {
                    r.curve.clear();
                }
                all.insert(name.into(), r)
            }
            None => all.remove(name),
        };
        write_json(&file, &all)?;
        Ok(all)
    }

    /// Speed of the subject across the slit, from what is loaded so far.
    pub fn measure(&self, id: &str, r: &Recipe) -> Result<serde_json::Value> {
        let o = self.current(id)?;
        let p = Plan::new(&Recipe { fit: Fit::Off, ..r.clone() }, &o.src)?;
        if !o.finished.load(Relaxed) {
            bail!("the set is still loading");
        }
        let m = motion::measure(&o.src, &o.proxy, r.axis, r.pos, p.start, r.end.unwrap_or(u64::MAX).min(o.src.count - 1))?;
        Ok(serde_json::to_value(m)?)
    }

    pub fn preview(&self, id: &str, r: &Recipe) -> Result<(Vec<u8>, String)> {
        let o = self.current(id)?;
        let (img, p) = pool().install(|| preview(&o, r))?;
        let planet = r.planet.map(|pl| studio::planet_size(p.w, p.h, &pl));
        let info = serde_json::json!({ "w": p.w, "h": p.h, "frames": p.n, "size": p.mean_size(), "planet": planet });
        Ok((encode_jpeg(&img, 85)?, info.to_string()))
    }
}

/// Description of a slitscan built while recording.
fn live(dir: &Path) -> Option<serde_json::Value> {
    let c: serde_json::Value = serde_json::from_slice(&std::fs::read(dir.join(CAPTURE_FILE)).ok()?).ok()?;
    (c["recording"]["format"] == "slitscan").then_some(c)
}

/// The image of a still.
fn one_image(dir: &Path) -> Result<PathBuf> {
    std::fs::read_dir(dir)?.flatten().map(|e| e.path()).find(|p| source::is_image(p)).context("no picture to show")
}

fn o_mtime(p: &Path) -> u64 {
    std::fs::metadata(p).map_or(0, |m| mtime(&m))
}

/// A folder or a capture that has grown since it was opened.
fn changed(s: &Source, set: &SetInfo) -> bool {
    set.images.is_some_and(|n| n as u64 != s.count)
}

/// Recipe file: either a single recipe or the {name: recipe} file of the web interface.
pub fn read_recipes(p: &Path) -> Result<BTreeMap<String, Recipe>> {
    let ctx = || format!("reading {}", p.display());
    match std::fs::read(p) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
        r => serde_json::from_slice(&r.with_context(ctx)?).with_context(ctx),
    }
}
