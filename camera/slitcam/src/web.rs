//! Web interface: embedded page, JSON API, and one WebSocket for the preview and metrics.
use crate::engine::{Cmd, Engine, FormatReq, Status};
use crate::formats::encode_jpeg;
use crate::image::{thumbnail, Px, Rect};
use crate::library::{Studio, What};
use crate::record::RecordSpec;
use crate::studio::{Planet, Recipe};
use anyhow::{Context, Result};
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::watch;

const PAGE: &str = include_str!("../web/index.html");
const STUDIO: &str = include_str!("../web/studio.html");
const GALLERY: &str = include_str!("../web/gallery.html");
const STYLE: &str = include_str!("../web/style.css");

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
struct PreviewCfg {
    fps: f64,
    max_w: usize,
    quality: u8,
    stretch: bool,
    /// Measure the tilt of the lines (positioning guides)
    level: bool,
    /// Centre of a 1:1 view, in ROI fractions.
    zoom: Option<(f64, f64)>,
}

impl Default for PreviewCfg {
    fn default() -> Self {
        PreviewCfg { fps: 15.0, max_w: 1280, quality: 80, stretch: false, level: false, zoom: None }
    }
}

/// Figures computed on the preview image.
#[derive(Clone, Default, Serialize)]
struct Analysis {
    hist: Vec<Vec<u32>>,
    saturated_pct: f64,
    focus: f64,
    /// Horizontal then vertical lines, in degrees
    tilt: [Option<f64>; 2],
    view: [usize; 4],
}

struct App {
    /// None when started with --no-camera
    engine: Option<Engine>,
    studio: Arc<Studio>,
    out: PathBuf,
    cfg: Mutex<PreviewCfg>,
    analysis: Mutex<Analysis>,
    viewers: AtomicUsize,
    /// Encoded frames: first byte 0 = camera, 1 = slitscan strip.
    camera: watch::Sender<Arc<Vec<u8>>>,
    strip: watch::Sender<Arc<Vec<u8>>>,
}

type Ctx = State<Arc<App>>;

struct ApiError(anyhow::Error);
impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": format!("{:#}", self.0) }))).into_response()
    }
}
impl<E: Into<anyhow::Error>> From<E> for ApiError {
    fn from(e: E) -> Self {
        ApiError(e.into())
    }
}
type Api = Result<Json<Status>, ApiError>;

async fn call(app: Arc<App>, cmd: Cmd) -> Api {
    let e = app.engine.clone().context("slitcam was started without a camera")?;
    let c = e.clone();
    tokio::task::spawn_blocking(move || c.call(cmd)).await??;
    Ok(Json(e.status()))
}

/// Runs a studio operation (disk, computations) away from the network threads.
async fn heavy<T: Send + 'static>(app: Arc<App>, f: impl FnOnce(&Studio) -> Result<T> + Send + 'static) -> Result<T, ApiError> {
    Ok(tokio::task::spawn_blocking(move || f(&app.studio)).await??)
}

fn jpeg(v: Vec<u8>) -> Response {
    ([(header::CONTENT_TYPE, "image/jpeg"), (header::CACHE_CONTROL, "no-store")], v).into_response()
}

#[derive(Deserialize)]
struct Asked {
    set: Option<String>,
    result: Option<String>,
    i: Option<u64>,
}

#[derive(Deserialize)]
struct SetReq {
    set: String,
    #[serde(default)]
    recipe: Recipe,
}

#[derive(Deserialize)]
struct NamedRecipe {
    name: String,
    recipe: Option<Recipe>,
}

#[derive(Deserialize)]
struct RenderReq {
    set: String,
    recipes: Vec<NamedRecipe>,
}

#[derive(Deserialize)]
struct PlanetReq {
    file: String,
    planet: Planet,
    #[serde(default)]
    like: Recipe,
}

#[derive(Deserialize)]
struct CancelReq {
    job: u64,
}

