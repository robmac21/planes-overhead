//! The one page, in three views: the radar full-screen, the nearest flights
//! as a list on Tab, and one flight's details on Enter.

use crate::config::{Config, Source};
use crate::draw;
use crate::exe;
use crate::geo::{self, FRAME_H, FRAME_W, RANGES};
use crate::types;
use gh0st_app::gfx::color::hex;
use gh0st_app::gfx::{Canvas, Color, Rect, Theme};
use gh0st_app::prelude::*;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::Instant;

const W: usize = FRAME_W as usize;
const H: usize = FRAME_H as usize;
/// A new picture every 5 seconds close in; the wide ranges download more,
/// so they go every 10.
const POLL_MS: u64 = 5_000;
const POLL_WIDE_MS: u64 = 10_000;
const POLL_MAX_MS: u64 = 60_000;
/// Trail dots kept per plane: about a minute and a half at 5 s.
const TRAIL: usize = 18;
/// Route lookups go to the nearest this many flights (and the selected one).
const ROUTE_NEAREST: usize = 8;

const C_VIEW: u32 = 1;
const C_RANGE: u32 = 2;
const C_RELOAD: u32 = 3;
const C_DETAIL: u32 = 4;
const C_LABELS: u32 = 5;
const C_GROUND: u32 = 6;
const C_MAP: u32 = 7;
const C_AWAKE: u32 = 8;
const C_GPS: u32 = 9;
const C_PLACE: u32 = 10;

const ASK_PLACE: u32 = 1;

// The radar's plane colours, as on HomeFlightRadar. The map is always dark,
// so these stay the same in every palette.
const COMMERCIAL: Color = hex("#ffd24a");
const GENERAL: Color = hex("#ffffff");
const MILITARY: Color = hex("#ff5a5a");
const GROUND: Color = hex("#8a94a3");

/// The names of geo::RANGES, for the menu.
const RANGE_NAMES: [&str; 5] = ["3 nm", "5 nm", "10 nm", "25 nm", "50 nm"];

#[derive(Clone, Copy, PartialEq, Eq)]
enum View {
    Radar,
    List,
    Detail,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Finding {
    Gps,
    Place,
}

#[derive(Clone, Debug)]
struct Plane {
    hex: String,
    call: String,
    reg: String,
    typ: String,
    model: String,
    lat: f64,
    lon: f64,
    /// Feet; None on the ground.
    alt: Option<i64>,
    gs: f64,
    track: Option<f64>,
    vrate: i64,
    squawk: String,
    military: bool,
    category: String,
    dist: f64,
    bearing: f64,
}

impl Plane {
    /// What to call it: the callsign, else the registration, else the hex.
    fn name(&self) -> &str {
        if !self.call.is_empty() {
            &self.call
        } else if !self.reg.is_empty() {
            &self.reg
        } else {
            &self.hex
        }
    }

    fn emergency(&self) -> Option<&'static str> {
        match self.squawk.as_str() {
            "7500" => Some("hijack"),
            "7600" => Some("radio failure"),
            "7700" => Some("emergency"),
            _ => None,
        }
    }

    fn parse(p: &[&str]) -> Option<Plane> {
        // ac hex call reg type model lat lon alt gs track vrate squawk mil dist brg
        if p.len() < 16 {
            return None;
        }
        Some(Plane {
            hex: p[1].to_string(),
            call: p[2].to_string(),
            reg: p[3].to_string(),
            typ: p[4].to_string(),
            model: p[5].to_string(),
            lat: p[6].parse().ok()?,
            lon: p[7].parse().ok()?,
            alt: if p[8] == "gnd" { None } else { Some(p[8].parse().ok()?) },
            gs: p[9].parse().unwrap_or(0.0),
            track: p[10].parse().ok(),
            vrate: p[11].parse().unwrap_or(0),
            squawk: p[12].to_string(),
            military: p[13] == "1",
            dist: p[14].parse().unwrap_or(0.0),
            bearing: p[15].parse().unwrap_or(0.0),
            category: p.get(16).unwrap_or(&"").to_string(),
        })
    }
}

#[derive(Clone, Debug)]
struct Route {
    airline: String,
    from: String,
    from_city: String,
    from_ll: (f64, f64),
    to: String,
    to_city: String,
    to_ll: (f64, f64),
}

fn thousands(n: i64) -> String {
    let s = n.abs().to_string();
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    if n < 0 {
        format!("-{out}")
    } else {
        out
    }
}

fn alt_text(alt: Option<i64>) -> String {
    match alt {
        Some(a) => format!("{} ft", thousands(a)),
        None => "Ground".into(),
    }
}

fn dist_text(d: f64) -> String {
    if d < 10.0 {
        format!("{d:.1} nm")
    } else {
        format!("{d:.0} nm")
    }
}

pub struct App {
    dir: PathBuf,
    cfg: Config,
    view: View,
    /// Where Esc on the details goes back to.
    back_to: View,
    front: bool,

    // Finding home.
    loc_job: Option<Job>,
    finding: Finding,
    loc_status: Option<String>,
    loc_err: Option<String>,
    found: Option<(f64, f64, String)>,
    /// G was pressed: say how the GPS search ended.
    gps_asked: bool,

    // The flights.
    poll_job: Option<Job>,
    incoming: Vec<Plane>,
    got_src: Option<String>,
    planes: Vec<Plane>,
    loaded: bool,
    poll_err: Option<String>,
    /// The running poll's own error, kept until it ends.
    poll_new_err: Option<String>,
    fails: u32,
    feed: String,
    count_word: String,
    poll: Option<Timer>,
    poll_ms: u64,
    /// The plane the user picked with Up and Down; None follows the nearest.
    pinned: Option<String>,
    trails: HashMap<String, Vec<(f64, f64)>>,
    alerted: HashSet<String>,

    // Routes, by callsign: Some(None) means the database has none.
    routes: HashMap<String, Option<Route>>,
    route_job: Option<Job>,
    route_for: String,
    route_new: Option<Option<Route>>,

    // The map under the radar.
    map_job: Option<Job>,
    map_px: Option<Vec<u16>>,
    /// Zoom and top-left of the map in `map_px`.
    map_key: Option<(u8, i64, i64)>,
    map_new: Option<(Vec<u16>, i64, i64)>,
    /// Zoom and top-left the running map job is drawing.
    map_job_key: (u8, i64, i64),
    /// A map that failed to download: not tried again until Reload.
    map_failed: Option<(u8, i64, i64)>,
    map_err: Option<String>,

