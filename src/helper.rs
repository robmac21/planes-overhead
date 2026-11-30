//! Blocking work, run as a child process of the UI (`cx.spawn`), so the UI
//! never waits. Downloads go through `curl` and the map through `ffmpeg`,
//! both already on Gh0st OS, so the app links no TLS or image library.
//!
//! Output lines (tab separated):
//!   status <text>                           progress, for the UI to show
//!   loc    <lat> <lon> <name>               from --locate / --geocode
//!   ac     <hex> <callsign> <reg> <type> <model> <lat> <lon> <alt ft|gnd>
//!          <speed kt> <track|-> <vertical fpm> <squawk> <military 0|1>
//!          <distance nm> <bearing> <ADS-B category>   from --planes, nearest first
//!   src    <name>                           which feed --planes used
//!   route  <callsign> <airline> <from> <from city> <from lat> <from lon>
//!          <to> <to city> <to lat> <to lon> from --route
//!   noroute <callsign>                      --route: the database has none
//!   map    <file> <x0> <y0>                 from --map: 320x170 RGB565
//!   err    <message>                        on failure

use crate::geo::{dist_bearing, origin, world_px, FRAME_H, FRAME_W, TILE};
use crate::json::{self, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

const UA: &str = "planes-overhead/0.1 (+https://github.com/robmac21/planes-overhead)";

pub fn main(args: &[String]) -> i32 {
    let a = |i: usize| args.get(i).map(|s| s.as_str()).unwrap_or("");
    let result = match a(0) {
        "--planes" => planes(a(1), a(2), a(3), a(4)),
        "--route" => route(a(1)),
        "--map" => map(a(1), a(2), a(3), a(4)),
        "--geocode" => geocode(&args[1..].join(" ")),
        "--locate" => locate(a(1), a(2)),
        other => Err(format!("unknown option {other}")),
    };
    match result {
        Ok(()) => 0,
        Err(e) => {
            say(&["err", &e]);
            1
        }
    }
}

/// Prints one protocol line. Tabs and newlines would break it.
fn say(fields: &[&str]) {
    let parts: Vec<String> = fields.iter().map(|f| f.replace(['\t', '\n', '\r'], " ")).collect();
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{}", parts.join("\t"));
    let _ = out.flush();
}

fn num(s: &str, what: &str) -> Result<f64, String> {
    s.trim().parse::<f64>().map_err(|_| format!("bad {what}: {s}"))
}

// ---------------------------------------------------------------- downloads

/// GET one URL with curl. Errors read like curl's own, shortened.
fn fetch(url: &str) -> Result<Vec<u8>, String> {
    let out = Command::new("curl")
        .args([
            "-fsSL",
            "--compressed",
            "--max-time",
            "20",
            "--retry",
            "1",
            "-A",
            UA,
            url,
        ])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("curl is missing ({e})"))?;
    if out.status.success() {
        return Ok(out.stdout);
    }
    let err = String::from_utf8_lossy(&out.stderr);
    let err = err.trim().trim_start_matches("curl: ");
    Err(match out.status.code() {
        Some(6) | Some(7) => "No internet connection".to_string(),
        Some(28) => "The server timed out".to_string(),
        _ if err.contains("429") => "The server is busy (too many requests); trying again soon".to_string(),
        _ if err.is_empty() => "Download failed".to_string(),
        _ => format!("Download failed: {err}"),
    })
}

fn fetch_json(url: &str) -> Result<Value, String> {
    json::parse(&fetch(url)?).map_err(|_| "The weather service sent an unreadable reply".to_string())
}

fn is_png(path: &Path) -> bool {
    let mut head = [0u8; 8];
    std::fs::File::open(path)
        .and_then(|mut f| f.read_exact(&mut head))
        .map(|_| head == *b"\x89PNG\r\n\x1a\n")
        .unwrap_or(false)
}

/// Downloads many files with one curl, two at a time (OpenStreetMap's tile
/// policy asks for no more). A file lands under
/// its name only once it is a whole PNG, so a failed or partial download
/// never poisons the cache.
fn fetch_pngs(jobs: &[(String, PathBuf)]) {
    if jobs.is_empty() {
        return;
    }
    let pid = std::process::id();
    let mut args: Vec<String> = [
        "-fsS",
        "--parallel",
        "--parallel-max",
        "2",
        "--max-time",
        "30",
        "--retry",
        "2",
        "-A",
        UA,
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let mut parts = Vec::new();
    for (url, path) in jobs {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let part = path.with_extension(format!("part{pid}"));
        args.push(url.clone());
        args.push("-o".into());
        args.push(part.to_string_lossy().into_owned());
        parts.push((part, path));
    }
    let _ = Command::new("curl")
        .args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    for (part, path) in parts {
        if is_png(&part) {
            let _ = std::fs::rename(&part, path);
        } else {
            let _ = std::fs::remove_file(&part);
        }
    }
}

/// Percent-encodes a query value.
fn enc(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            b' ' => out.push_str("%20"),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

// ---------------------------------------------------------------- map math

/// The tiles under a frame centred on (lat, lon): the first tile's column
/// and row, how many of each, and where the frame starts inside them.
#[derive(Debug, PartialEq)]
pub struct View {
    pub z: u8,
    pub tx0: i64,
    pub ty0: i64,
    pub cols: i64,
    pub rows: i64,
    pub off_x: i64,
    pub off_y: i64,
    /// The location on the frame.
    pub mark_x: i64,
    pub mark_y: i64,
    /// The frame's top-left in world pixels: names the cached frames.
    pub px0: i64,
    pub py0: i64,
}

pub fn view(lat: f64, lon: f64, z: u8) -> View {
    let (wx, wy) = world_px(lat, lon, z);
    let px0 = (wx - (FRAME_W / 2) as f64).round() as i64;
    let py0 = (wy - (FRAME_H / 2) as f64).round() as i64;
    let tx0 = px0.div_euclid(TILE);
    let ty0 = py0.div_euclid(TILE);
    let off_x = px0 - tx0 * TILE;
    let off_y = py0 - ty0 * TILE;
    View {
        z,
        tx0,
        ty0,
        cols: (off_x + FRAME_W + TILE - 1) / TILE,
        rows: (off_y + FRAME_H + TILE - 1) / TILE,
        off_x,
        off_y,
        mark_x: (wx - px0 as f64).round() as i64,
        mark_y: (wy - py0 as f64).round() as i64,
        px0,
        py0,
    }
}

impl View {
    /// Each tile in reading order: (x, y), x wrapped round the world, or
    /// None above the top or below the bottom of the map.
    pub fn tiles(&self) -> Vec<Option<(i64, i64)>> {
        let n = 1i64 << self.z;
        let mut out = Vec::new();
        for r in 0..self.rows {
            for c in 0..self.cols {
                let y = self.ty0 + r;
                out.push((0..n).contains(&y).then(|| ((self.tx0 + c).rem_euclid(n), y)));
            }
        }
        out
    }
}

/// A 256x256 tile of one colour, made once.
fn plain_tile(cache: &Path, name: &str, colour: &str) -> Result<PathBuf, String> {
    let p = cache.join(name);
    if !is_png(&p) {
        let ok = Command::new("ffmpeg")
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-nostdin",
                "-y",
                "-f",
                "lavfi",
                "-i",
            ])
            .arg(format!("color=c={colour}:s=256x256,format=rgba"))
            .args(["-frames:v", "1"])
            .arg(&p)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if !ok {
            return Err("ffmpeg is missing or failed".into());
        }
    }
    Ok(p)
}

