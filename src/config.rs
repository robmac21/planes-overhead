//! Settings kept in `<app data dir>/planes.conf`, one `key=value` per line.
//!
//!   source=gps          gps: find home with a GPS receiver
//!                       place: use the place typed in (Set location)
//!   lat=40.0000         home, filled in by the app
//!   lon=-75.0000
//!   name=Philadelphia, Pennsylvania
//!   range=10            radar range in nautical miles: 3, 5, 10, 25 or 50
//!   map=1               0 = rings on a plain background, no map download
//!   labels=1            callsigns beside the planes on the radar
//!   ground=0            1 = also show aircraft on the ground
//!   awake=0             1 = keep the screen on while the app is in front
//!   gps_device=         empty: try gpsd, then /dev/ttyACM0, ttyUSB0, serial0
//!   gps_baud=9600       serial speed of a GPS receiver that speaks NMEA

use crate::geo::RANGES;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Gps,
    Place,
}

#[derive(Clone, Debug)]
pub struct Config {
    pub source: Source,
    pub lat: Option<f64>,
    pub lon: Option<f64>,
    pub name: String,
    pub range: u32,
    pub map: bool,
    pub labels: bool,
    pub ground: bool,
    pub awake: bool,
    pub gps_device: String,
    pub gps_baud: u32,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            source: Source::Gps,
            lat: None,
            lon: None,
            name: String::new(),
            range: 10,
            map: true,
            labels: true,
            ground: false,
            awake: false,
            gps_device: String::new(),
            gps_baud: 9600,
        }
    }
}

fn flag(v: &str) -> bool {
    v == "1" || v == "true"
}

impl Config {
    fn file(dir: &Path) -> PathBuf {
        dir.join("planes.conf")
    }

    pub fn load(dir: &Path) -> Config {
        let mut c = Config::default();
        let Ok(text) = std::fs::read_to_string(Self::file(dir)) else {
            return c;
        };
        for line in text.lines() {
            let Some((k, v)) = line.split_once('=') else { continue };
            let v = v.trim();
            match k.trim() {
                "source" => c.source = if v == "place" { Source::Place } else { Source::Gps },
                "lat" => c.lat = v.parse().ok().filter(|x: &f64| x.abs() <= 90.0),
                "lon" => c.lon = v.parse().ok().filter(|x: &f64| x.abs() <= 180.0),
                "name" => c.name = v.to_string(),
                "range" => {
                    let r: u32 = v.parse().unwrap_or(10);
                    c.range = if RANGES.iter().any(|(x, _)| *x == r) { r } else { 10 };
                }
                "map" => c.map = flag(v),
                "labels" => c.labels = flag(v),
                "ground" => c.ground = flag(v),
                "awake" => c.awake = flag(v),
                "gps_device" => c.gps_device = v.to_string(),
                "gps_baud" => c.gps_baud = v.parse().unwrap_or(9600),
                _ => {}
            }
        }
        if c.lat.is_none() || c.lon.is_none() {
            c.lat = None;
            c.lon = None;
        }
        c
    }

    pub fn save(&self, dir: &Path) {
        let _ = std::fs::create_dir_all(dir);
        let num = |v: Option<f64>| v.map(|x| format!("{x:.4}")).unwrap_or_default();
        let b = |x: bool| if x { 1 } else { 0 };
        let text = format!(
            "source={}\nlat={}\nlon={}\nname={}\nrange={}\nmap={}\nlabels={}\nground={}\nawake={}\ngps_device={}\ngps_baud={}\n",
            if self.source == Source::Place { "place" } else { "gps" },
            num(self.lat),
            num(self.lon),
            self.name.replace(['\n', '\r'], " "),
            self.range,
            b(self.map),
            b(self.labels),
            b(self.ground),
            b(self.awake),
            self.gps_device,
            self.gps_baud
        );
        let _ = std::fs::write(Self::file(dir), text);
    }

    pub fn location(&self) -> Option<(f64, f64)> {
        Some((self.lat?, self.lon?))
    }
}