/// Captures or results to change, or items of the trash.
#[derive(Deserialize)]
struct Selection {
    what: What,
    ids: Vec<String>,
    favorite: Option<bool>,
    name: Option<String>,
}

#[derive(Deserialize)]
struct TrashReq {
    ids: Vec<String>,
}

fn studio_routes() -> Router<Arc<App>> {
    Router::new()
        .route("/studio", get(|| async { Html(STUDIO) }))
        .route("/captures", get(|| async { Html(GALLERY) }))
        .route("/results", get(|| async { Html(GALLERY) }))
        .route("/api/studio/mark", post(|State(a): Ctx, Json(r): Json<Selection>| async move {
            heavy(a, move |s| Ok(Json(s.mark(r.what, &r.ids, r.favorite, r.name.as_deref())?))).await
        }))
        .route("/api/studio/discard", post(|State(a): Ctx, Json(r): Json<Selection>| async move {
            heavy(a, move |s| Ok(Json(s.discard(r.what, &r.ids)?))).await
        }))
        .route("/api/studio/trash", get(|State(a): Ctx| async move { heavy(a, |s| Ok(Json(s.trash()))).await }))
        .route("/api/studio/restore", post(|State(a): Ctx, Json(r): Json<TrashReq>| async move { heavy(a, move |s| Ok(Json(s.restore(&r.ids)?))).await }))
        .route("/api/studio/erase", post(|State(a): Ctx, Json(r): Json<TrashReq>| async move { heavy(a, move |s| Ok(Json(s.erase(&r.ids)?))).await }))
        .route("/style.css", get(|| async { ([(header::CONTENT_TYPE, "text/css")], STYLE) }))
        .route("/api/studio/sets", get(|State(a): Ctx| async move { heavy(a, |s| Ok(Json(s.sets()))).await }))
        .route("/api/studio/state", get(|State(a): Ctx| async move { Json(a.studio.state()) }))
        .route("/api/studio/results", get(|State(a): Ctx| async move { heavy(a, |s| Ok(Json(s.results()))).await }))
        .route("/api/studio/open", post(|State(a): Ctx, Json(r): Json<SetReq>| async move {
            heavy(a, move |s| Ok(Json(s.open(&r.set)?.describe()))).await
        }))
        .route("/api/studio/thumb", get(|State(a): Ctx, Query(q): Query<Asked>| async move {
            heavy(a, move |s| Ok(jpeg(s.thumb(q.set.as_deref(), q.result.as_deref())?.to_vec()))).await
        }))
        .route("/api/studio/frame", get(|State(a): Ctx, Query(q): Query<Asked>| async move {
            heavy(a, move |s| {
                let img = s.current(q.set.as_deref().unwrap_or(""))?.frame(q.i.unwrap_or(0));
                Ok(match img {
                    Some(i) => jpeg(encode_jpeg(&i, 85)?),
                    None => StatusCode::NO_CONTENT.into_response(), // not loaded yet
                })
            }).await
        }))
        .route("/api/studio/preview", post(|State(a): Ctx, Json(r): Json<SetReq>| async move {
            heavy(a, move |s| {
                let (j, info) = s.preview(&r.set, &r.recipe)?;
                Ok(([("x-slitcam-info", info)], jpeg(j)))
            }).await
        }))
        .route("/api/studio/measure", post(|State(a): Ctx, Json(r): Json<SetReq>| async move {
            heavy(a, move |s| Ok(Json(s.measure(&r.set, &r.recipe)?))).await
        }))
        .route("/api/studio/render", post(|State(a): Ctx, Json(r): Json<RenderReq>| async move {
            heavy(a, move |s| {
                s.render(&r.set, r.recipes.into_iter().map(|n| (n.name, n.recipe.unwrap_or_default())).collect())?;
                Ok(Json(s.state()))
            }).await
        }))
        .route("/api/studio/planet", post(|State(a): Ctx, Json(r): Json<PlanetReq>| async move {
            heavy(a, move |s| {
                s.project(&r.file, r.planet, r.like)?;
                Ok(Json(s.state()))
            }).await
        }))
        .route("/api/studio/cancel", post(|State(a): Ctx, Json(r): Json<CancelReq>| async move {
            a.studio.cancel(r.job);
            Json(a.studio.state())
        }))
        .route("/api/studio/recipes", get(|State(a): Ctx| async move { heavy(a, |s| Ok(Json(s.recipes()?))).await })
            .post(|State(a): Ctx, Json(r): Json<NamedRecipe>| async move { heavy(a, move |s| Ok(Json(s.save_recipe(&r.name, r.recipe)?))).await }))
}