    // When each job started, and when the app last came back to the front.
    // Gh0st pauses an app (and its jobs) behind others; a download paused
    // mid-way fails on its timeout as soon as it wakes, which says nothing
    // about the network, so that failure is just tried again.
    poll_started: Instant,
    map_started: Instant,
    loc_started: Instant,
    resumed: Option<Instant>,
}

impl App {
    pub fn new() -> Self {
        App {
            dir: PathBuf::new(),
            cfg: Config::default(),
            view: View::Radar,
            back_to: View::Radar,
            front: true,
            loc_job: None,
            finding: Finding::Gps,
            loc_status: None,
            loc_err: None,
            found: None,
            gps_asked: false,
            poll_job: None,
            incoming: Vec::new(),
            got_src: None,
            planes: Vec::new(),
            loaded: false,
            poll_err: None,
            poll_new_err: None,
            fails: 0,
            feed: "adsb.lol".into(),
            count_word: String::new(),
            poll: None,
            poll_ms: 0,
            pinned: None,
            trails: HashMap::new(),
            alerted: HashSet::new(),
            routes: HashMap::new(),
            route_job: None,
            route_for: String::new(),
            route_new: None,
            map_job: None,
            map_px: None,
            map_key: None,
            map_new: None,
            map_job_key: (0, 0, 0),
            map_failed: None,
            map_err: None,
            poll_started: Instant::now(),
            map_started: Instant::now(),
            loc_started: Instant::now(),
            resumed: None,
        }
    }

    fn cache(&self) -> String {
        self.dir.join("cache").to_string_lossy().into_owned()
    }

    fn zoom(&self) -> u8 {
        geo::zoom_for(self.cfg.range)
    }

    /// True when a job that started at `t` was paused part-way: the app went
    /// behind and came back while it ran.
    fn paused_during(&self, t: Instant) -> bool {
        self.resumed.is_some_and(|r| r > t)
    }

    /// The selected plane's index in `planes`, if there are any.
    fn sel(&self) -> Option<usize> {
        if self.planes.is_empty() {
            return None;
        }
        let i = self
            .pinned
            .as_ref()
            .and_then(|h| self.planes.iter().position(|p| &p.hex == h))
            .unwrap_or(0);
        Some(i)
    }

    fn selected(&self) -> Option<&Plane> {
        self.sel().map(|i| &self.planes[i])
    }

    /// The plane's route, if the database has one that fits where it is.
    fn route_of(&self, p: &Plane) -> Option<&Route> {
        let r = self.routes.get(&p.call)?.as_ref()?;
        geo::route_plausible(
            p.lat,
            p.lon,
            p.track,
            p.gs,
            r.from_ll.0,
            r.from_ll.1,
            r.to_ll.0,
            r.to_ll.1,
        )
        .then_some(r)
    }

    // ------------------------------------------------------------ jobs

    fn locate(&mut self, cx: &mut Cx) {
        let exe = exe();
        let baud = self.cfg.gps_baud.to_string();
        self.finding = Finding::Gps;
        self.found = None;
        self.loc_err = None;
        self.loc_status = Some("Looking for a GPS receiver".into());
        self.loc_started = Instant::now();
        self.loc_job = Some(cx.spawn(&[exe.as_str(), "--locate", self.cfg.gps_device.as_str(), baud.as_str()]));
        cx.redraw();
    }

    fn geocode(&mut self, query: &str, cx: &mut Cx) {
        let exe = exe();
        self.finding = Finding::Place;
        self.found = None;
        self.loc_err = None;
        self.loc_status = Some(format!("Looking up {query}"));
        self.loc_job = Some(cx.spawn(&[exe.as_str(), "--geocode", query]));
        cx.redraw();
    }

    fn fetch(&mut self, cx: &mut Cx) {
        let Some((lat, lon)) = self.cfg.location() else { return };
        if self.poll_job.is_some() {
            return;
        }
        let exe = exe();
        let (lat, lon) = (format!("{lat:.4}"), format!("{lon:.4}"));
        let range = self.cfg.range.to_string();
        self.incoming.clear();
        self.got_src = None;
        self.poll_new_err = None;
        self.poll_started = Instant::now();
        self.poll_job = Some(cx.spawn(&[
            exe.as_str(),
            "--planes",
            lat.as_str(),
            lon.as_str(),
            range.as_str(),
            self.feed.as_str(),
        ]));
    }

    fn lookup_route(&mut self, cx: &mut Cx) {
        if self.route_job.is_some() {
            return;
        }
        let sel = self.selected().cloned();
        let next = sel
            .iter()
            .chain(self.planes.iter().take(ROUTE_NEAREST))
            .find(|p| geo::looks_commercial(&p.call) && !self.routes.contains_key(&p.call))
            .map(|p| p.call.clone());
        let Some(cs) = next else { return };
        if self.routes.len() > 300 {
            self.routes.clear();
        }
        let exe = exe();
        self.route_new = None;
        self.route_for = cs.clone();
        self.route_job = Some(cx.spawn(&[exe.as_str(), "--route", cs.as_str()]));
    }

    fn load_map(&mut self, cx: &mut Cx) {
        if !self.cfg.map || self.map_job.is_some() {
            return;
        }
        let Some((lat, lon)) = self.cfg.location() else { return };
        let z = self.zoom();
        let (x0, y0) = geo::origin(lat, lon, z);
        if self.map_key == Some((z, x0, y0)) || self.map_failed == Some((z, x0, y0)) {
            return;
        }
        let exe = exe();
        let (la, lo, zs) = (format!("{lat:.4}"), format!("{lon:.4}"), z.to_string());
        let cache = self.cache();
        self.map_new = None;
        self.map_err = None;
        self.map_job_key = (z, x0, y0);
        self.map_started = Instant::now();
        self.map_job = Some(cx.spawn(&[
            exe.as_str(),
            "--map",
            la.as_str(),
            lo.as_str(),
            zs.as_str(),
            cache.as_str(),
        ]));
    }