/// The xstack layout for a grid of 256-pixel tiles.
pub fn layout(cols: i64, rows: i64) -> String {
    let mut cells = Vec::new();
    for r in 0..rows {
        for c in 0..cols {
            cells.push(format!("{}_{}", c * TILE, r * TILE));
        }
    }
    cells.join("|")
}

// ---------------------------------------------------------------- planes

/// The feeds, both free with no key and both in ADSBExchange's v2 format.
/// adsb.fi asks for no more than one request a second.
const FEEDS: [(&str, &str); 2] = [
    ("adsb.lol", "https://api.adsb.lol/v2/lat/{lat}/lon/{lon}/dist/{nm}"),
    (
        "adsb.fi",
        "https://opendata.adsb.fi/api/v2/lat/{lat}/lon/{lon}/dist/{nm}",
    ),
];

/// One aircraft from a feed's `ac` list.
#[derive(Debug, Clone, PartialEq)]
pub struct Ac {
    pub hex: String,
    pub call: String,
    pub reg: String,
    pub typ: String,
    pub model: String,
    pub lat: f64,
    pub lon: f64,
    /// Feet, barometric; None on the ground.
    pub alt: Option<i64>,
    pub gs: f64,
    pub track: Option<f64>,
    pub vrate: i64,
    pub squawk: String,
    pub military: bool,
    /// ADS-B emitter category: A1 light ... A7 rotorcraft.
    pub category: String,
    pub dist: f64,
    pub bearing: f64,
}

/// The aircraft in a feed reply that have a position, nearest first.
pub fn parse_feed(v: &Value, home_lat: f64, home_lon: f64) -> Vec<Ac> {
    let s = |x: &Value| x.as_str().map(|s| s.trim().to_string()).unwrap_or_default();
    let mut out: Vec<Ac> = v["ac"]
        .as_array()
        .map(|a| a.as_slice())
        .unwrap_or(&[])
        .iter()
        .filter_map(|a| {
            let (lat, lon) = (a["lat"].as_f64()?, a["lon"].as_f64()?);
            let gs = a["gs"].as_f64().unwrap_or(0.0);
            let alt = a["alt_baro"]
                .as_f64()
                .or(a["alt_geom"].as_f64())
                .map(|x| x.round() as i64);
            // Many transponders never say "ground": a plane crawling along
            // near sea level is parked or taxiing, not flying.
            let ground =
                a["alt_baro"].as_str() == Some("ground") || (gs < 40.0 && alt.map(|x| x < 400).unwrap_or(false));
            let alt = if ground { None } else { Some(alt?) };
            let (dist, bearing) = dist_bearing(home_lat, home_lon, lat, lon);
            Some(Ac {
                hex: s(&a["hex"]).trim_start_matches('~').to_uppercase(),
                call: s(&a["flight"]),
                reg: s(&a["r"]),
                typ: s(&a["t"]),
                model: s(&a["desc"]),
                lat,
                lon,
                alt,
                gs,
                track: a["track"].as_f64().or(a["true_heading"].as_f64()),
                vrate: a["baro_rate"]
                    .as_f64()
                    .or(a["geom_rate"].as_f64())
                    .unwrap_or(0.0)
                    .round() as i64,
                squawk: s(&a["squawk"]),
                military: (a["dbFlags"].as_f64().unwrap_or(0.0) as i64) & 1 != 0,
                category: s(&a["category"]),
                dist,
                bearing,
            })
        })
        .collect();
    out.sort_by(|a, b| a.dist.total_cmp(&b.dist));
    out
}

/// --planes LAT LON RANGE_NM [preferred feed]
fn planes(lat: &str, lon: &str, range: &str, prefer: &str) -> Result<(), String> {
    let (lat, lon) = (num(lat, "latitude")?, num(lon, "longitude")?);
    // The screen is wider than the rings: ask for the corners too.
    let range: f64 = range.parse().unwrap_or(10.0);
    let nm = (range * 1.9).ceil().clamp(3.0, 250.0) as i64;
    let mut order: Vec<&(&str, &str)> = FEEDS.iter().collect();
    if let Some(i) = FEEDS.iter().position(|(n, _)| *n == prefer) {
        order.swap(0, i);
    }
    let mut last = String::new();
    for (name, url) in order {
        let url = url
            .replace("{lat}", &format!("{lat:.4}"))
            .replace("{lon}", &format!("{lon:.4}"))
            .replace("{nm}", &nm.to_string());
        let v = match fetch_json(&url) {
            Ok(v) if v["ac"].as_array().is_some() => v,
            Ok(_) => {
                last = format!("{name} sent no aircraft list");
                continue;
            }
            Err(e) => {
                last = e;
                continue;
            }
        };
        for a in parse_feed(&v, lat, lon) {
            let alt = a.alt.map(|x| x.to_string()).unwrap_or_else(|| "gnd".into());
            let track = a.track.map(|t| format!("{t:.0}")).unwrap_or_else(|| "-".into());
            say(&[
                "ac",
                &a.hex,
                &a.call,
                &a.reg,
                &a.typ,
                &a.model,
                &format!("{:.5}", a.lat),
                &format!("{:.5}", a.lon),
                &alt,
                &format!("{:.0}", a.gs),
                &track,
                &a.vrate.to_string(),
                &a.squawk,
                if a.military { "1" } else { "0" },
                &format!("{:.2}", a.dist),
                &format!("{:.0}", a.bearing),
                &a.category,
            ]);
        }
        say(&["src", name]);
        return Ok(());
    }
    Err(if last.is_empty() { "No flight data".into() } else { last })
}