pub async fn serve(engine: Option<Engine>, out: PathBuf, library: Vec<PathBuf>, listen: String, mut allowed_hosts: Vec<String>) -> Result<()> {
    std::fs::create_dir_all(&out).with_context(|| format!("creating {}", out.display()))?;
    let studio = Studio::new(&out, &library)?;
    let app = Arc::new(App {
        engine: engine.clone(),
        studio: studio.clone(),
        out: out.clone(),
        cfg: Default::default(),
        analysis: Default::default(),
        viewers: AtomicUsize::new(0),
        camera: watch::Sender::new(Default::default()),
        strip: watch::Sender::new(Default::default()),
    });
    if let Some(e) = engine.clone() {
        let a = app.clone();
        std::thread::Builder::new().name("preview".into()).spawn(move || preview_loop(&a, &e))?;
    }

    // The machine's own name is not something a remote site can be served under.
    if let Ok(name) = std::fs::read_to_string("/proc/sys/kernel/hostname") {
        let name = name.trim();
        allowed_hosts.extend([name.to_string(), format!("{name}.local")]);
    }
    let allowed: Arc<[String]> = allowed_hosts.into();

    let router = Router::new()
        .route("/", get(|State(a): Ctx| async move {
            if a.engine.is_some() { Html(PAGE).into_response() } else { axum::response::Redirect::temporary("/studio").into_response() }
        }))
        .merge(studio_routes())
        .route("/ws", get(ws))
        .route("/api/state", get(|State(a): Ctx| async move {
            let out = &a.out;
            Json(match &a.engine {
                Some(e) => serde_json::json!({
                    "info": e.shared.info, "caps": e.shared.caps, "status": e.status(), "preview": *a.cfg.lock().unwrap(), "out": out,
                }),
                None => serde_json::json!({ "info": null, "out": out }),
            })
        }))
        .route("/api/files", get(files))
        .route("/api/start", post(|State(a): Ctx, Json(_): Json<serde_json::Value>| call(a, Cmd::Start)))
        .route("/api/stop", post(|State(a): Ctx, Json(_): Json<serde_json::Value>| call(a, Cmd::Stop)))
        .route("/api/format", post(|State(a): Ctx, Json(r): Json<FormatReq>| call(a, Cmd::Format(r))))
        .route("/api/control", post(|State(a): Ctx, Json(c): Json<ControlReq>| call(a, Cmd::Set { key: c.key, value: c.value, auto: c.auto })))
        .route("/api/record", post(|State(a): Ctx, Json(mut r): Json<RecordSpec>| {
            r.dir = a.out.clone();
            async move {
                let _quiet = heavy(a.clone(), |s| Ok(s.suspend())).await?; // the recorder then holds its own
                call(a, Cmd::Record(Box::new(r))).await
            }
        }))
        .route("/api/record/stop", post(|State(a): Ctx, Json(_): Json<serde_json::Value>| call(a, Cmd::RecordStop)))
        .route("/api/preview", post(|State(a): Ctx, Json(mut c): Json<PreviewCfg>| async move {
            c.fps = if c.fps.is_finite() { c.fps.clamp(0.5, 60.0) } else { 15.0 };
            c.max_w = c.max_w.clamp(160, 3840);
            c.quality = c.quality.clamp(20, 100);
            *a.cfg.lock().unwrap() = c.clone();
            Json(c)
        }))
        .nest_service("/files", tower_http::services::ServeDir::new(&out))
        .with_state(app)
        // Last, so that it covers every route including /files.
        .layer(axum::middleware::from_fn(move |req: axum::extract::Request, next: axum::middleware::Next| {
            let ok = trusted_host(req.headers(), &allowed);
            async move {
                if ok {
                    next.run(req).await
                } else {
                    (StatusCode::FORBIDDEN, "Unknown host name: use the IP address, or start slitcam with --allowed-host NAME").into_response()
                }
            }
        }));
    let listener = tokio::net::TcpListener::bind(&listen).await.with_context(|| format!("listening on {listen}"))?;
    let addr = listener.local_addr()?;
    println!("Web interface: http://{addr}/");
    if !addr.ip().is_loopback() {
        println!("Warning: reachable by the whole network, without a password.");
    }
    let busy = studio.clone();
    let dead = async move {
        // Leave when the camera is gone, so that systemd can start again from a clean state.
        // Without a camera, never; and a render under way is finished first.
        while engine.as_ref().is_none_or(|e| e.status().error.is_none()) || busy.busy() {
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
    };
    let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
    // Open WebSockets would block a graceful shutdown: simply stop serving.
    tokio::select! {
        r = async { axum::serve(listener, router).await } => r?,
        _ = tokio::signal::ctrl_c() => {}
        _ = term.recv() => {}
        _ = dead => {}
    }
    studio.close();
    Ok(())
}

#[derive(Deserialize)]
struct ControlReq {
    key: String,
    value: i64,
    #[serde(default)]
    auto: bool,
}

async fn files(State(a): Ctx) -> Result<Json<Vec<serde_json::Value>>, ApiError> {
    let mut v: Vec<(std::time::SystemTime, serde_json::Value)> = vec![];
    for e in std::fs::read_dir(&a.out)?.flatten() {
        let (Ok(m), name) = (e.metadata(), e.file_name().to_string_lossy().into_owned()) else { continue };
        if name.starts_with('.') || name == crate::library::RESULTS {
            continue;
        }
        // What a capture directory holds; long image sequences are only counted.
        let mut inside: Vec<(String, u64)> = if m.is_dir() {
            std::fs::read_dir(e.path()).into_iter().flatten().flatten()
                .map(|f| (f.file_name().to_string_lossy().into_owned(), f.metadata().map_or(0, |m| m.len())))
                .filter(|f| f.0 != crate::record::CAPTURE_FILE).collect()
        } else {
            vec![]
        };
        let (count, size) = (inside.len(), if m.is_dir() { inside.iter().map(|f| f.1).sum() } else { m.len() });
        inside.sort();
        inside.truncate(3);
        let inside: Vec<_> = inside.into_iter().map(|f| f.0).collect();
        let t = m.modified().unwrap_or(std::time::UNIX_EPOCH);
        let secs = t.duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        v.push((t, serde_json::json!({ "name": name, "size": size, "dir": m.is_dir(), "files": inside, "count": count, "mtime": secs })));
    }
    v.sort_by_key(|e| std::cmp::Reverse(e.0));
    v.truncate(200);
    Ok(Json(v.into_iter().map(|e| e.1).collect()))
}

/// Blocks DNS rebinding: a hostile site can point its own domain at this machine, but the browser
/// then sends that domain in Host. IP addresses cannot be rebound.
fn trusted_host(h: &HeaderMap, allowed: &[String]) -> bool {
    let Some(host) = h.get(header::HOST).and_then(|v| v.to_str().ok()) else { return false };
    if host.parse::<std::net::SocketAddr>().is_ok() || host.trim_matches(['[', ']']).parse::<std::net::IpAddr>().is_ok() {
        return true;
    }
    let name = host.rsplit_once(':').map_or(host, |(n, _)| n);
    name.eq_ignore_ascii_case("localhost") || allowed.iter().any(|a| !a.is_empty() && a.eq_ignore_ascii_case(name))
}

/// Browsers let any site open a WebSocket to localhost: only accept our own page.
fn same_origin(h: &HeaderMap) -> bool {
    match (h.get(header::ORIGIN).and_then(|o| o.to_str().ok()), h.get(header::HOST).and_then(|o| o.to_str().ok())) {
        (None, _) => true, // not a browser
        (Some(o), Some(host)) => o.split_once("://").is_some_and(|(_, a)| a == host),
        _ => false,
    }
}

async fn ws(State(app): Ctx, headers: HeaderMap, up: WebSocketUpgrade) -> Response {
    if !same_origin(&headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let Some(engine) = app.engine.clone() else { return StatusCode::NOT_FOUND.into_response() };
    up.on_upgrade(move |s| async move {
        app.viewers.fetch_add(1, Relaxed);
        client(s, &app, &engine).await;
        app.viewers.fetch_sub(1, Relaxed);
    })
}

async fn client(mut s: WebSocket, app: &App, engine: &Engine) {
    let (mut cam, mut strip) = (app.camera.subscribe(), app.strip.subscribe());
    let mut tick = tokio::time::interval(Duration::from_millis(500));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        // `watch` only keeps the newest image: a slow client skips frames instead of lagging.
        let msg = tokio::select! {
            r = cam.changed() => { if r.is_err() { return } Message::Binary(cam.borrow_and_update().to_vec().into()) }
            r = strip.changed() => { if r.is_err() { return } Message::Binary(strip.borrow_and_update().to_vec().into()) }
            _ = tick.tick() => {
                let j = serde_json::json!({ "status": engine.status(), "analysis": *app.analysis.lock().unwrap() });
                Message::Text(j.to_string().into())
            }
            m = s.recv() => match m { Some(Ok(Message::Close(_))) | Some(Err(_)) | None => return, _ => continue },
        };
        // Do not let a dead connection pile up.
        match tokio::time::timeout(Duration::from_secs(5), s.send(msg)).await {
            Ok(Ok(())) => {}
            _ => return,
        }
    }
}

fn preview_loop(app: &App, engine: &Engine) {
    let mut last_seq = 0;
    let mut last_strip = (Instant::now(), 0);
    loop {
        let t0 = Instant::now();
        let cfg = app.cfg.lock().unwrap().clone();
        if app.viewers.load(Relaxed) > 0 {
            let frame = engine.shared.latest.lock().unwrap().clone();
            if let Some(f) = frame.filter(|f| f.meta.seq != last_seq) {
                last_seq = f.meta.seq;
                let (jpg, an) = render(&f, &cfg);
                *app.analysis.lock().unwrap() = an;
                if let Some(j) = jpg {
                    app.camera.send_replace(Arc::new(j));
                }
            }
            if last_strip.0.elapsed() > Duration::from_millis(150) {
                let rec = engine.shared.recorder.lock().unwrap().clone();
                if let Some(r) = rec {
                    let n = r.written.load(Relaxed);
                    if n != last_strip.1 {
                        if let Some(j) = r.strip_image().and_then(|i| encode_jpeg(&i, 85).ok()) {
                            app.strip.send_replace(Arc::new([&[1u8], &j[..]].concat()));
                        }
                    }
                    last_strip = (Instant::now(), n);
                }
            }
        }
        std::thread::sleep(Duration::from_secs_f64(1.0 / cfg.fps).saturating_sub(t0.elapsed()).max(Duration::from_millis(2)));
    }
}

fn render(f: &crate::frame::Frame, cfg: &PreviewCfg) -> (Option<Vec<u8>>, Analysis) {
    let (w, h) = (f.meta.format.w as usize, f.meta.format.h as usize);
    let (r, sx, sy) = match cfg.zoom {
        Some((cx, cy)) => {
            let (zw, zh) = (cfg.max_w.min(w).min(960), h.min(600));
            let at = |c: f64, full: usize, z: usize| ((c.clamp(0.0, 1.0) * full as f64) as usize).saturating_sub(z / 2).min(full - z) & !1;
            (Rect { x: at(cx, w, zw), y: at(cy, h, zh), w: zw, h: zh }, 1, 1)
        }
        None => {
            let s = w.div_ceil(cfg.max_w).max(h.div_ceil(1600));
            // Thin ROIs keep all their lines; the page stretches them.
            (Rect { x: 0, y: 0, w, h }, s, if h <= 128 { 1 } else { s })
        }
    };
    let mut img = thumbnail(f, r, sx, sy);
    let ch = img.ch;
    let Px::U8(v) = &mut img.px else { unreachable!() };
    let mut hist = vec![vec![0u32; 256]; ch];
    let mut saturated = 0usize;
    for p in v.chunks_exact(ch) {
        for (c, x) in p.iter().enumerate() {
            hist[c][*x as usize] += 1;
        }
        saturated += p.iter().any(|x| *x >= 254) as usize;
    }
    let n = v.len() / ch;
    let an = Analysis {
        saturated_pct: saturated as f64 * 100.0 / n.max(1) as f64,
        focus: focus(v, img.w, img.h, ch),
        // Thin ROIs are not reduced equally in both directions, and show no line anyway.
        tilt: if cfg.level && sx == sy { crate::level::tilt(v, img.w, img.h, ch) } else { [None; 2] },
        hist,
        view: [r.x, r.y, r.w, r.h],
    };
    if cfg.stretch {
        stretch(v, &an.hist);
    }
    (encode_jpeg(&img, cfg.quality).ok().map(|j| [&[0u8], &j[..]].concat()), an)
}

/// Horizontal gradient energy normalised by brightness: higher means sharper. Works on any height.
fn focus(v: &[u8], w: usize, h: usize, ch: usize) -> f64 {
    let g = ch / 2; // green, or the only channel
    let (mut e, mut sum, mut n) = (0f64, 0f64, 0u64);
    for row in v.chunks_exact(w * ch).take(h) {
        for x in 1..w.saturating_sub(1) {
            let [a, b, c] = [x - 1, x, x + 1].map(|i| row[i * ch + g] as f64);
            e += (2.0 * b - a - c).powi(2);
            sum += b;
            n += 1;
        }
    }
    if n == 0 || sum == 0.0 { 0.0 } else { (e / n as f64) / (sum / n as f64) * 100.0 }
}

fn stretch(v: &mut [u8], hist: &[Vec<u32>]) {
    let total: Vec<u64> = (0..256).map(|i| hist.iter().map(|c| c[i] as u64).sum()).collect();
    let n: u64 = total.iter().sum();
    let cut = n / 200;
    let edge = |levels: &[usize]| {
        let mut acc = 0;
        levels.iter().copied().find(|i| { acc += total[*i]; acc > cut }).unwrap_or(0)
    };
    let up: Vec<usize> = (0..256).collect();
    let down: Vec<usize> = (0..256).rev().collect();
    let (lo, hi) = (edge(&up), edge(&down));
    if hi > lo {
        for p in v {
            *p = ((p.saturating_sub(lo as u8) as usize * 255 / (hi - lo)).min(255)) as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_trusted_hosts() {
        let ok = |host: &str| {
            let mut h = HeaderMap::new();
            h.insert(header::HOST, host.parse().unwrap());
            trusted_host(&h, &["raspberrypi.local".into()])
        };
        for h in ["127.0.0.1:8080", "192.168.1.20", "[::1]:8080", "localhost:8080", "RaspberryPi.local:8080"] {
            assert!(ok(h), "{h}");
        }
        for h in ["evil.test", "evil.test:8080", "127.0.0.1.evil.test:8080", "localhost.evil.test", "raspberrypi.local.evil.test"] {
            assert!(!ok(h), "{h}");
        }
        assert!(!trusted_host(&HeaderMap::new(), &[]));
    }
}