    /// Polls only while the app is in front and knows where home is, and
    /// slows down while the feeds fail.
    fn schedule(&mut self, cx: &mut Cx) {
        let base = if self.cfg.range >= 25 { POLL_WIDE_MS } else { POLL_MS };
        let ms = (base << self.fails.min(4)).min(POLL_MAX_MS);
        let want = self.front && self.cfg.location().is_some();
        if let Some(t) = self.poll {
            if !want || ms != self.poll_ms {
                cx.cancel(t);
                self.poll = None;
            }
        }
        if want && self.poll.is_none() {
            self.poll = Some(cx.every(ms));
            self.poll_ms = ms;
        }
        cx.keep_awake(self.front && self.cfg.awake);
    }

    fn set_range(&mut self, d: i32, cx: &mut Cx) {
        let i = RANGES.iter().position(|(r, _)| *r == self.cfg.range).unwrap_or(2) as i32;
        let j = (i + d).clamp(0, RANGES.len() as i32 - 1);
        if i == j {
            cx.toast(if d > 0 { "Widest range" } else { "Closest range" });
            return;
        }
        self.cfg.range = RANGES[j as usize].0;
        self.cfg.save(&self.dir);
        cx.toast(&format!("Range {} nm", self.cfg.range));
        self.load_map(cx);
        self.fetch(cx);
        self.schedule(cx);
    }

    fn move_sel(&mut self, d: i32, cx: &mut Cx) {
        let Some(i) = self.sel() else { return };
        let n = self.planes.len() as i32;
        let j = (i as i32 + d).rem_euclid(n) as usize;
        self.pinned = Some(self.planes[j].hex.clone());
        self.lookup_route(cx);
        cx.redraw();
    }

    fn located(&mut self, lat: f64, lon: f64, name: String, cx: &mut Cx) {
        let moved = match self.cfg.location() {
            // About a kilometre: GPS jitter shouldn't reload everything.
            Some((a, b)) => (a - lat).abs() > 0.01 || (b - lon).abs() > 0.01,
            None => true,
        };
        if self.finding == Finding::Place {
            self.cfg.source = Source::Place;
        }
        self.cfg.lat = Some(lat);
        self.cfg.lon = Some(lon);
        self.cfg.name = name;
        self.cfg.save(&self.dir);
        if moved {
            self.planes.clear();
            self.trails.clear();
            self.loaded = false;
            self.pinned = None;
            self.fetch(cx);
        }
        // Even a small move shifts the map a few pixels: draw it again for
        // the new centre. The old one stays up, shifted, until it's ready.
        self.load_map(cx);
        self.schedule(cx);
    }

    fn ask_place(&mut self, cx: &mut Cx) {
        let d = Dialog::text("Set home", "City, ZIP, or lat,lon").line("Like: Boston, MA  ·  19103  ·  40.7,-74.0");
        cx.ask(ASK_PLACE, d);
    }

    /// A poll came back: show it, keep the trails, raise any emergency.
    fn take_planes(&mut self, cx: &mut Cx) {
        let mut list = std::mem::take(&mut self.incoming);
        if !self.cfg.ground {
            list.retain(|p| p.alt.is_some());
        }
        for p in &list {
            let t = self.trails.entry(p.hex.clone()).or_default();
            if t.last().map(|&(a, b)| (a, b) != (p.lat, p.lon)).unwrap_or(true) {
                t.push((p.lat, p.lon));
                if t.len() > TRAIL {
                    t.remove(0);
                }
            }
        }
        let seen: HashSet<&str> = list.iter().map(|p| p.hex.as_str()).collect();
        self.trails.retain(|h, _| seen.contains(h.as_str()));
        for p in &list {
            if let Some(what) = p.emergency() {
                if self.alerted.insert(p.hex.clone()) {
                    cx.sound(Sound::Notice);
                    cx.toast_tone(Tone::Critical, &format!("{} squawking {} ({what})", p.name(), p.squawk));
                }
            }
        }
        self.alerted.retain(|h| seen.contains(h.as_str()));
        self.planes = list;
        self.loaded = true;
        self.count_word = self.planes.len().to_string();
    }

    // ------------------------------------------------------------ drawing

    /// Where a point lands on the radar, in screen pixels.
    fn project(&self, a: Rect, lat: f64, lon: f64) -> Option<(f32, f32)> {
        let (hlat, hlon) = self.cfg.location()?;
        let z = self.zoom();
        let (x0, y0) = geo::origin(hlat, hlon, z);
        let (wx, wy) = geo::world_px(lat, lon, z);
        Some((
            (a.x as f64 + wx - x0 as f64) as f32,
            (a.y as f64 + wy - y0 as f64) as f32,
        ))
    }

    /// A plane's colour on the radar: yellow for airlines, red for military
    /// and emergencies, white for everything else, grey on the ground.
    fn map_colour(&self, p: &Plane) -> Color {
        if p.emergency().is_some() || p.military {
            MILITARY
        } else if p.alt.is_none() {
            GROUND
        } else if geo::looks_commercial(&p.call) {
            COMMERCIAL
        } else {
            GENERAL
        }
    }

    /// A plane's name in the list and details, in the palette's colours so
    /// it reads on light themes too.
    fn plane_colour(&self, t: &Theme, p: &Plane) -> Color {
        if p.emergency().is_some() || p.military {
            t.c.critical
        } else if p.alt.is_none() {
            t.c.muted
        } else {
            t.c.fg
        }
    }