/// --route CALLSIGN: where a flight usually goes, from adsbdb.com.
fn route(cs: &str) -> Result<(), String> {
    let cs = cs.trim();
    if cs.is_empty() || !cs.bytes().all(|b| b.is_ascii_alphanumeric()) {
        say(&["noroute", cs]);
        return Ok(());
    }
    let out = Command::new("curl")
        .args([
            "-sS",
            "--compressed",
            "--max-time",
            "15",
            "-A",
            UA,
            "-w",
            "\n%{http_code}",
        ])
        .arg(format!("https://api.adsbdb.com/v0/callsign/{cs}"))
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("curl is missing ({e})"))?;
    let body = String::from_utf8_lossy(&out.stdout);
    let (body, code) = body.rsplit_once('\n').unwrap_or(("", ""));
    match code.trim() {
        "200" => {}
        // adsbdb doesn't know this callsign: say so, so it isn't asked again.
        "404" => {
            say(&["noroute", cs]);
            return Ok(());
        }
        _ => return Err("Route lookup failed".into()),
    }
    let v = json::parse(body.as_bytes()).map_err(|_| "Route lookup sent an unreadable reply".to_string())?;
    let fr = &v["response"]["flightroute"];
    let (o, d) = (&fr["origin"], &fr["destination"]);
    if o.is_null() || d.is_null() {
        say(&["noroute", cs]);
        return Ok(());
    }
    let s = |x: &Value| x.as_str().map(|s| s.trim().to_string()).unwrap_or_default();
    let code = |ap: &Value| {
        let i = s(&ap["iata_code"]);
        if i.is_empty() {
            s(&ap["icao_code"])
        } else {
            i
        }
    };
    let city = |ap: &Value| {
        let c = s(&ap["municipality"]);
        if c.is_empty() {
            s(&ap["name"])
        } else {
            c
        }
    };
    let f = |x: &Value| format!("{:.4}", x.as_f64().unwrap_or(0.0));
    say(&[
        "route",
        cs,
        &s(&fr["airline"]["name"]),
        &code(o),
        &city(o),
        &f(&o["latitude"]),
        &f(&o["longitude"]),
        &code(d),
        &city(d),
        &f(&d["latitude"]),
        &f(&d["longitude"]),
    ]);
    Ok(())
}

// ---------------------------------------------------------------- map

/// --map LAT LON ZOOM CACHE_DIR: the OpenStreetMap map around home,
/// darkened so planes stand out, as one 320x170 RGB565 file. Made once per
/// place and zoom; the map doesn't change.
fn map(lat: &str, lon: &str, z: &str, cache: &str) -> Result<(), String> {
    let (lat, lon) = (num(lat, "latitude")?, num(lon, "longitude")?);
    let z: u8 = z.parse().unwrap_or(9).clamp(3, 15);
    let cache = PathBuf::from(cache);
    std::fs::create_dir_all(cache.join("frames")).map_err(|e| format!("Can't write the cache: {e}"))?;
    let v = view(lat, lon, z);
    debug_assert_eq!((v.px0, v.py0), origin(lat, lon, z));
    let out = cache.join(format!("frames/osm_{z}_{}_{}.565", v.px0, v.py0));
    if !out.exists() {
        let tiles = v.tiles();
        let blank = plain_tile(&cache, "blank.png", "0x0e1116")?;
        let path = |x: i64, y: i64| cache.join(format!("maps/osm/{z}/{x}/{y}.png"));
        let want: Vec<(String, PathBuf)> = tiles
            .iter()
            .flatten()
            .filter(|(x, y)| !path(*x, *y).exists())
            .map(|&(x, y)| (format!("https://tile.openstreetmap.org/{z}/{x}/{y}.png"), path(x, y)))
            .collect();
        if !want.is_empty() {
            say(&["status", &format!("Downloading {} map pieces", want.len())]);
            fetch_pngs(&want);
        }
        let base: Vec<PathBuf> = tiles
            .iter()
            .map(|xy| match xy {
                Some((x, y)) if path(*x, *y).exists() => path(*x, *y),
                _ => blank.clone(),
            })
            .collect();
        if base.iter().all(|p| *p == blank) {
            return Err("Couldn't download the map".into());
        }
        compose(&v, &base, &out)?;
    }
    say(&["map", &out.to_string_lossy(), &v.px0.to_string(), &v.py0.to_string()]);
    Ok(())
}

