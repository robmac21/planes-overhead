//! Plain names for aircraft: "E145" means little to most people, "Embraer
//! ERJ-145 · Regional jet" does.
//!
//! The table covers what's common over North America; anything else falls
//! back to the feed's own model name, tidied up, and the kind of aircraft its
//! transponder reports.

/// What kind of aircraft, in words anyone knows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Airliner,
    WideBody,
    Regional,
    Turboprop,
    BizJet,
    Small,
    Helicopter,
    Military,
    Glider,
    Balloon,
    Drone,
}

impl Kind {
    pub fn words(self) -> &'static str {
        match self {
            Kind::Airliner => "Airliner",
            Kind::WideBody => "Wide-body airliner",
            Kind::Regional => "Regional jet",
            Kind::Turboprop => "Turboprop",
            Kind::BizJet => "Business jet",
            Kind::Small => "Small plane",
            Kind::Helicopter => "Helicopter",
            Kind::Military => "Military",
            Kind::Glider => "Glider",
            Kind::Balloon => "Balloon",
            Kind::Drone => "Drone",
        }
    }
}

use Kind::*;

/// ICAO type designator -> name and kind.
#[rustfmt::skip]
const TYPES: &[(&str, &str, Kind)] = &[
    // Airbus
    ("A318", "Airbus A318", Airliner), ("A319", "Airbus A319", Airliner),
    ("A320", "Airbus A320", Airliner), ("A321", "Airbus A321", Airliner),
    ("A19N", "Airbus A319neo", Airliner), ("A20N", "Airbus A320neo", Airliner),
    ("A21N", "Airbus A321neo", Airliner), ("BCS1", "Airbus A220-100", Airliner),
    ("BCS3", "Airbus A220-300", Airliner), ("A306", "Airbus A300", WideBody),
    ("A310", "Airbus A310", WideBody), ("A332", "Airbus A330-200", WideBody),
    ("A333", "Airbus A330-300", WideBody), ("A338", "Airbus A330-800neo", WideBody),
    ("A339", "Airbus A330-900neo", WideBody), ("A343", "Airbus A340-300", WideBody),
    ("A346", "Airbus A340-600", WideBody), ("A359", "Airbus A350-900", WideBody),
    ("A35K", "Airbus A350-1000", WideBody), ("A388", "Airbus A380", WideBody),
    // Boeing
    ("B712", "Boeing 717", Airliner), ("B733", "Boeing 737-300", Airliner),
    ("B734", "Boeing 737-400", Airliner), ("B735", "Boeing 737-500", Airliner),
    ("B736", "Boeing 737-600", Airliner), ("B737", "Boeing 737-700", Airliner),
    ("B738", "Boeing 737-800", Airliner), ("B739", "Boeing 737-900", Airliner),
    ("B37M", "Boeing 737 MAX 7", Airliner), ("B38M", "Boeing 737 MAX 8", Airliner),
    ("B39M", "Boeing 737 MAX 9", Airliner), ("B3XM", "Boeing 737 MAX 10", Airliner),
    ("B752", "Boeing 757-200", Airliner), ("B753", "Boeing 757-300", Airliner),
    ("B762", "Boeing 767-200", WideBody), ("B763", "Boeing 767-300", WideBody),
    ("B764", "Boeing 767-400", WideBody), ("B772", "Boeing 777-200", WideBody),
    ("B77L", "Boeing 777-200LR", WideBody), ("B77W", "Boeing 777-300ER", WideBody),
    ("B778", "Boeing 777-8", WideBody), ("B779", "Boeing 777-9", WideBody),
    ("B788", "Boeing 787-8 Dreamliner", WideBody), ("B789", "Boeing 787-9 Dreamliner", WideBody),
    ("B78X", "Boeing 787-10 Dreamliner", WideBody), ("B744", "Boeing 747-400", WideBody),
    ("B748", "Boeing 747-8", WideBody), ("MD11", "McDonnell Douglas MD-11", WideBody),
    ("MD82", "McDonnell Douglas MD-82", Airliner), ("MD83", "McDonnell Douglas MD-83", Airliner),
    ("MD88", "McDonnell Douglas MD-88", Airliner), ("MD90", "McDonnell Douglas MD-90", Airliner),
    ("DC10", "McDonnell Douglas DC-10", WideBody),
    // Regional jets
    ("E135", "Embraer ERJ-135", Regional), ("E145", "Embraer ERJ-145", Regional),
    ("E45X", "Embraer ERJ-145XR", Regional), ("E170", "Embraer 170", Regional),
    ("E75L", "Embraer 175", Regional), ("E75S", "Embraer 175", Regional),
    ("E190", "Embraer 190", Regional), ("E195", "Embraer 195", Regional),
    ("E290", "Embraer E190-E2", Regional), ("E295", "Embraer E195-E2", Regional),
    ("CRJ1", "Bombardier CRJ100", Regional), ("CRJ2", "Bombardier CRJ200", Regional),
    ("CRJ7", "Bombardier CRJ700", Regional), ("CRJ9", "Bombardier CRJ900", Regional),
    ("CRJX", "Bombardier CRJ1000", Regional),
    // Turboprops
    ("AT43", "ATR 42", Turboprop), ("AT45", "ATR 42-500", Turboprop),
    ("AT72", "ATR 72", Turboprop), ("AT75", "ATR 72-500", Turboprop),
    ("AT76", "ATR 72-600", Turboprop), ("DH8A", "Dash 8-100", Turboprop),
    ("DH8B", "Dash 8-200", Turboprop), ("DH8C", "Dash 8-300", Turboprop),
    ("DH8D", "Dash 8-400", Turboprop), ("SF34", "Saab 340", Turboprop),
    ("B190", "Beechcraft 1900", Turboprop), ("C208", "Cessna Caravan", Turboprop),
    ("PC12", "Pilatus PC-12", Turboprop), ("BE20", "Beechcraft King Air 200", Turboprop),
    ("BE30", "Beechcraft King Air 300", Turboprop), ("B350", "Beechcraft King Air 350", Turboprop),
    ("BE9L", "Beechcraft King Air 90", Turboprop), ("TBM7", "Daher TBM 700", Turboprop),
    ("TBM8", "Daher TBM 850", Turboprop), ("TBM9", "Daher TBM 900", Turboprop),
    ("DHC6", "de Havilland Twin Otter", Turboprop), ("PAY3", "Piper Cheyenne III", Turboprop),
    ("P46T", "Piper Malibu Meridian", Turboprop),
    // Business jets
    ("GLF4", "Gulfstream IV", BizJet), ("GLF5", "Gulfstream V", BizJet),
    ("GLF6", "Gulfstream G650", BizJet), ("GA5C", "Gulfstream G500", BizJet),
    ("GA6C", "Gulfstream G600", BizJet), ("GA7C", "Gulfstream G700", BizJet),
    ("G150", "Gulfstream G150", BizJet), ("G280", "Gulfstream G280", BizJet),
    ("GLEX", "Bombardier Global Express", BizJet), ("GL5T", "Bombardier Global 5000", BizJet),
    ("GL7T", "Bombardier Global 7500", BizJet), ("CL30", "Bombardier Challenger 300", BizJet),
    ("CL35", "Bombardier Challenger 350", BizJet), ("CL60", "Bombardier Challenger 600", BizJet),
    ("F2TH", "Dassault Falcon 2000", BizJet), ("F900", "Dassault Falcon 900", BizJet),
    ("FA50", "Dassault Falcon 50", BizJet), ("FA7X", "Dassault Falcon 7X", BizJet),
    ("FA8X", "Dassault Falcon 8X", BizJet), ("E50P", "Embraer Phenom 100", BizJet),
    ("E55P", "Embraer Phenom 300", BizJet), ("E545", "Embraer Legacy 450", BizJet),
    ("E550", "Embraer Praetor 600", BizJet), ("E35L", "Embraer Legacy 600", BizJet),
    ("C25A", "Cessna Citation CJ2", BizJet), ("C25B", "Cessna Citation CJ3", BizJet),
    ("C25C", "Cessna Citation CJ4", BizJet), ("C525", "Cessna Citation CJ1", BizJet),
    ("C510", "Cessna Citation Mustang", BizJet), ("C550", "Cessna Citation II", BizJet),
    ("C560", "Cessna Citation V", BizJet), ("C56X", "Cessna Citation Excel", BizJet),
    ("C650", "Cessna Citation III", BizJet), ("C680", "Cessna Citation Sovereign", BizJet),
    ("C68A", "Cessna Citation Latitude", BizJet), ("C700", "Cessna Citation Longitude", BizJet),
    ("C750", "Cessna Citation X", BizJet), ("LJ35", "Learjet 35", BizJet),
    ("LJ45", "Learjet 45", BizJet), ("LJ60", "Learjet 60", BizJet),
    ("LJ75", "Learjet 75", BizJet), ("PC24", "Pilatus PC-24", BizJet),
    ("HDJT", "HondaJet", BizJet), ("H25B", "Hawker 800", BizJet),
    ("SF50", "Cirrus Vision Jet", BizJet), ("BE40", "Beechjet 400", BizJet),
    // Small planes
    ("C150", "Cessna 150", Small), ("C152", "Cessna 152", Small),
    ("C162", "Cessna Skycatcher", Small), ("C170", "Cessna 170", Small),
    ("C172", "Cessna 172 Skyhawk", Small), ("C177", "Cessna Cardinal", Small),
    ("C180", "Cessna 180", Small), ("C182", "Cessna 182 Skylane", Small),
    ("C185", "Cessna 185", Small), ("C206", "Cessna 206 Stationair", Small),
    ("C210", "Cessna 210 Centurion", Small), ("C310", "Cessna 310", Small),
    ("C340", "Cessna 340", Small), ("C414", "Cessna 414", Small),
    ("C421", "Cessna 421", Small), ("P28A", "Piper Cherokee / Archer", Small),
    ("P28B", "Piper Dakota", Small), ("P28R", "Piper Arrow", Small),
    ("PA32", "Piper Saratoga", Small), ("PA34", "Piper Seneca", Small),
    ("PA44", "Piper Seminole", Small), ("PA46", "Piper Malibu", Small),
    ("PA18", "Piper Super Cub", Small), ("J3", "Piper Cub", Small),
    ("PA31", "Piper Navajo", Small), ("SR20", "Cirrus SR20", Small),
    ("SR22", "Cirrus SR22", Small), ("S22T", "Cirrus SR22T", Small),
    ("BE33", "Beechcraft Debonair", Small), ("BE35", "Beechcraft Bonanza", Small),
    ("BE36", "Beechcraft Bonanza", Small), ("BE55", "Beechcraft Baron", Small),
    ("BE58", "Beechcraft Baron", Small), ("BE76", "Beechcraft Duchess", Small),
    ("M20P", "Mooney M20", Small), ("M20T", "Mooney M20 Turbo", Small),
    ("DA40", "Diamond DA40", Small), ("DA42", "Diamond DA42", Small),
    ("DA62", "Diamond DA62", Small), ("DA20", "Diamond DA20", Small),
    ("AA5", "Grumman Tiger", Small), ("RV7", "Van's RV-7", Small),
    ("RV8", "Van's RV-8", Small), ("RV10", "Van's RV-10", Small),
    ("COL4", "Cessna TTx", Small), ("GA8", "GippsAero Airvan", Small),
    ("PA28", "Piper Cherokee", Small),
    // Helicopters
    ("R22", "Robinson R22", Helicopter), ("R44", "Robinson R44", Helicopter),
    ("R66", "Robinson R66", Helicopter), ("EC20", "Airbus H120", Helicopter),
    ("EC30", "Airbus H130", Helicopter), ("EC35", "Airbus H135", Helicopter),
    ("EC45", "Airbus H145", Helicopter), ("EC55", "Airbus H155", Helicopter),
    ("AS50", "Airbus AStar", Helicopter), ("AS55", "Airbus TwinStar", Helicopter),
    ("AS65", "Airbus Dauphin", Helicopter), ("A109", "Leonardo AW109", Helicopter),
    ("A119", "Leonardo AW119", Helicopter), ("A139", "Leonardo AW139", Helicopter),
    ("A169", "Leonardo AW169", Helicopter), ("B06", "Bell 206 JetRanger", Helicopter),
    ("B407", "Bell 407", Helicopter), ("B412", "Bell 412", Helicopter),
    ("B429", "Bell 429", Helicopter), ("B505", "Bell 505", Helicopter),
    ("S76", "Sikorsky S-76", Helicopter), ("S92", "Sikorsky S-92", Helicopter),
    ("H60", "Sikorsky Black Hawk", Military), ("H47", "Boeing Chinook", Military),
    ("MD52", "MD 520N", Helicopter), ("MD60", "MD 600N", Helicopter),
    ("EN48", "Enstrom 480", Helicopter),
    // Military and government
    ("C130", "Lockheed C-130 Hercules", Military), ("C30J", "Lockheed C-130J Hercules", Military),
    ("C17", "Boeing C-17 Globemaster", Military), ("C5M", "Lockheed C-5 Galaxy", Military),
    ("K35R", "Boeing KC-135 Stratotanker", Military), ("KC46", "Boeing KC-46 Pegasus", Military),
    ("KC10", "McDonnell Douglas KC-10", Military), ("P8", "Boeing P-8 Poseidon", Military),
    ("E3TF", "Boeing E-3 Sentry", Military), ("E6", "Boeing E-6 Mercury", Military),
    ("F16", "F-16 Fighting Falcon", Military), ("F15", "F-15 Eagle", Military),
    ("F18S", "F/A-18 Super Hornet", Military), ("F18H", "F/A-18 Hornet", Military),
    ("F35", "F-35 Lightning II", Military), ("F22", "F-22 Raptor", Military),
    ("A10", "A-10 Thunderbolt", Military), ("T38", "T-38 Talon", Military),
    ("T6", "T-6 Texan II", Military), ("V22", "V-22 Osprey", Military),
    ("C12", "Beechcraft C-12 Huron", Military), ("C2", "Grumman C-2 Greyhound", Military),
    ("E2", "Grumman E-2 Hawkeye", Military), ("B52", "Boeing B-52", Military),
    ("HC30", "HC-130 Hercules", Military), ("C40", "Boeing C-40 Clipper", Military),
    ("GLF3", "Gulfstream III", BizJet),
];