    fn draw_radar(&self, ui: &mut Ui) {
        let a = ui.area();
        let t = *ui.theme();
        let Some((hlat, hlon)) = self.cfg.location() else {
            return self.draw_waiting(ui);
        };
        let z = self.zoom();
        let (x0, y0) = geo::origin(hlat, hlon, z);
        let sel = self.sel();
        let c = ui.canvas();

        // The map, or a plain background until it comes. A map drawn for a
        // slightly different centre at this zoom (home just moved) is shown
        // shifted into place while the new one is made.
        match (&self.map_px, self.map_key) {
            (Some(px), Some((mz, mx0, my0))) if self.cfg.map && mz == z => {
                let (dx, dy) = (mx0 - x0, my0 - y0);
                if (dx, dy) != (0, 0) {
                    c.fill(a, t.c.bg);
                }
                if dx.abs() < W as i64 && dy.abs() < H as i64 {
                    c.blit565(a.x + dx as i32, a.y + dy as i32, W as i32, H as i32, W, px)
                }
            }
            _ => c.fill(a, t.c.bg),
        }

        // Range rings round home.
        let (hx, hy) = self
            .project(a, hlat, hlon)
            .unwrap_or((a.x as f32 + 160.0, a.y as f32 + 85.0));
        let r = self.cfg.range as f32 * geo::px_per_nm(hlat, z) as f32;
        draw::ring(c, hx, hy, r, t.c.accent, 110);
        draw::ring(c, hx, hy, r / 2.0, t.c.accent, 70);
        let s = t.f.small;
        let rl = format!("{} nm", self.cfg.range);
        let (lx, ly) = (hx + r * 0.72 + 3.0, hy - r * 0.72);
        s.draw(c, lx as i32, ly as i32, &rl, t.c.muted);

        // Trails, fading out behind each plane.
        for p in &self.planes {
            let Some(tr) = self.trails.get(&p.hex) else { continue };
            let n = tr.len();
            for (k, &(la, lo)) in tr.iter().enumerate().take(n.saturating_sub(1)) {
                if let Some((x, y)) = self.project(a, la, lo) {
                    let alpha = (40 + 140 * (k + 1) / n.max(1)) as u8;
                    c.blend_px(x.round() as i32, y.round() as i32, t.c.soft(), alpha);
                }
            }
        }

        // Planes, farthest first so the near ones sit on top; the selected
        // one last of all.
        let order: Vec<usize> = (0..self.planes.len())
            .rev()
            .filter(|i| Some(*i) != sel)
            .chain(sel)
            .collect();
        // Where each plane on screen landed, for its label.
        let mut pos: Vec<(usize, i32, i32)> = Vec::new();
        for i in order {
            let p = &self.planes[i];
            let Some((x, y)) = self.project(a, p.lat, p.lon) else {
                continue;
            };
            if x < (a.x - 10) as f32
                || x > (a.x + a.w + 10) as f32
                || y < (a.y - 10) as f32
                || y > (a.y + a.h + 10) as f32
            {
                continue;
            }
            let is_sel = Some(i) == sel;
            let col = self.map_colour(p);
            match (p.track, p.alt) {
                (Some(tr), Some(_)) => draw::plane(c, x, y, tr as f32, if is_sel { 11.0 } else { 9.0 }, col, t.c.bg),
                _ => draw::dot(c, x, y, 2.0, col, t.c.bg),
            }
            if is_sel {
                draw::circle_line(c, x, y, 9.0, t.c.accent);
            }
            // An emergency gets a ring of its own, so it isn't taken for
            // just another military plane.
            if p.emergency().is_some() {
                draw::circle_line(c, x, y, 12.0, MILITARY);
                draw::circle_line(c, x, y, 13.0, MILITARY);
            }
            pos.push((i, x as i32, y as i32));
        }

        // Callsigns: the selected plane's, then emergencies, then the
        // nearest. Each goes in the first spot beside its plane that's
        // clear of the labels already placed; with none clear it's left out.
        if self.cfg.labels {
            let mut want: Vec<&(usize, i32, i32)> = pos.iter().collect();
            want.sort_by_key(|(i, _, _)| {
                let p = &self.planes[*i];
                (Some(*i) != sel, p.emergency().is_none(), *i)
            });
            let top = a.y + t.f.small.line * 2 + 4;
            let bottom = a.y + a.h - t.m.hint_h - t.f.small.line - 4;
            let mut placed: Vec<Rect> = Vec::new();
            for &&(i, x, y) in want.iter().take(12) {
                let p = &self.planes[i];
                let is_sel = Some(i) == sel;
                let f = if is_sel { t.f.small_bold } else { t.f.small };
                let w = f.measure(p.name()) + 2;
                let h = f.line;
                let spots = [
                    (x + 8, y - 2),
                    (x + 8, y - h + 2),
                    (x - 8 - w, y - 2),
                    (x - 8 - w, y - h + 2),
                    (x - w / 2, y + 8),
                ];
                let free = spots.iter().map(|&(lx, ly)| Rect::new(lx, ly, w, h)).find(|r| {
                    r.y >= top
                        && r.y + r.h <= bottom
                        && r.x >= a.x
                        && r.x + r.w <= a.x + a.w
                        && !placed.iter().any(|q| overlaps(*q, *r))
                });
                let Some(r) = free else { continue };
                let tc = if is_sel { t.c.accent } else { self.map_colour(p) };
                let base = r.y + f.ascent;
                // A dark shadow so the words read over the map.
                f.draw(c, r.x + 2, base + 1, p.name(), t.c.bg);
                f.draw(c, r.x + 1, base, p.name(), tc);
                placed.push(r);
            }
        }

        // Home.
        c.circle(hx, hy, 3.5, t.c.bg);
        c.circle(hx, hy, 2.2, t.c.accent);

        // The selected flight on a strip across the top.
        let f = t.f.small;
        let fb = t.f.small_bold;
        let right = a.x + a.w - t.m.margin;
        let left = a.x + t.m.margin;
        let route = self.selected().and_then(|p| self.route_of(p));
        let lines = if route.is_some() { 2 } else { 1 };
        let strip = Rect::new(a.x, a.y, a.w, f.line * lines + 4);
        c.fill_alpha(strip, t.c.bg, 175);
        let base = a.y + 2 + f.ascent;
        match self.selected() {
            Some(p) => {
                let where_ = format!("{} {}", dist_text(p.dist), geo::compass(p.bearing));
                let ww = f.measure(&where_);
                f.draw(c, right - ww, base, &where_, t.c.fg);
                let end = fb.draw(c, left, base, p.name(), self.map_colour(p));
                let mut info = Vec::new();
                if !p.typ.is_empty() {
                    info.push(p.typ.clone());
                }
                info.push(alt_text(p.alt));
                if p.alt.is_some() {
                    info.push(format!("{:.0} kt", p.gs));
                }
                let line = format!("  {}", info.join(" · "));
                f.draw_elided(c, end, base, &line, right - ww - 8 - end, t.c.fg);
                if let Some(r) = route {
                    let txt = format!("{} to {}", place(&r.from_city, &r.from), place(&r.to_city, &r.to));
                    f.draw_elided(c, left, base + f.line, &txt, right - left, t.c.soft());
                }
            }
            None => {
                let name = if self.cfg.name.is_empty() {
                    "Home"
                } else {
                    self.cfg.name.as_str()
                };
                f.draw_elided(c, left, base, name, right - left, t.c.fg);
            }
        }

        // Status and credits just above the chips.
        let foot = a.y + a.h - t.m.hint_h - 4;
        let note = if let (Some(_), Some(st)) = (&self.loc_job, &self.loc_status) {
            // Looking for home (G or Set home): the radar has no top bar to
            // say so, so it goes here.
            format!("{st}…")
        } else if let Some(e) = &self.poll_err {
            e.clone()
        } else if !self.loaded {
            "Looking for planes…".to_string()
        } else if self.planes.is_empty() {
            format!("No planes within {} nm right now", self.cfg.range * 2)
        } else {
            String::new()
        };
        let credit = if self.cfg.map {
            format!("{} · ©OpenStreetMap", self.feed)
        } else {
            self.feed.clone()
        };
        let cw = f.measure(&credit);
        let row = Rect::new(a.x, foot - f.ascent - 2, a.w, f.line + 2);
        c.fill_alpha(row, t.c.bg, 150);
        f.draw(c, right - cw, foot, &credit, t.c.muted);
        if !note.is_empty() {
            let tone = if self.poll_err.is_some() { t.c.warning } else { t.c.fg };
            f.draw_elided(c, left, foot, &note, right - cw - 10 - left, tone);
        }
    }