/// Stitches the tiles, darkens them, cuts out the frame and writes it as
/// raw RGB565, ready for blit565.
fn compose(v: &View, base: &[PathBuf], out: &Path) -> Result<(), String> {
    let n = base.len();
    let mut args: Vec<String> = ["-hide_banner", "-loglevel", "error", "-nostdin", "-y"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    for p in base {
        args.push("-i".into());
        args.push(p.to_string_lossy().into_owned());
    }
    let ins: String = (0..n).map(|i| format!("[{i}]")).collect();
    // OpenStreetMap is a light map: invert it and turn the hues back, the
    // usual "dark mode" trick, then dim it well below the planes.
    let graph = format!(
        "{ins}xstack=inputs={n}:layout={},format=rgb24,negate,hue=h=180:s=0.35,\
         eq=brightness=-0.04:contrast=0.7,crop={FRAME_W}:{FRAME_H}:{}:{},format=rgb565le",
        layout(v.cols, v.rows),
        v.off_x,
        v.off_y
    );
    let tmp = out.with_extension(format!("part{}", std::process::id()));
    args.extend([
        "-filter_complex".into(),
        graph,
        "-frames:v".into(),
        "1".into(),
        "-f".into(),
        "rawvideo".into(),
    ]);
    args.push(tmp.to_string_lossy().into_owned());
    let ok = Command::new("ffmpeg")
        .args(&args)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    let size = std::fs::metadata(&tmp).map(|m| m.len()).unwrap_or(0);
    if ok && size == (FRAME_W * FRAME_H * 2) as u64 {
        std::fs::rename(&tmp, out).map_err(|e| e.to_string())
    } else {
        let _ = std::fs::remove_file(&tmp);
        Err("ffmpeg couldn't draw the map".into())
    }
}

// ---------------------------------------------------------------- places

#[rustfmt::skip]
const STATES: [(&str, &str); 51] = [
    ("AL", "Alabama"), ("AK", "Alaska"), ("AZ", "Arizona"), ("AR", "Arkansas"), ("CA", "California"),
    ("CO", "Colorado"), ("CT", "Connecticut"), ("DE", "Delaware"), ("DC", "District of Columbia"),
    ("FL", "Florida"), ("GA", "Georgia"), ("HI", "Hawaii"), ("ID", "Idaho"), ("IL", "Illinois"),
    ("IN", "Indiana"), ("IA", "Iowa"), ("KS", "Kansas"), ("KY", "Kentucky"), ("LA", "Louisiana"),
    ("ME", "Maine"), ("MD", "Maryland"), ("MA", "Massachusetts"), ("MI", "Michigan"), ("MN", "Minnesota"),
    ("MS", "Mississippi"), ("MO", "Missouri"), ("MT", "Montana"), ("NE", "Nebraska"), ("NV", "Nevada"),
    ("NH", "New Hampshire"), ("NJ", "New Jersey"), ("NM", "New Mexico"), ("NY", "New York"),
    ("NC", "North Carolina"), ("ND", "North Dakota"), ("OH", "Ohio"), ("OK", "Oklahoma"), ("OR", "Oregon"),
    ("PA", "Pennsylvania"), ("RI", "Rhode Island"), ("SC", "South Carolina"), ("SD", "South Dakota"),
    ("TN", "Tennessee"), ("TX", "Texas"), ("UT", "Utah"), ("VT", "Vermont"), ("VA", "Virginia"),
    ("WA", "Washington"), ("WV", "West Virginia"), ("WI", "Wisconsin"), ("WY", "Wyoming"),
];

/// Coordinates in the forms people paste:
///   40.71, -74.01            40.71 -74.01
///   40.7128° N, 74.0060° W   (Apple Maps)
///   40°42'46"N 74°0'22"W     (degrees, minutes, seconds)
/// None for anything else, such as a place name.
pub fn parse_coords(q: &str) -> Option<(f64, f64)> {
    // Each group is one coordinate: its numbers (degrees, minutes, seconds),
    // whether it was negative, and its N/S/E/W letter if it had one.
    struct Group {
        nums: Vec<f64>,
        neg: bool,
        hem: Option<char>,
    }
    let mut groups: Vec<Group> = Vec::new();
    let mut cur = Group {
        nums: Vec::new(),
        neg: false,
        hem: None,
    };
    let close = |groups: &mut Vec<Group>, cur: &mut Group| {
        if !cur.nums.is_empty() {
            groups.push(std::mem::replace(
                cur,
                Group {
                    nums: Vec::new(),
                    neg: false,
                    hem: None,
                },
            ));
        }
    };
    let chars: Vec<char> = q.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        if ch.is_ascii_digit()
            || ch == '.'
            || ((ch == '-' || ch == '+' || ch == '\u{2212}')
                && chars.get(i + 1).is_some_and(|c| c.is_ascii_digit() || *c == '.'))
        {
            let start = i;
            i += 1;
            while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.') {
                i += 1;
            }
            let text: String = chars[start..i].iter().collect::<String>().replace('\u{2212}', "-");
            let n: f64 = text.parse().ok()?;
            // A sign starts a new coordinate: "40.7 -74.0".
            if (text.starts_with('-') || text.starts_with('+')) && !cur.nums.is_empty() {
                close(&mut groups, &mut cur);
            }
            if n < 0.0 || text.starts_with('-') {
                cur.neg = true;
            }
            cur.nums.push(n.abs());
            if cur.nums.len() > 3 {
                return None;
            }
            continue;
        }
        if ch.is_alphabetic() {
            let start = i;
            while i < chars.len() && chars[i].is_alphabetic() {
                i += 1;
            }
            let word: String = chars[start..i].iter().collect::<String>().to_uppercase();
            let hem = match word.as_str() {
                "N" | "NORTH" => 'N',
                "S" | "SOUTH" => 'S',
                "E" | "EAST" => 'E',
                "W" | "WEST" => 'W',
                _ => return None, // words: a place name, not coordinates
            };
            if cur.nums.is_empty() {
                // "N 40.7, W 74.0": the letter comes first.
                cur.hem = Some(hem);
            } else {
                cur.hem = Some(hem);
                close(&mut groups, &mut cur);
            }
            continue;
        }
        match ch {
            ',' | ';' => close(&mut groups, &mut cur),
            // Spaces split two plain decimals ("40.7 74.0"), but not the
            // parts of one degrees-minutes-seconds value.
            ' ' | '\t' => {
                let next_is_num = chars[i + 1..]
                    .iter()
                    .find(|c| !c.is_whitespace())
                    .is_some_and(|c| c.is_ascii_digit());
                let last_is_deg = i > 0
                    && chars[..i]
                        .iter()
                        .rev()
                        .find(|c| !c.is_whitespace())
                        .is_some_and(|c| matches!(c, '°' | '\'' | '′' | '"' | '″'));
                if next_is_num && !last_is_deg && cur.nums.len() == 1 && cur.hem.is_none() && groups.is_empty() {
                    close(&mut groups, &mut cur);
                }
            }
            '°' | '\'' | '′' | '"' | '″' | 'º' => {}
            _ => return None,
        }
        i += 1;
    }
    close(&mut groups, &mut cur);
    if groups.len() != 2 {
        return None;
    }
    let value = |g: &Group| -> Option<f64> {
        let d = g.nums[0];
        let m = g.nums.get(1).copied().unwrap_or(0.0);
        let s = g.nums.get(2).copied().unwrap_or(0.0);
        if m >= 60.0 || s >= 60.0 {
            return None;
        }
        let v = d + m / 60.0 + s / 3600.0;
        Some(if g.neg || matches!(g.hem, Some('S') | Some('W')) {
            -v
        } else {
            v
        })
    };
    let (a, b) = (value(&groups[0])?, value(&groups[1])?);
    // Longitude first when the letters say so: "74.0 W, 40.7 N".
    let lon_first = matches!(groups[0].hem, Some('E') | Some('W')) || matches!(groups[1].hem, Some('N') | Some('S'));
    let (lat, lon) = if lon_first { (b, a) } else { (a, b) };
    (lat.abs() <= 90.0 && lon.abs() <= 180.0).then_some((lat, lon))
}