pub fn lookup(code: &str) -> Option<(&'static str, Kind)> {
    TYPES
        .iter()
        .find(|(c, _, _)| c.eq_ignore_ascii_case(code))
        .map(|(_, n, k)| (*n, *k))
}

/// The kind an ADS-B emitter category says (A1 light ... A7 rotorcraft).
pub fn kind_of_category(cat: &str) -> Option<Kind> {
    match cat {
        "A1" => Some(Small),
        "A2" => Some(BizJet),
        "A3" | "A4" => Some(Airliner),
        "A5" => Some(WideBody),
        "A7" => Some(Helicopter),
        "B1" => Some(Glider),
        "B2" => Some(Balloon),
        "B6" => Some(Drone),
        _ => None,
    }
}

/// "BOEING 737-800" -> "Boeing 737-800", "EMBRAER ERJ-145" -> "Embraer
/// ERJ-145": words of letters lose their capitals, model codes keep them.
pub fn tidy(desc: &str) -> String {
    desc.split_whitespace()
        .map(|w| {
            let letters = w.chars().all(|c| c.is_ascii_alphabetic());
            if letters && w.len() > 3 && w.chars().all(|c| c.is_ascii_uppercase()) {
                let mut s = w[..1].to_string();
                s.push_str(&w[1..].to_ascii_lowercase());
                s
            } else {
                w.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// The aircraft's name and kind, as well as can be told.
pub fn describe(code: &str, desc: &str, category: &str, military: bool) -> (String, Option<Kind>) {
    let fallback_kind = || {
        if military {
            Some(Military)
        } else {
            kind_of_category(category)
        }
    };
    if let Some((name, kind)) = lookup(code) {
        return (name.to_string(), Some(kind));
    }
    let name = if !desc.is_empty() { tidy(desc) } else { code.to_string() };
    (name, fallback_kind())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert_eq!(
            describe("E145", "", "A3", false),
            ("Embraer ERJ-145".into(), Some(Regional))
        );
        assert_eq!(describe("e145", "", "", false).0, "Embraer ERJ-145");
        assert_eq!(tidy("EMBRAER ERJ-145"), "Embraer ERJ-145");
        assert_eq!(tidy("PIPER PA-28-181 ARCHER"), "Piper PA-28-181 Archer");
        assert_eq!(
            describe("ZZZZ", "CESSNA 172 SKYHAWK", "A1", false),
            ("Cessna 172 Skyhawk".into(), Some(Small))
        );
        assert_eq!(describe("ZZZZ", "", "A7", false), ("ZZZZ".into(), Some(Helicopter)));
        assert_eq!(describe("ZZZZ", "", "A3", true).1, Some(Military));
        // No code appears twice.
        let mut codes: Vec<&str> = TYPES.iter().map(|t| t.0).collect();
        codes.sort();
        let n = codes.len();
        codes.dedup();
        assert_eq!(codes.len(), n);
    }
}