    /// No home yet: what's happening, or what to do.
    fn draw_waiting(&self, ui: &mut Ui) {
        let a = ui.area();
        let t = *ui.theme();
        ui.canvas().fill(a, t.c.bg);
        ui.space(t.m.bar_h);
        if let Some(s) = &self.loc_status {
            ui.message("globe", &format!("{s}…"));
        } else {
            let why = self
                .loc_err
                .as_deref()
                .unwrap_or("Planes Overhead needs to know where home is");
            ui.notice(
                "globe",
                Some(Tone::Info),
                "Where's home?",
                why,
                &[("L", "set home"), ("G", "GPS")],
            );
        }
    }

    fn draw_list(&self, ui: &mut Ui) {
        if self.cfg.location().is_none() {
            return self.draw_waiting(ui);
        }
        if self.planes.is_empty() {
            match &self.poll_err {
                Some(e) => ui.notice("plane", Some(Tone::Warning), "No flight data", e, &[("R", "try again")]),
                None if !self.loaded => ui.message("plane", "Looking for planes…"),
                None => ui.message(
                    "plane",
                    &format!("No planes within {} nm right now", self.cfg.range * 2),
                ),
            }
            return;
        }
        let a = ui.area();
        let t = *ui.theme();
        let c: &mut Canvas = ui.canvas();
        let (b, s) = (t.f.body_bold, t.f.small);
        let m = t.m.margin;
        let row_h = b.line + 3;
        let rows = ((a.h - 2) / row_h).max(1) as usize;
        let sel = self.sel().unwrap_or(0);
        let first = sel.saturating_sub(rows - 1).min(self.planes.len().saturating_sub(rows));
        let right = a.x + a.w - m;
        let dist_w = s.measure("88.8 nm NW");
        let alt_r = right - dist_w - 14;
        for (k, p) in self.planes.iter().enumerate().skip(first).take(rows) {
            let y = a.y + 1 + (k - first) as i32 * row_h;
            let r = Rect::new(a.x + 2, y, a.w - 4, row_h - 1);
            if k == sel {
                c.round_rect(r, t.m.radius, t.c.surface);
                c.fill(Rect::new(a.x + 2, y + 3, 3, row_h - 7), t.c.accent);
            }
            let base = y + (row_h - 1 - b.line) / 2 + b.ascent;
            let sbase = base - 1;
            let col = self.plane_colour(&t, p);
            b.draw_elided(c, a.x + m + 4, base, p.name(), 86, col);
            // A known route beats the type.
            let mid = match self.route_of(p) {
                Some(r) => format!("{}-{}", r.from, r.to),
                None => p.typ.clone(),
            };
            s.draw_elided(c, a.x + m + 94, sbase, &mid, alt_r - 44 - (a.x + m + 94), t.c.soft());
            let alt = match p.alt {
                Some(x) => thousands(x),
                None => "Ground".into(),
            };
            let aw = s.measure(&alt);
            s.draw(c, alt_r - aw, sbase, &alt, t.c.fg);
            if p.vrate.abs() >= 300 && p.alt.is_some() {
                let tone = if p.vrate > 0 { t.c.ok } else { t.c.info };
                draw::climb(c, alt_r + 3, sbase - 1, p.vrate > 0, 6, tone);
            }
            let d = format!("{} {}", dist_text(p.dist), geo::compass(p.bearing));
            let dw = s.measure(&d);
            s.draw(c, right - dw, sbase, &d, t.c.soft());
        }
        // Where the list is, when it doesn't all fit.
        if self.planes.len() > rows {
            let track = a.h - 4;
            let th = (track * rows as i32 / self.planes.len() as i32).max(6);
            let ty = a.y + 2 + (track - th) * first as i32 / (self.planes.len() - rows).max(1) as i32;
            c.fill(Rect::new(a.x + a.w - 2, ty, 2, th), t.c.border);
        }
    }