/// --geocode "Boston, MA" | "Orlando FL" | 19103 | "40.7,-74.0" | an address
fn geocode(q: &str) -> Result<(), String> {
    let q = q.trim();
    if q.is_empty() {
        return Err("Type a city, a ZIP code or lat,lon".into());
    }
    say(&["status", "Looking up the place"]);
    if let Some((lat, lon)) = parse_coords(q) {
        let name = place_name(lat, lon).unwrap_or_else(|| format!("{lat:.3}, {lon:.3}"));
        say(&["loc", &format!("{lat:.4}"), &format!("{lon:.4}"), &name]);
        return Ok(());
    }
    // A US ZIP code goes to a ZIP directory first: Open-Meteo lists few.
    // Open-Meteo knows place names; OpenStreetMap's Nominatim also knows
    // addresses, landmarks and postcodes, so it catches the rest.
    let found = match us_zip(q) {
        Some(zip) => zip_place(&zip)
            .or_else(|| nominatim_place(&format!("{zip}, United States")))
            .or_else(|| open_meteo_place(&zip).ok().flatten()),
        None => match open_meteo_place(q) {
            Ok(Some(hit)) => Some(hit),
            _ => nominatim_place(q),
        },
    };
    let Some((lat, lon, label)) = found else {
        return Err(format!("Couldn't find \"{q}\". Try a city and state, like Orlando, FL"));
    };
    say(&["loc", &format!("{lat:.4}"), &format!("{lon:.4}"), &label]);
    Ok(())
}

/// "33014" or "33014-1234" as its five-digit ZIP code.
pub fn us_zip(q: &str) -> Option<String> {
    let five = q.get(..5)?;
    let rest = &q[5..];
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    (digits(five) && (rest.is_empty() || (rest.len() == 5 && rest.starts_with('-') && digits(&rest[1..]))))
        .then(|| five.to_string())
}

/// A US ZIP code's town and centre, from Zippopotam.us (free, no key).
fn zip_place(zip: &str) -> Option<(f64, f64, String)> {
    let v = fetch_json(&format!("https://api.zippopotam.us/us/{zip}")).ok()?;
    let p = v["places"].as_array()?.first()?.clone();
    let lat: f64 = p["latitude"].as_str()?.parse().ok()?;
    let lon: f64 = p["longitude"].as_str()?.parse().ok()?;
    let town = p["place name"].as_str().unwrap_or(zip);
    let label = match p["state"].as_str() {
        Some(s) => format!("{town}, {s}"),
        None => town.to_string(),
    };
    Some((lat, lon, label))
}

/// Splits "Springfield, IL", "Orlando FL" or "Albany New York" into the
/// place and the state, region or country after it (a US state written as
/// its two letters becomes its full name).
pub fn split_place(q: &str) -> (String, String) {
    let full = |s: &str| {
        STATES
            .iter()
            .find(|(ab, name)| ab.eq_ignore_ascii_case(s) || name.eq_ignore_ascii_case(s))
            .map(|(_, name)| name.to_string())
    };
    if let Some((a, b)) = q.split_once(',') {
        let b = b.trim();
        return (a.trim().to_string(), full(b).unwrap_or_else(|| b.to_string()));
    }
    // No comma: a state at the end, in one or two words.
    let words: Vec<&str> = q.split_whitespace().collect();
    for n in [2, 1] {
        if words.len() > n {
            let tail = words[words.len() - n..].join(" ");
            if let Some(state) = full(&tail) {
                return (words[..words.len() - n].join(" "), state);
            }
        }
    }
    (q.to_string(), String::new())
}

/// Open-Meteo's place search: a name, or a US ZIP code.
fn open_meteo_place(q: &str) -> Result<Option<(f64, f64, String)>, String> {
    let (name, hint) = split_place(q);
    let zip = name.len() == 5 && name.bytes().all(|b| b.is_ascii_digit());
    let mut url = format!(
        "https://geocoding-api.open-meteo.com/v1/search?name={}&count=10&language=en&format=json",
        enc(&name)
    );
    if zip {
        url.push_str("&countryCode=US");
    }
    let v = fetch_json(&url)?;
    let results = v["results"].as_array().cloned().unwrap_or_default();
    let low = hint.to_lowercase();
    let pick = if low.is_empty() {
        results.first()
    } else {
        // A state or country was given: only a result there will do.
        results.iter().find(|r| {
            ["admin1", "admin2", "country", "country_code"]
                .iter()
                .any(|k| r[*k].as_str().map(|s| s.to_lowercase() == low).unwrap_or(false))
        })
    };
    let Some(pick) = pick else { return Ok(None) };
    let (Some(lat), Some(lon)) = (pick["latitude"].as_f64(), pick["longitude"].as_f64()) else {
        return Ok(None);
    };
    let place = pick["name"].as_str().unwrap_or(&name);
    let area = if pick["country_code"].as_str() == Some("US") {
        pick["admin1"].as_str()
    } else {
        pick["country"].as_str()
    };
    let label = match area {
        Some(a) if !a.is_empty() && a != place => format!("{place}, {a}"),
        _ => place.to_string(),
    };
    Ok(Some((lat, lon, label)))
}

