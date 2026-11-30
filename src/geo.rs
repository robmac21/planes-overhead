//! Map and distance maths shared by the app and its helper.

pub const TILE: i64 = 256;
pub const FRAME_W: i64 = 320;
pub const FRAME_H: i64 = 170;

/// Ranges the radar offers, in nautical miles, and the map zoom that puts
/// the outer ring 80-100 pixels from home at mid latitudes.
pub const RANGES: [(u32, u8); 5] = [(3, 11), (5, 10), (10, 9), (25, 8), (50, 7)];

pub fn zoom_for(range_nm: u32) -> u8 {
    RANGES
        .iter()
        .find(|(r, _)| *r == range_nm)
        .map(|(_, z)| *z)
        .unwrap_or(9)
}

/// Web Mercator: the location in world pixels at zoom `z`, 256-pixel tiles.
pub fn world_px(lat: f64, lon: f64, z: u8) -> (f64, f64) {
    let n = (TILE << z) as f64;
    let lat = lat.clamp(-85.0511, 85.0511).to_radians();
    let x = (lon + 180.0) / 360.0 * n;
    let y = (1.0 - (lat.tan() + 1.0 / lat.cos()).ln() / std::f64::consts::PI) / 2.0 * n;
    (x, y)
}

/// The top-left of a 320x170 frame centred on (lat, lon), in world pixels.
pub fn origin(lat: f64, lon: f64, z: u8) -> (i64, i64) {
    let (wx, wy) = world_px(lat, lon, z);
    (
        (wx - (FRAME_W / 2) as f64).round() as i64,
        (wy - (FRAME_H / 2) as f64).round() as i64,
    )
}

/// Pixels per nautical mile on the map at `lat`, zoom `z`.
pub fn px_per_nm(lat: f64, z: u8) -> f64 {
    let n = (TILE << z) as f64;
    // One nautical mile is one minute of latitude; Mercator stretches it
    // by 1/cos(lat).
    n / 360.0 / 60.0 / lat.to_radians().cos().max(0.01)
}

const EARTH_NM: f64 = 3440.065;

/// Great-circle distance (nm) and initial bearing (degrees from north).
pub fn dist_bearing(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> (f64, f64) {
    let (p1, p2) = (lat1.to_radians(), lat2.to_radians());
    let dp = p2 - p1;
    let dl = (lon2 - lon1).to_radians();
    let a = (dp / 2.0).sin().powi(2) + p1.cos() * p2.cos() * (dl / 2.0).sin().powi(2);
    let d = 2.0 * EARTH_NM * a.sqrt().min(1.0).asin();
    let y = dl.sin() * p2.cos();
    let x = p1.cos() * p2.sin() - p1.sin() * p2.cos() * dl.cos();
    let b = y.atan2(x).to_degrees().rem_euclid(360.0);
    (d, b)
}

/// "N", "NE" ... for a bearing.
pub fn compass(deg: f64) -> &'static str {
    const P: [&str; 8] = ["N", "NE", "E", "SE", "S", "SW", "W", "NW"];
    P[((deg.rem_euclid(360.0) + 22.5) / 45.0) as usize % 8]
}

/// Route databases give the route a callsign usually flies, which is often
/// stale. Accept one only if the plane is near the line between the two
/// airports and, when cruising, heading toward the destination. The same
/// test HomeFlightRadar uses.
#[allow(clippy::too_many_arguments)]
pub fn route_plausible(
    lat: f64,
    lon: f64,
    track: Option<f64>,
    gs_kt: f64,
    olat: f64,
    olon: f64,
    dlat: f64,
    dlon: f64,
) -> bool {
    if (olat == 0.0 && olon == 0.0) || (dlat == 0.0 && dlon == 0.0) {
        return true; // no airport positions: can't judge
    }
    let (d_route, b_route) = dist_bearing(olat, olon, dlat, dlon);
    let (d_o_ac, b_o_ac) = dist_bearing(olat, olon, lat, lon);
    let (d_ac_dest, b_ac_dest) = dist_bearing(lat, lon, dlat, dlon);
    let (d_ac_orig, _) = dist_bearing(lat, lon, olat, olon);
    // Off to the side of the route?
    let xt = ((d_o_ac / EARTH_NM).sin() * (b_o_ac - b_route).to_radians().sin()).asin() * EARTH_NM;
    if xt.abs() > (d_route * 0.15).max(60.0) {
        return false;
    }
    // Beyond either end?
    if d_o_ac > d_route + 60.0 || d_ac_dest > d_route + 60.0 {
        return false;
    }
    // Cruising the wrong way? Not near either airport, where vectors,
    // holds and climb-outs point anywhere.
    if let Some(t) = track {
        if gs_kt > 150.0 && d_ac_orig > 40.0 && d_ac_dest > 60.0 {
            let diff = ((t - b_ac_dest + 540.0).rem_euclid(360.0) - 180.0).abs();
            if diff > 100.0 {
                return false;
            }
        }
    }
    true
}

/// "AAL1234", "DAL89", "SWA2X" look like airline flights; "N123AB" doesn't.
pub fn looks_commercial(cs: &str) -> bool {
    let b = cs.as_bytes();
    b.len() >= 4 && b[..3].iter().all(|c| c.is_ascii_uppercase()) && b[3].is_ascii_digit()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distances() {
        // Philadelphia to Boston: about 243 nm, bearing about 53°.
        let (d, b) = dist_bearing(39.872, -75.241, 42.364, -71.005);
        assert!((d - 243.0).abs() < 4.0, "{d}");
        assert!((b - 53.0).abs() < 3.0, "{b}");
        assert_eq!(compass(0.0), "N");
        assert_eq!(compass(350.0), "N");
        assert_eq!(compass(46.0), "NE");
        assert_eq!(compass(200.0), "S");
    }

    #[test]
    fn rings_fit_the_screen() {
        for &(r, z) in &RANGES {
            let px = r as f64 * px_per_nm(40.0, z);
            assert!((70.0..110.0).contains(&px), "{r} nm at z{z} is {px} px");
        }
        assert_eq!(zoom_for(10), 9);
    }

    #[test]
    fn scale_matches_the_projection() {
        // One nautical mile north of a point, on the map, is px_per_nm away.
        let z = 9;
        let (_, y0) = world_px(40.0, -75.0, z);
        let (_, y1) = world_px(40.0 + 1.0 / 60.0, -75.0, z);
        assert!(((y0 - y1) - px_per_nm(40.0, z)).abs() < 0.05);
    }

    #[test]
    fn routes() {
        // PHL -> BOS, a plane over New Jersey heading north-east: fine.
        assert!(route_plausible(
            40.4,
            -74.5,
            Some(50.0),
            420.0,
            39.87,
            -75.24,
            42.36,
            -71.0
        ));
        // The same route claimed by a plane over Ohio: stale.
        assert!(!route_plausible(
            40.0,
            -82.0,
            Some(90.0),
            420.0,
            39.87,
            -75.24,
            42.36,
            -71.0
        ));
        // Over New Jersey but cruising south-west: the other leg.
        assert!(!route_plausible(
            40.9,
            -73.9,
            Some(230.0),
            420.0,
            39.87,
            -75.24,
            42.36,
            -71.0
        ));
        assert!(looks_commercial("AAL1234"));
        assert!(!looks_commercial("N123AB"));
        assert!(!looks_commercial("AAL"));
    }
}