    fn draw_detail(&self, ui: &mut Ui) {
        let Some(p) = self.selected() else {
            return self.draw_list(ui);
        };
        let a = ui.area();
        let t = *ui.theme();
        let route = self.route_of(p).cloned();
        let lookup = self.route_job.is_some() && self.route_for == p.call;
        let c: &mut Canvas = ui.canvas();
        let m = t.m.margin + 2;
        let right = a.x + a.w - m;

        // The callsign, and the airline beside it when the route says.
        let title = t.f.title;
        let s = t.f.small;
        let body = t.f.body_bold;
        let top = a.y + 2;
        let end = title.draw(c, a.x + m, top + title.ascent, p.name(), self.plane_colour(&t, p));
        if let Some(r) = route.as_ref().filter(|r| !r.airline.is_empty()) {
            s.draw_elided(c, end + 8, top + title.ascent, &r.airline, right - end - 8, t.c.soft());
        }

        // The aircraft in words, then its kind, type code and registration.
        let (name, kind) = types::describe(&p.typ, &p.model, &p.category, p.military);
        let mut y = top + title.line + 1;
        let base = y + body.ascent;
        let name = if name.is_empty() {
            "Unknown aircraft".to_string()
        } else {
            name
        };
        let nw = body.measure(&name).min(right - a.x - m);
        body.draw_elided(c, a.x + m, base, &name, right - a.x - m, t.c.fg);
        let mut extra: Vec<&str> = Vec::new();
        if let Some(k) = kind {
            extra.push(k.words());
        }
        if !p.typ.is_empty() && p.typ != name {
            extra.push(&p.typ);
        }
        if !p.reg.is_empty() && p.reg != p.name() {
            extra.push(&p.reg);
        }
        let x2 = a.x + m + nw + 8;
        if !extra.is_empty() && x2 < right - 20 {
            s.draw_elided(c, x2, base, &extra.join(" · "), right - x2, t.c.soft());
        }
        y += body.line;

        // Where it's going.
        let line = match &route {
            Some(r) => format!("{} to {}", place(&r.from_city, &r.from), place(&r.to_city, &r.to)),
            None if lookup => "Looking up the route…".into(),
            None if geo::looks_commercial(&p.call) => "Route not known".into(),
            None => String::new(),
        };
        if !line.is_empty() {
            s.draw_elided(c, a.x + m, y + s.ascent, &line, right - a.x - m, t.c.soft());
            y += s.line;
        }

        // Two columns of readings.
        let climb = if p.alt.is_none() {
            "-".to_string()
        } else if p.vrate.abs() < 100 {
            "Level".to_string()
        } else {
            format!("{}{} fpm", if p.vrate > 0 { "+" } else { "" }, thousands(p.vrate))
        };
        let heading = p
            .track
            .map(|h| format!("{h:.0}° {}", geo::compass(h)))
            .unwrap_or_else(|| "-".into());
        let from_home = format!("{} {}", dist_text(p.dist), geo::compass(p.bearing));
        let mut squawk = if p.squawk.is_empty() {
            "-".to_string()
        } else {
            p.squawk.clone()
        };
        if let Some(e) = p.emergency() {
            squawk = format!("{squawk} {e}");
        }
        let left = [
            ("Altitude", alt_text(p.alt)),
            ("Speed", format!("{:.0} kt", p.gs)),
            ("Climb", climb),
        ];
        let right_col = [("Distance", from_home), ("Heading", heading), ("Squawk", squawk)];
        let gy = y + 4;
        let row_h = body.line + 1;
        let colw = (a.w - 2 * m - 10) / 2;
        let cell = |c: &mut Canvas, x: i32, y: i32, label: &str, value: &str, tone: Color| {
            let base = y + body.ascent;
            s.draw(c, x, base, label, t.c.muted);
            let vw = body.measure(value).min(colw - 50);
            body.draw_elided(c, x + colw - vw, base, value, colw - 50, tone);
        };
        for (k, ((l1, v1), (l2, v2))) in left.iter().zip(right_col.iter()).enumerate() {
            let yy = gy + k as i32 * row_h;
            if yy + row_h > a.y + a.h {
                break;
            }
            cell(c, a.x + m, yy, l1, v1, t.c.fg);
            let tone = if k == 2 && p.emergency().is_some() {
                t.c.critical
            } else {
                t.c.fg
            };
            cell(c, a.x + m + colw + 10, yy, l2, v2, tone);
        }
    }
}

fn overlaps(a: Rect, b: Rect) -> bool {
    a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
}

/// "Boston (BOS)", or the code alone when the city isn't known.
fn place(city: &str, code: &str) -> String {
    match (city.is_empty(), code.is_empty()) {
        (false, false) => format!("{city} ({code})"),
        (false, true) => city.to_string(),
        _ => code.to_string(),
    }
}

impl Page for App {
    fn title(&self) -> &str {
        match self.view {
            View::Radar => "Overhead",
            View::List => "Nearby",
            View::Detail => self.selected().map(|p| p.name()).unwrap_or("Flight"),
        }
    }

    fn icon(&self) -> &str {
        "plane"
    }

    fn context(&self) -> Option<&str> {
        (!self.cfg.name.is_empty()).then_some(self.cfg.name.as_str())
    }

    fn status(&self) -> Option<(&str, Tone)> {
        if self.poll_err.is_some() {
            Some(("OFF", Tone::Warning))
        } else if self.loc_job.is_some() && self.finding == Finding::Gps {
            Some(("GPS…", Tone::Info))
        } else if self.loaded {
            Some((self.count_word.as_str(), Tone::Ok))
        } else {
            None
        }
    }

    fn about(&self) -> &str {
        "Live flights around your house: a radar centred on home, the nearest flights on Tab, \
         and a flight's details on Enter. Up and Down pick a plane; Right or = zooms in and Left or - \
         zooms out, over ranges from 3 to 50 nautical miles. Airlines show yellow, general aviation white \
         and military red; a plane in an emergency (squawk 7500, 7600 or 7700) gets a red ring. Home comes from a GPS receiver or a place \
         you set with L. Flights: adsb.lol, or adsb.fi when it's down (ODbL). Routes: adsbdb.com. \
         Map: © OpenStreetMap contributors. Place names: Open-Meteo and OpenStreetMap Nominatim."
    }

    fn bars(&self) -> Bars {
        match self.view {
            // The radar takes the whole screen; the chips lie over its foot.
            View::Radar if self.cfg.location().is_some() => Bars::actions().over(),
            _ => Bars::top(),
        }
    }

    fn start(&mut self, cx: &mut Cx) {
        self.dir = cx.data_dir();
        self.cfg = Config::load(&self.dir);
        if self.cfg.location().is_some() {
            self.load_map(cx);
            self.fetch(cx);
        }
        if self.cfg.source == Source::Gps {
            self.locate(cx);
        }
        self.schedule(cx);
    }

    fn draw(&self, ui: &mut Ui) {
        match self.view {
            View::Radar => self.draw_radar(ui),
            View::List => self.draw_list(ui),
            View::Detail => self.draw_detail(ui),
        }
    }