/// OpenStreetMap's Nominatim search, one request: addresses, landmarks,
/// postcodes, and places Open-Meteo doesn't list.
fn nominatim_place(q: &str) -> Option<(f64, f64, String)> {
    let url = format!(
        "https://nominatim.openstreetmap.org/search?q={}&format=jsonv2&limit=1&addressdetails=1&accept-language=en",
        enc(q)
    );
    let v = fetch_json(&url).ok()?;
    let hit = v.as_array()?.first()?.clone();
    let lat: f64 = hit["lat"].as_str()?.parse().ok()?;
    let lon: f64 = hit["lon"].as_str()?.parse().ok()?;
    let a = &hit["address"];
    let town = ["city", "town", "village", "hamlet", "suburb", "municipality", "county"]
        .iter()
        .find_map(|k| a[*k].as_str());
    let area = if a["country_code"].as_str() == Some("us") {
        a["state"].as_str()
    } else {
        a["country"].as_str()
    };
    let label = match (town, area) {
        (Some(t), Some(s)) => format!("{t}, {s}"),
        (Some(t), None) => t.to_string(),
        _ => hit["name"].as_str().filter(|s| !s.is_empty()).unwrap_or(q).to_string(),
    };
    Some((lat, lon, label))
}

/// The town at a point, from OpenStreetMap's Nominatim (one request, as its
/// policy allows). None when offline or nothing is there.
fn place_name(lat: f64, lon: f64) -> Option<String> {
    let url = format!(
        "https://nominatim.openstreetmap.org/reverse?format=jsonv2&lat={lat:.4}&lon={lon:.4}&zoom=10&accept-language=en"
    );
    let v = fetch_json(&url).ok()?;
    let a = &v["address"];
    let town = ["city", "town", "village", "hamlet", "municipality", "county"]
        .iter()
        .find_map(|k| a[*k].as_str())?;
    let area = if a["country_code"].as_str() == Some("us") {
        a["state"].as_str()
    } else {
        a["country"].as_str()
    };
    Some(match area {
        Some(s) => format!("{town}, {s}"),
        None => town.to_string(),
    })
}

// ---------------------------------------------------------------- GPS

/// --locate [DEVICE] [BAUD]: a fix from gpsd if it runs, else NMEA straight
/// from a serial GPS (USB dongles show up as ttyACM0 or ttyUSB0).
fn locate(device: &str, baud: &str) -> Result<(), String> {
    // The speed set in planes.conf first, then the usual ones: 115200 for
    // M5Stack's Cap LoRa-1262 GNSS, 9600 for most others.
    let mut bauds: Vec<u32> = Vec::new();
    for b in baud.parse::<u32>().ok().filter(|b| *b > 0).into_iter().chain(BAUDS) {
        if !bauds.contains(&b) {
            bauds.push(b);
        }
    }
    // Long enough for a cold start (about 25 s with a view of the sky).
    let deadline = Instant::now() + Duration::from_secs(90);
    say(&["status", "Looking for a GPS receiver"]);

    let mut fix = gpsd(deadline);
    let mut tried = Vec::new();
    // A Cap on the top header (the Cap LoRa-1262's GPS) has no power until
    // the 5V there is switched on. Switched back off when done, if it was off.
    let _cap = if fix.is_none() { CapPower::on() } else { None };
    if fix.is_none() {
        let devices: Vec<String> = if device.is_empty() {
            [
                "/dev/ttyACM0",
                "/dev/ttyACM1",
                "/dev/ttyUSB0",
                "/dev/ttyUSB1",
                "/dev/serial0",
                "/dev/ttyAMA0",
                "/dev/ttyS0",
            ]
            .iter()
            .filter(|d| Path::new(d).exists())
            .map(|d| d.to_string())
            // serial0 is a link to ttyAMA0 or ttyS0: try that port once.
            .fold(Vec::new(), |mut v: Vec<String>, d| {
                let real = std::fs::canonicalize(&d).unwrap_or_else(|_| PathBuf::from(&d));
                if !v
                    .iter()
                    .any(|x| std::fs::canonicalize(x).unwrap_or_else(|_| PathBuf::from(x)) == real)
                {
                    v.push(d);
                }
                v
            })
        } else {
            vec![device.to_string()]
        };
        for d in devices {
            tried.push(d.clone());
            say(&["status", &format!("Waiting for a GPS fix on {d}")]);
            match serial_fix(&d, &bauds, deadline) {
                Ok(Some(f)) => {
                    fix = Some(f);
                    break;
                }
                Ok(None) => {}
                Err(e) => {
                    if tried.len() == 1 && !device.is_empty() {
                        return Err(e);
                    }
                }
            }
            if Instant::now() >= deadline {
                break;
            }
        }
    }
    let Some((lat, lon)) = fix else {
        return Err(if tried.is_empty() {
            "No GPS receiver found. Plug one in, or set a location".into()
        } else {
            "No GPS fix yet. Try near a window or outside, or set a location".into()
        });
    };
    say(&["status", "Got a fix; naming the place"]);
    let name = place_name(lat, lon).unwrap_or_else(|| format!("{lat:.3}, {lon:.3}"));
    say(&["loc", &format!("{lat:.4}"), &format!("{lon:.4}"), &name]);
    Ok(())
}

/// Asks gpsd on localhost:2947 for a 2D or 3D fix.
fn gpsd(deadline: Instant) -> Option<(f64, f64)> {
    let addr: SocketAddr = "127.0.0.1:2947".parse().ok()?;
    let mut s = TcpStream::connect_timeout(&addr, Duration::from_millis(400)).ok()?;
    say(&["status", "Waiting for a fix from gpsd"]);
    s.write_all(b"?WATCH={\"enable\":true,\"json\":true};\n").ok()?;
    let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
    let mut lines = BufReader::new(s).lines();
    let stop = deadline.min(Instant::now() + Duration::from_secs(30));
    while Instant::now() < stop {
        let Some(Ok(line)) = lines.next() else { continue };
        let Ok(v) = json::parse(line.as_bytes()) else { continue };
        if v["class"].as_str() == Some("TPV") && v["mode"].as_u64().unwrap_or(0) >= 2 {
            if let (Some(lat), Some(lon)) = (v["lat"].as_f64(), v["lon"].as_f64()) {
                return Some((lat, lon));
            }
        }
    }
    None
}