    fn commands(&self, c: &mut Commands) {
        let any = !self.planes.is_empty();
        c.group("View");
        c.add(match self.view {
            View::Radar => Command::action(C_VIEW, "Nearest flights")
                .keys("Tab")
                .chip(5, "list", "List"),
            _ => Command::action(C_VIEW, "Radar").keys("Tab").chip(5, "plane", "Radar"),
        });
        let ri = RANGES.iter().position(|(r, _)| *r == self.cfg.range).unwrap_or(2);
        c.add(
            Command::choice(C_RANGE, "Range", RANGE_NAMES[ri])
                .keys("- =")
                .chip(6, "radar", "Range"),
        );
        c.add(
            Command::action(C_RELOAD, "Reload")
                .keys("r")
                .chip(7, "refresh-cw", "Reload"),
        );
        c.add(
            Command::action(C_DETAIL, "Flight details")
                .keys("i")
                .opens()
                .enabled(any),
        );
        c.group("Show");
        c.add(Command::toggle(C_LABELS, "Callsigns on the radar", self.cfg.labels).keys("k"));
        c.add(Command::toggle(C_GROUND, "Planes on the ground", self.cfg.ground).keys("o"));
        c.add(Command::toggle(C_MAP, "Map", self.cfg.map).keys("m"));
        c.add(Command::toggle(C_AWAKE, "Keep the screen on", self.cfg.awake).keys("w"));
        c.group("Home");
        c.add(Command::action(C_GPS, "Use GPS").keys("g"));
        c.add(Command::action(C_PLACE, "Set home").keys("l").opens());
    }

    fn command(&mut self, id: u32, step: Step, cx: &mut Cx) {
        match id {
            C_VIEW => {
                self.view = if self.view == View::Radar {
                    View::List
                } else {
                    View::Radar
                };
            }
            C_RANGE => {
                // The chip runs it forward and wraps back to the closest.
                match step {
                    // - zooms out to a wider range, = (the + key) zooms in.
                    Step::Prev => self.set_range(1, cx),
                    Step::Next => self.set_range(-1, cx),
                    _ => {
                        if self.cfg.range == RANGES[RANGES.len() - 1].0 {
                            self.set_range(-(RANGES.len() as i32), cx);
                        } else {
                            self.set_range(1, cx);
                        }
                    }
                }
            }
            C_RELOAD => {
                if self.cfg.location().is_none() {
                    self.ask_place(cx);
                } else {
                    self.fails = 0;
                    self.map_failed = None;
                    self.load_map(cx);
                    self.fetch(cx);
                    self.schedule(cx);
                }
            }
            C_DETAIL => {
                if self.view != View::Detail && self.selected().is_some() {
                    self.back_to = self.view;
                    self.view = View::Detail;
                    self.lookup_route(cx);
                }
            }
            C_LABELS => {
                self.cfg.labels = !self.cfg.labels;
                self.cfg.save(&self.dir);
            }
            C_GROUND => {
                self.cfg.ground = !self.cfg.ground;
                self.cfg.save(&self.dir);
                self.fetch(cx);
            }
            C_MAP => {
                self.cfg.map = !self.cfg.map;
                self.cfg.save(&self.dir);
                self.map_failed = None;
                self.load_map(cx);
            }
            C_AWAKE => {
                self.cfg.awake = !self.cfg.awake;
                self.cfg.save(&self.dir);
                self.schedule(cx);
            }
            C_GPS => {
                self.gps_asked = true;
                cx.toast_tone(Tone::Info, "Finding your location with GPS…");
                self.cfg.source = Source::Gps;
                self.cfg.save(&self.dir);
                self.locate(cx);
            }
            C_PLACE => self.ask_place(cx),
            _ => {}
        }
        cx.redraw();
    }

    fn key(&mut self, key: Key, cx: &mut Cx) {
        match key {
            Key::Up => self.move_sel(-1, cx),
            Key::Down => self.move_sel(1, cx),
            // Right zooms in (a closer range), Left zooms out.
            Key::Right if self.view == View::Radar => self.set_range(-1, cx),
            Key::Left if self.view == View::Radar => self.set_range(1, cx),
            Key::Enter if self.cfg.location().is_none() => self.ask_place(cx),
            Key::Enter => self.command(C_DETAIL, Step::Run, cx),
            _ => {}
        }
        cx.redraw();
    }

    fn back(&mut self, cx: &mut Cx) -> bool {
        cx.redraw();
        match self.view {
            View::Detail => {
                self.view = self.back_to;
                false
            }
            View::List => {
                self.view = View::Radar;
                false
            }
            // On the radar, Esc first lets go of a picked plane.
            View::Radar if self.pinned.is_some() => {
                self.pinned = None;
                false
            }
            View::Radar => true,
        }
    }

    fn answer(&mut self, id: u32, answer: Answer, cx: &mut Cx) {
        if let (ASK_PLACE, Answer::Yes(text)) = (id, answer) {
            let q = text.trim().to_string();
            if !q.is_empty() {
                self.geocode(&q, cx);
            }
        }
    }

    fn timer(&mut self, timer: Timer, cx: &mut Cx) {
        if Some(timer) == self.poll {
            self.fetch(cx);
        }
    }

    fn job(&mut self, job: Job, event: JobEvent, cx: &mut Cx) {
        if Some(job) == self.loc_job {
            match event {
                JobEvent::Line(line) => {
                    let p: Vec<&str> = line.split('\t').collect();
                    match p.as_slice() {
                        ["status", s, ..] => self.loc_status = Some(s.to_string()),
                        ["loc", lat, lon, name, ..] => {
                            if let (Ok(a), Ok(b)) = (lat.parse(), lon.parse()) {
                                self.found = Some((a, b, name.to_string()));
                            }
                        }
                        ["err", e, ..] => self.loc_err = Some(e.to_string()),
                        _ => {}
                    }
                }
                JobEvent::Done(_) => {
                    self.loc_job = None;
                    self.loc_status = None;
                    match self.found.take() {
                        Some((lat, lon, name)) => {
                            if self.finding == Finding::Place {
                                cx.toast_tone(Tone::Ok, &name);
                            } else if std::mem::take(&mut self.gps_asked) {
                                cx.toast_tone(Tone::Ok, &format!("GPS: {name}"));
                            }
                            self.located(lat, lon, name, cx);
                        }
                        // The GPS search was paused part-way: start it again.
                        None if self.finding == Finding::Gps && self.paused_during(self.loc_started) => self.locate(cx),
                        None => {
                            let e = self
                                .loc_err
                                .clone()
                                .unwrap_or_else(|| "Couldn't find the location".into());
                            if self.finding == Finding::Place || std::mem::take(&mut self.gps_asked) {
                                cx.toast_tone(Tone::Critical, &e);
                            } else if self.cfg.location().is_some() {
                                // Keep the last home; say why it didn't move.
                                cx.toast(&e);
                            }
                        }
                    }
                }
            }
        } else if Some(job) == self.poll_job {
            match event {
                JobEvent::Line(line) => {
                    let p: Vec<&str> = line.split('\t').collect();
                    match p.first().copied() {
                        Some("ac") => {
                            if let Some(pl) = Plane::parse(&p) {
                                self.incoming.push(pl);
                            }
                        }
                        Some("src") => self.got_src = p.get(1).map(|s| s.to_string()),
                        Some("err") => self.poll_new_err = p.get(1).map(|s| s.to_string()),
                        _ => {}
                    }
                }
                JobEvent::Done(_) => {
                    self.poll_job = None;
                    let was = self.fails;
                    match self.got_src.take() {
                        Some(src) => {
                            self.feed = src;
                            self.poll_err = None;
                            self.fails = 0;
                            self.take_planes(cx);
                            self.lookup_route(cx);
                        }
                        // Paused part-way: not the network's fault; go again.
                        None if self.paused_during(self.poll_started) => self.fetch(cx),
                        None => {
                            self.fails += 1;
                            self.poll_err = Some(
                                self.poll_new_err
                                    .take()
                                    .unwrap_or_else(|| "No flight data came back".into()),
                            );
                        }
                    }
                    if self.fails != was {
                        self.schedule(cx);
                    }
                }
            }
        } else if Some(job) == self.route_job {
            match event {
                JobEvent::Line(line) => {
                    let p: Vec<&str> = line.split('\t').collect();
                    match p.as_slice() {
                        ["route", _cs, airline, from, from_city, flat, flon, to, to_city, tlat, tlon, ..] => {
                            let n = |s: &str| s.parse::<f64>().unwrap_or(0.0);
                            self.route_new = Some(Some(Route {
                                airline: airline.to_string(),
                                from: from.to_string(),
                                from_city: from_city.to_string(),
                                from_ll: (n(flat), n(flon)),
                                to: to.to_string(),
                                to_city: to_city.to_string(),
                                to_ll: (n(tlat), n(tlon)),
                            }))
                        }
                        ["noroute", ..] => self.route_new = Some(None),
                        _ => {}
                    }
                }
                JobEvent::Done(_) => {
                    self.route_job = None;
                    // A failed lookup isn't remembered, so it's tried again
                    // after the next poll.
                    if let Some(r) = self.route_new.take() {
                        let cs = std::mem::take(&mut self.route_for);
                        self.routes.insert(cs, r);
                        self.lookup_route(cx);
                    }
                }
            }
        } else if Some(job) == self.map_job {
            match event {
                JobEvent::Line(line) => {
                    let p: Vec<&str> = line.split('\t').collect();
                    match p.as_slice() {
                        ["map", path, x0, y0, ..] => {
                            if let (Some(px), Ok(x0), Ok(y0)) = (read565(path), x0.parse(), y0.parse()) {
                                self.map_new = Some((px, x0, y0));
                            }
                        }
                        ["err", e, ..] => self.map_err = Some(e.to_string()),
                        _ => {}
                    }
                }
                JobEvent::Done(_) => {
                    self.map_job = None;
                    if let Some((px, x0, y0)) = self.map_new.take() {
                        self.map_px = Some(px);
                        self.map_key = Some((self.map_job_key.0, x0, y0));
                    } else if !self.paused_during(self.map_started) {
                        self.map_failed = Some(self.map_job_key);
                        if let Some(e) = &self.map_err {
                            cx.toast(e);
                        }
                    }
                    // Range or home changed while it was drawing.
                    self.load_map(cx);
                }
            }
        }
        cx.redraw();
    }

    fn front(&mut self, front: bool, cx: &mut Cx) {
        self.front = front;
        if front {
            self.resumed = Some(Instant::now());
            self.fetch(cx);
        }
        self.schedule(cx);
    }

    fn network_changed(&mut self, cx: &mut Cx) {
        // Back online after a failure: try again by itself.
        self.map_failed = None;
        if self.cfg.location().is_some() {
            self.load_map(cx);
        }
        if self.poll_err.is_some() && self.cfg.location().is_some() {
            self.fails = 0;
            self.load_map(cx);
            self.fetch(cx);
            self.schedule(cx);
        }
    }
}

/// A map file the helper wrote: raw RGB565, little-endian.
fn read565(path: &str) -> Option<Vec<u16>> {
    let bytes = std::fs::read(path).ok()?;
    if bytes.len() != W * H * 2 {
        return None;
    }
    Some(
        bytes
            .chunks_exact(2)
            .map(|b| u16::from_le_bytes([b[0], b[1]]))
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers() {
        assert_eq!(thousands(12300), "12,300");
        assert_eq!(thousands(-1200), "-1,200");
        assert_eq!(thousands(950), "950");
        assert_eq!(alt_text(None), "Ground");
        assert_eq!(dist_text(4.24), "4.2 nm");
        assert_eq!(dist_text(23.4), "23 nm");
        assert_eq!(place("Boston", "BOS"), "Boston (BOS)");
    }

    #[test]
    fn parses_a_helper_line() {
        let line =
            "ac\tA1B2C3\tAAL123\tN123AA\tB738\tBOEING 737-800\t40.05\t-75.1\t12300\t340\t45\t-640\t4521\t0\t6.6\t20";
        let p: Vec<&str> = line.split('\t').collect();
        let pl = Plane::parse(&p).unwrap();
        assert_eq!(pl.name(), "AAL123");
        assert_eq!(pl.alt, Some(12300));
        assert_eq!(pl.track, Some(45.0));
        let gnd = line.replace("\t12300\t", "\tgnd\t").replace("\t45\t", "\t-\t");
        let p: Vec<&str> = gnd.split('\t').collect();
        let pl = Plane::parse(&p).unwrap();
        assert_eq!((pl.alt, pl.track), (None, None));
    }
}