/// Reads NMEA from a serial device until a valid RMC or GGA fix, or the
/// deadline. A thread reads, since a silent port would block forever; the
/// helper exits when done, which ends it.
fn serial_fix(dev: &str, bauds: &[u32], deadline: Instant) -> Result<Option<(f64, f64)>, String> {
    let stty = |baud: u32| {
        Command::new("stty")
            .args(["-F", dev, &baud.to_string(), "raw", "-echo"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    };
    stty(bauds.first().copied().unwrap_or(9600));
    let f = std::fs::File::open(dev).map_err(|e| {
        if e.kind() == std::io::ErrorKind::PermissionDenied {
            format!("No permission to read {dev}. Run: sudo usermod -aG dialout $USER, then reboot")
        } else {
            format!("Can't open {dev}: {e}")
        }
    })?;
    let (tx, rx) = mpsc::channel::<String>();
    std::thread::spawn(move || {
        for line in BufReader::new(f).split(b'\n').map_while(Result::ok) {
            if tx.send(String::from_utf8_lossy(&line).into_owned()).is_err() {
                break;
            }
        }
    });

    // Find the speed: the one where whole NMEA sentences with good
    // checksums come through. A wrong speed gives only noise. USB receivers
    // ignore the speed and answer at the first.
    let mut found = None;
    'speeds: for &baud in bauds {
        if Instant::now() >= deadline {
            break;
        }
        stty(baud);
        while rx.try_recv().is_ok() {}
        let until = (Instant::now() + Duration::from_millis(2500)).min(deadline);
        loop {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            match rx.recv_timeout(left) {
                Ok(line) if nmea_valid(line.trim()) => {
                    found = Some(baud);
                    break 'speeds;
                }
                Ok(_) => {}
                Err(mpsc::RecvTimeoutError::Timeout) => break,
                Err(mpsc::RecvTimeoutError::Disconnected) => break 'speeds,
            }
        }
    }
    let Some(baud) = found else {
        if serial_console(dev) {
            return Err(format!(
                "{dev} is the serial console, so the GPS can't use it. Turn the console off: \
                 sudo raspi-config > Interface Options > Serial Port: login shell No, hardware Yes; then reboot"
            ));
        }
        return Ok(None);
    };
    say(&[
        "status",
        &format!("GPS found on {dev} at {baud} baud; waiting for satellites"),
    ]);
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        match rx.recv_timeout(left) {
            Ok(line) => {
                if let Some(fix) = nmea_fix(line.trim()) {
                    return Ok(Some(fix));
                }
            }
            Err(_) => break,
        }
    }
    Ok(None)
}

/// The CardputerZero's switch for the 5V on its top (EXT) header, which
/// Gh0st's device tree exposes as an LED. Writable by the gpio group.
const EXT_5V: &str = "/sys/class/leds/ext_5v_out/brightness";

/// The top header's 5V, switched on for as long as this lives.
struct CapPower;

impl CapPower {
    /// Switches the 5V on if it's off. Some only when this switched it on,
    /// so dropping it switches it back off.
    fn on() -> Option<CapPower> {
        let now = std::fs::read_to_string(EXT_5V).ok()?;
        if now.trim().parse::<u32>().unwrap_or(0) > 0 {
            return None; // already on: leave it as it is
        }
        if std::fs::write(EXT_5V, "1").is_err() {
            say(&[
                "status",
                "Can't power the Cap: run sudo usermod -aG gpio $USER, then reboot",
            ]);
            return None;
        }
        say(&["status", "Powering the Cap's GPS"]);
        // The receiver starts talking about a second after power-up.
        std::thread::sleep(Duration::from_millis(1500));
        Some(CapPower)
    }
}

impl Drop for CapPower {
    fn drop(&mut self) {
        let _ = std::fs::write(EXT_5V, "0");
    }
}

/// The usual speeds of NMEA receivers, most likely first.
const BAUDS: [u32; 6] = [115200, 9600, 38400, 57600, 4800, 19200];

/// A whole NMEA sentence with a checksum that matches.
pub fn nmea_valid(line: &str) -> bool {
    let Some(body) = line.strip_prefix('$') else {
        return false;
    };
    let Some((data, sum)) = body.split_once('*') else {
        return false;
    };
    let Some(want) = sum.get(..2).and_then(|h| u8::from_str_radix(h, 16).ok()) else {
        return false;
    };
    data.len() >= 5 && data.is_ascii() && data.bytes().fold(0u8, |a, b| a ^ b) == want
}

/// True when the kernel's boot line puts a login console on this port.
fn serial_console(dev: &str) -> bool {
    let Ok(cmdline) = std::fs::read_to_string("/proc/cmdline") else {
        return false;
    };
    let real = std::fs::canonicalize(dev).unwrap_or_else(|_| PathBuf::from(dev));
    let name = real
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    cmdline
        .split_whitespace()
        .filter_map(|w| w.strip_prefix("console="))
        .any(|c| {
            let port = c.split(',').next().unwrap_or("");
            port == name || (port == "serial0" && dev.ends_with("serial0"))
        })
}

/// A position from one NMEA sentence: RMC with status A, or GGA with a fix.
/// The checksum must match when there is one.
pub fn nmea_fix(line: &str) -> Option<(f64, f64)> {
    let body = line.strip_prefix('$')?;
    let (data, sum) = match body.split_once('*') {
        Some((d, s)) => (d, Some(s.trim())),
        None => (body, None),
    };
    if let Some(sum) = sum {
        let want = u8::from_str_radix(sum.get(..2)?, 16).ok()?;
        if data.bytes().fold(0u8, |a, b| a ^ b) != want {
            return None;
        }
    }
    let f: Vec<&str> = data.split(',').collect();
    let kind = f.first()?.get(2..)?;
    let (lat, ns, lon, ew) = match kind {
        "RMC" if f.get(2) == Some(&"A") => (f.get(3)?, f.get(4)?, f.get(5)?, f.get(6)?),
        "GGA" if f.get(6).and_then(|q| q.parse::<u8>().ok()).unwrap_or(0) > 0 => {
            (f.get(2)?, f.get(3)?, f.get(4)?, f.get(5)?)
        }
        _ => return None,
    };
    let deg = |v: &str, digits: usize| -> Option<f64> {
        let d: f64 = v.get(..digits)?.parse().ok()?;
        let m: f64 = v.get(digits..)?.parse().ok()?;
        Some(d + m / 60.0)
    };
    let mut la = deg(lat, 2)?;
    let mut lo = deg(lon, 3)?;
    if *ns == "S" {
        la = -la;
    }
    if *ew == "W" {
        lo = -lo;
    }
    Some((la, lo))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nmea() {
        let rmc = "$GPRMC,123519,A,4807.038,N,01131.000,E,022.4,084.4,230394,003.1,W*6A";
        let (la, lo) = nmea_fix(rmc).unwrap();
        assert!((la - 48.1173).abs() < 1e-4 && (lo - 11.516_666).abs() < 1e-4);
        assert!(nmea_fix("$GPRMC,123519,V,,,,,,,230394,,*00").is_none());
        assert!(nmea_valid(rmc));
        let near = |q: &str, la: f64, lo: f64| {
            let (a, b) = parse_coords(q).unwrap_or_else(|| panic!("{q}"));
            assert!((a - la).abs() < 1e-3 && (b - lo).abs() < 1e-3, "{q}: {a} {b}");
        };
        near("40.71, -74.01", 40.71, -74.01);
        near("40.71 -74.01", 40.71, -74.01);
        near("40.71,-74.01", 40.71, -74.01);
        near("26.6900° N, 80.2324° W", 26.69, -80.2324);
        near("26.6900°N 80.2324°W", 26.69, -80.2324);
        near("33.8688° S, 151.2093° E", -33.8688, 151.2093);
        near("40°42'46\"N 74°0'22\"W", 40.712_78, -74.006_11);
        near("40° 42′ 46″ N, 74° 0′ 22″ W", 40.712_78, -74.006_11);
        near("80.2324 W, 26.69 N", 26.69, -80.2324);
        near("N 26.69, W 80.2324", 26.69, -80.2324);
        near("26.69 80.23", 26.69, 80.23);
        assert_eq!(parse_coords("Boston, MA"), None);
        assert_eq!(parse_coords("19103"), None);
        assert_eq!(parse_coords("New York 10001"), None);
        assert_eq!(parse_coords("95.0, 10.0"), None);
        let sp = |q: &str| split_place(q);
        assert_eq!(sp("Orlando FL"), ("Orlando".into(), "Florida".into()));
        assert_eq!(sp("Springfield, IL"), ("Springfield".into(), "Illinois".into()));
        assert_eq!(sp("Paris, France"), ("Paris".into(), "France".into()));
        assert_eq!(sp("Miami Lakes"), ("Miami Lakes".into(), String::new()));
        assert_eq!(us_zip("33014"), Some("33014".into()));
        assert_eq!(us_zip("33014-1234"), Some("33014".into()));
        assert_eq!(us_zip("3301"), None);
        assert_eq!(us_zip("Miami"), None);
        assert!(
            nmea_valid("$GNGGA,000000.000,,,,,0,00,25.5,,,,,,*7C")
                == ("GNGGA,000000.000,,,,,0,00,25.5,,,,,,".bytes().fold(0u8, |a, b| a ^ b) == 0x7C)
        );
        assert!(!nmea_valid("$GPRMC,123519,A,4807.038*00"));
        assert!(!nmea_valid("\u{fffd}$\u{fffd}x*1"));
        assert!(!nmea_valid("garbage"));
    }

    #[test]
    fn tiles_cover_the_frame() {
        for &(lat, lon) in &[(39.95, -75.16), (0.0, 179.99), (-33.9, 151.2)] {
            for z in 6..=12 {
                let v = view(lat, lon, z);
                assert!(v.off_x + FRAME_W <= v.cols * TILE && v.off_y + FRAME_H <= v.rows * TILE);
                assert_eq!(v.tiles().len() as i64, v.cols * v.rows);
                assert!(v.cols * v.rows >= 2, "xstack needs two inputs");
                assert_eq!((v.px0, v.py0), origin(lat, lon, z));
            }
        }
    }

    #[test]
    fn feed() {
        let reply = br#"{"ac":[
          {"hex":"a1b2c3","flight":"AAL123  ","r":"N123AA","t":"B738","desc":"BOEING 737-800",
           "alt_baro":12300,"gs":340.2,"category":"A3","track":45.1,"baro_rate":-640,"squawk":"4521",
           "lat":40.05,"lon":-75.10,"dbFlags":0},
          {"hex":"ae0001","flight":"RCH45","t":"C17","alt_baro":"ground","gs":3,
           "lat":39.96,"lon":-75.16,"dbFlags":1},
          {"hex":"~2b0001","flight":"N1","alt_baro":3000},
          {"hex":"a00001","flight":"N20332","alt_baro":0,"gs":0,"lat":40.5,"lon":-75.0},
          {"hex":"a00002","flight":"N5","alt_baro":300,"gs":90,"lat":40.6,"lon":-75.0}
        ],"now":1}"#;
        let v = json::parse(reply).unwrap();
        let ac = parse_feed(&v, 39.95, -75.16);
        assert_eq!(ac.len(), 4, "the one with no position is dropped");
        let parked = ac.iter().find(|a| a.call == "N20332").unwrap();
        assert_eq!(parked.alt, None, "0 ft at 0 kt is on the ground");
        let low = ac.iter().find(|a| a.call == "N5").unwrap();
        assert_eq!(low.alt, Some(300), "low and fast is flying");
        assert_eq!(ac[0].call, "RCH45");
        assert_eq!(ac[0].alt, None);
        assert!(ac[0].military);
        assert_eq!(ac[1].hex, "A1B2C3");
        assert_eq!(ac[1].call, "AAL123");
        assert_eq!(ac[1].alt, Some(12300));
        assert_eq!(ac[1].vrate, -640);
        assert_eq!(ac[1].category, "A3");
        assert!((ac[1].dist - 6.6).abs() < 0.3, "{}", ac[1].dist);
    }
}
