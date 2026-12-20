use chrono::{DateTime, Duration, Utc};
use chrono_tz::Tz;
use serde::Deserialize;
use serde_json::Value;
use std::{env, process::Command, thread, time};
mod canvas;

const FBINK: &str = "/mnt/us/libkh/bin/fbink";
const API: &str = "https://api.transitous.org/api/v6/map/trips";

#[derive(Deserialize)]
struct Config {
    version: u8,
    name: String,
    latitude: f64,
    longitude: f64,
    #[serde(default = "default_timezone")]
    timezone: String,
    #[serde(default)]
    label: String,
}

fn default_timezone() -> String {
    "Europe/Berlin".into()
}

struct Passage {
    at: DateTime<Utc>,
    segment_departure: DateTime<Utc>,
    line: String,
    train: String,
    operator: String,
    trip_id: String,
    destination: String,
    origin: String,
    from: String,
    to: String,
    quality: &'static str,
    distance: f64,
}

fn value_string(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

fn field<'a>(v: &'a Value, path: &[&str]) -> Option<&'a Value> {
    path.iter().try_fold(v, |current, key| current.get(*key))
}

fn timestamp(v: Option<&Value>) -> Option<DateTime<Utc>> {
    match v? {
        Value::String(s) => DateTime::parse_from_rfc3339(s)
            .ok()
            .map(|t| t.with_timezone(&Utc)),
        Value::Number(n) => {
            let raw = n.as_i64()?;
            let seconds = if raw > 10_000_000_000 { raw / 1000 } else { raw };
            DateTime::from_timestamp(seconds, 0)
        }
        _ => None,
    }
}

fn decode_polyline(encoded: &str) -> Vec<(f64, f64)> {
    let bytes = encoded.as_bytes();
    let (mut index, mut lat, mut lon) = (0usize, 0i64, 0i64);
    let mut points = Vec::new();
    while index < bytes.len() {
        let mut values = [0i64; 2];
        for value in &mut values {
            let (mut result, mut shift) = (0i64, 0);
            loop {
                if index >= bytes.len() {
                    return points;
                }
                let byte = (bytes[index] as i64) - 63;
                index += 1;
                result |= (byte & 0x1f) << shift;
                shift += 5;
                if byte < 0x20 {
                    break;
                }
            }
            *value = if result & 1 != 0 { !(result >> 1) } else { result >> 1 };
        }
        lat += values[0];
        lon += values[1];
        points.push((lat as f64 / 100_000.0, lon as f64 / 100_000.0));
    }
    points
}

fn meters(a: (f64, f64), b: (f64, f64)) -> f64 {
    let (lat1, lat2) = (a.0.to_radians(), b.0.to_radians());
    let (dlat, dlon) = ((b.0 - a.0).to_radians(), (b.1 - a.1).to_radians());
    let h = (dlat / 2.0).sin().powi(2)
        + lat1.cos() * lat2.cos() * (dlon / 2.0).sin().powi(2);
    6_371_000.0 * 2.0 * h.sqrt().atan2((1.0 - h).sqrt())
}

fn project(point: (f64, f64), a: (f64, f64), b: (f64, f64)) -> (f64, f64) {
    let scale_x = point.0.to_radians().cos() * 111_320.0;
    let ax = a.1 * scale_x;
    let ay = a.0 * 111_320.0;
    let bx = b.1 * scale_x;
    let by = b.0 * 111_320.0;
    let px = point.1 * scale_x;
    let py = point.0 * 111_320.0;
    let dx = bx - ax;
    let dy = by - ay;
    let t = (((px - ax) * dx + (py - ay) * dy) / (dx * dx + dy * dy).max(1.0))
        .clamp(0.0, 1.0);
    let q = ((ay + t * dy) / 111_320.0, (ax + t * dx) / scale_x);
    (meters(point, q), t)
}

fn make_passage(segment: &Value, cfg: &Config) -> Option<Passage> {
    let mode = value_string(segment.get("mode")).to_ascii_uppercase();
    if !mode.is_empty()
        && !["RAIL", "TRAIN", "SUBURBAN", "REGIONAL", "LONG_DISTANCE"]
            .iter()
            .any(|allowed| mode.contains(allowed))
    {
        return None;
    }
    let polyline = segment.get("polyline")?.as_str()?;
    let points = decode_polyline(polyline);
    if points.len() < 2 {
        return None;
    }
    let target = (cfg.latitude, cfg.longitude);
    let (mut nearest, mut along, mut total) = (f64::MAX, 0.0, 0.0);
    for pair in points.windows(2) {
        let length = meters(pair[0], pair[1]);
        let (distance, fraction) = project(target, pair[0], pair[1]);
        if distance < nearest {
            nearest = distance;
            along = total + length * fraction;
        }
        total += length;
    }
    if nearest > 500.0 || total < 1.0 {
        return None;
    }
    let predicted_start = timestamp(segment.get("departure"));
    let predicted_end = timestamp(segment.get("arrival"));
    let scheduled_start = timestamp(segment.get("scheduledDeparture"));
    let scheduled_end = timestamp(segment.get("scheduledArrival"));
    let realtime = segment.get("realTime").and_then(Value::as_bool) == Some(true);
    let (start, end, quality) = match (predicted_start, predicted_end) {
        (Some(a), Some(b)) if realtime && b > a => (a, b, "Echtzeit-Schätzung"),
        _ => match (scheduled_start, scheduled_end) {
            (Some(a), Some(b)) if b > a => (a, b, "Fahrplan-Schätzung"),
            _ => return None,
        },
    };
    let at = start + Duration::milliseconds(((end - start).num_milliseconds() as f64
        * (along / total).clamp(0.0, 1.0)) as i64);
    let trips = segment.get("trips").and_then(Value::as_array);
    let trip = trips.and_then(|ts| ts.first());
    Some(Passage {
        at,
        segment_departure: start,
        line: trip
            .map(|t| value_string(t.get("displayName")))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| {
                value_string(segment.get("displayName"))
                    .if_empty("Zug")
            }),
        train: trip
            .map(|t| {
                ["trainNumber", "tripShortName", "displayName"]
                    .iter()
                    .map(|key| value_string(t.get(*key)))
                    .find(|value| !value.is_empty())
                    .unwrap_or_default()
            })
            .unwrap_or_default(),
        operator: value_string(segment.get("agencyName")),
        trip_id: trip.map(|t| value_string(t.get("tripId"))).unwrap_or_default(),
        destination: String::new(),
        origin: String::new(),
        from: value_string(field(segment, &["from", "name"])),
        to: value_string(field(segment, &["to", "name"])),
        quality,
        distance: nearest,
    })
}

trait IfEmpty {
    fn if_empty(self, fallback: &str) -> String;
}

impl IfEmpty for String {
    fn if_empty(self, fallback: &str) -> String {
        if self.is_empty() { fallback.into() } else { self }
    }
}

fn transitous(cfg: &Config) -> Result<Vec<Passage>, String> {
    let now = Utc::now();
    let start = now - Duration::minutes(20);
    let end = now + Duration::minutes(120);
    let pad = 0.035;
    let min = format!("{:.5},{:.5}", cfg.latitude - pad, cfg.longitude + pad);
    let max = format!("{:.5},{:.5}", cfg.latitude + pad, cfg.longitude - pad);
    let body = ureq::get(API)
        .set("User-Agent", "Railwatch/0.1 (Kindle PW2 personal dashboard)")
        .query("min", &min)
        .query("max", &max)
        .query("zoom", "13")
        .query("startTime", &start.to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
        .query("endTime", &end.to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
        .query("precision", "5")
        .call()
        .map_err(|e| format!("Datenabruf fehlgeschlagen: {e}"))?
        .into_string()
        .map_err(|e| format!("Antwort konnte nicht gelesen werden: {e}"))?;
    let data: Value =
        serde_json::from_str(&body).map_err(|e| format!("Ungültige Transitous-Antwort: {e}"))?;
    let segments = data
        .as_array()
        .or_else(|| data.get("trips").and_then(Value::as_array))
        .or_else(|| data.get("segments").and_then(Value::as_array))
        .ok_or_else(|| "Transitous-Antwort enthält keine Zugabschnitte.".to_string())?;
    let mut passages: Vec<_> = segments
        .iter()
        .filter_map(|s| make_passage(s, cfg))
        .filter(|p| p.at >= now - Duration::minutes(5))
        .collect();
    if std::env::args().any(|a| a == "--probe") {
        eprintln!("{} segments returned", segments.len());
        for s in segments.iter().filter(|s| value_string(s.get("mode")) == "SUBURBAN") {
            let p = make_passage(s, cfg);
            eprintln!("{} -> {}: {}", value_string(field(s, &["from", "name"])), value_string(field(s, &["to", "name"])), p.map(|x| format!("{} {:.0}m", x.at, x.distance)).unwrap_or_else(|| "not matched".into()));
        }
    }
    passages.sort_by_key(|p| p.at);
    passages.dedup_by(|a, b| {
        a.line == b.line
            && a.from == b.from
            && a.to == b.to
            && (a.at - b.at).num_minutes().abs() < 2
    });
    for passage in passages.iter_mut().take(4) {
        if passage.trip_id.is_empty() { continue; }
        let response = ureq::get("https://api.transitous.org/api/v6/trip")
            .set("User-Agent", "Railwatch/0.1 (Kindle PW2 personal dashboard)")
            .timeout(time::Duration::from_secs(8))
            .query("tripId", &passage.trip_id)
            .call();
        if let Ok(response) = response {
            if let Ok(body) = response.into_string() {
                if let Ok(detail) = serde_json::from_str::<Value>(&body) {
                    if let Some(leg) = detail.get("legs").and_then(Value::as_array).and_then(|legs| legs.first()) {
                        passage.destination = value_string(leg.get("headsign"));
                        if passage.destination.is_empty() {
                            passage.destination = value_string(field(leg, &["to", "name"]));
                        }
                        passage.operator = value_string(leg.get("agencyName"));
                        passage.train = value_string(leg.get("tripShortName"));
                        passage.origin = value_string(field(leg, &["from", "name"]));
                    }
                }
            }
        }
    }
    Ok(passages)
}

fn fbink(args: &[&str], text: &str) {
    let mut command = Command::new(FBINK);
    command.args(args).arg(text);
    let _ = command.status();
}

fn draw_error(message: &str) {
    fbink(&["-c"], "ZUGRADAR\n\nDaten nicht verfuegbar");
    fbink(&["-x", "3", "-y", "6"], message);
    fbink(&["-x", "3", "-y", "12"], "Bitte WLAN pruefen und erneut starten.");
}

fn short(text: &str, max: usize) -> String {
    let text = text.replace("(Oldb)", "").replace(" Hauptbahnhof", " Hbf");
    if text.chars().count() > max {
        format!("{}…", text.chars().take(max - 1).collect::<String>())
    } else {
        text
    }
}

fn render(cfg: &Config, tz: Tz, passages: &[Passage], fetched: DateTime<Utc>, path: &str) -> Result<(), String> {
    let mut c = canvas::Canvas::new(758, 1024);
    c.bold("Zugradar", 42, 60, 42.0, 15);
    c.train_icon(680, 23);
    let subtitle = if cfg.label.is_empty() {
        cfg.name.clone()
    } else {
        cfg.label.clone()
    };
    c.text(&short(&subtitle, 35), 42, 104, 27.0, 80);
    c.rect(42, 130, 674, 2, 60);
    c.text("NÄCHSTE VORBEIFAHRT", 42, 178, 26.0, 20);
    let upcoming: Vec<_> = passages.iter().filter(|p| p.at >= Utc::now()).collect();
    if let Some(next) = upcoming.first() {
        let mins = ((next.at - Utc::now()).num_seconds().max(0) + 59) / 60;
        c.bold(&format!("In {mins} Min."), 42, 275, 80.0, 10);
        c.rect(42, 298, 125, 68, 28);
        let line = short(&next.line, 8);
        let line_x = 104 - (c.text_width(&line, 28.0) / 2.0) as i32;
        c.text(&line, line_x, 343, 28.0, 250);
        let direction = if next.destination.is_empty() { &next.to } else { &next.destination };
        let prefix = if next.destination.is_empty() { "Nächster Halt: " } else { "Richtung " };
        c.text(&format!("{}{}", prefix, short(direction, 22)), 184, 325, 29.0, 20);
        c.text(next.quality, 184, 358, 23.0, 85);
        c.text(&short(&cfg.name, 18), 320, 413, 20.0, 35);
        c.rect(66, 442, 628, 3, 35);
        c.circle(66, 443, 7, 35);
        c.circle(694, 443, 7, 35);
        for i in 0..6 { c.rect(377, 421 + i * 7, 3, 4, 35); }
        let now = Utc::now();
        if now >= next.segment_departure && now <= next.at {
            let total = (next.at - next.segment_departure).num_seconds().max(1) as f64;
            let elapsed = (now - next.segment_departure).num_seconds().max(0) as f64;
            let badge_x = (66.0 + (elapsed / total).clamp(0.0, 1.0) * 295.0) as i32;
            c.rect(badge_x - 30, 421, 60, 44, 28);
            let label = short(&next.line, 5);
            let label_x = badge_x - (c.text_width(&label, 18.0) / 2.0) as i32;
            c.bold(&label, label_x, 450, 18.0, 250);
        }
        let origin = if next.origin.is_empty() { &next.from } else { &next.origin };
        let destination = if next.destination.is_empty() { &next.to } else { &next.destination };
        c.text(&short(origin, 22), 66, 482, 22.0, 50);
        c.text_right(&short(destination, 22), 694, 482, 22.0, 50);
    } else {
        c.text("Keine Vorbeifahrt", 42, 260, 46.0, 20);
        c.text("im Abfragezeitraum gefunden.", 42, 305, 27.0, 80);
    }
    c.rect(42, 553, 674, 2, 60);
    c.text("WEITERE ZÜGE", 42, 603, 26.0, 20);
    for (i, p) in upcoming.iter().skip(1).take(3).enumerate() {
        let local = p.at.with_timezone(&tz);
        let y = 665 + i as i32 * 82;
        c.text(&format!("{}  {}", local.format("%H:%M"), short(&p.line, 10)), 42, y, 29.0, 20);
        let destination = if p.destination.is_empty() { format!("via {}", p.to) } else { p.destination.clone() };
        c.text_right(&short(&destination, 22), 716, y, 29.0, 20);
        c.rect(42, y + 28, 674, 1, 150);
    }
    c.text(&format!("Datenstand {}", fetched.with_timezone(&tz).format("%H:%M")), 42, 952, 21.0, 85);
    c.text_right("Zeit und Position geschätzt", 716, 952, 21.0, 85);
    c.save(path)
}

fn draw(cfg: &Config, tz: Tz, passages: &[Passage], fetched: DateTime<Utc>) {
    let path = "/tmp/railwatch-screen.png";
    if let Err(e) = render(cfg, tz, passages, fetched, path) {
        draw_error(&format!("Bildfehler: {e}"));
        return;
    }
    let _ = Command::new(FBINK).args(["-q", "-c", "-i", path]).status();
}

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.iter().any(|a| a == "--preview") {
        let cfg: Config = serde_json::from_str(include_str!("../config.example.json")).expect("example config");
        let now = Utc::now();
        let sample = ["Oldenburg Hbf", "Bremen Hbf", "Osnabrück", "Wilhelmshaven"];
        let passages: Vec<Passage> = sample.iter().enumerate().map(|(i, to)| Passage {
            at: now + Duration::minutes(4 + i as i64 * 16),
            segment_departure: now - Duration::minutes(4),
            line: ["RE 1", "RS 3", "RE 18", "RE 1"][i].into(),
            train: String::new(),
            operator: String::new(),
            trip_id: String::new(),
            destination: (*to).into(),
            origin: "Oldenburg Hbf".into(),
            from: "Wüsting".into(),
            to: (*to).into(),
            quality: "Echtzeit-Schätzung",
            distance: 173.0,
        }).collect();
        render(&cfg, chrono_tz::Europe::Berlin, &passages, now, "preview.png").expect("preview");
        println!("Wrote preview.png (synthetic sample data)");
        return;
    }
    let probe = args.iter().any(|arg| arg == "--probe");
    let path = args
        .iter()
        .skip(1)
        .find(|arg| *arg != "--probe")
        .cloned()
        .unwrap_or_else(|| "/mnt/us/documents/railwatch.json".into());
    let config = match std::fs::read_to_string(path)
        .map_err(|e| format!("Koordinaten-Datei fehlt: {e}"))
        .and_then(|s| serde_json::from_str::<Config>(&s).map_err(|e| format!("JSON-Fehler: {e}")))
    {
        Ok(cfg) => cfg,
        Err(e) => {
            if probe { eprintln!("{e}"); } else { draw_error(&e); }
            return;
        }
    };
    if config.version != 1
        || !config.latitude.is_finite()
        || !(-90.0..=90.0).contains(&config.latitude)
        || !config.longitude.is_finite()
        || !(-180.0..=180.0).contains(&config.longitude)
    {
        if probe { eprintln!("Koordinaten oder JSON-Version ungueltig."); } else { draw_error("Koordinaten oder JSON-Version ungueltig."); }
        return;
    }
    let tz = config.timezone.parse::<Tz>().unwrap_or(chrono_tz::Europe::Berlin);
    match transitous(&config) {
        Ok(passages) if probe => {
            println!("{} candidate passages", passages.len());
            for p in passages.iter().take(10) {
                println!("{} {} {} -> {} | trip: {} -> {} ({}, {:.0} m)", p.at.with_timezone(&tz), p.line, p.from, p.to, p.origin, p.destination, p.quality, p.distance);
            }
        }
        Ok(passages) => {
            thread::sleep(time::Duration::from_secs(3));
            let fetched_at = Utc::now();
            loop {
                draw(&config, tz, &passages, fetched_at);
                if Utc::now() - fetched_at >= Duration::minutes(10) { break; }
                thread::sleep(time::Duration::from_secs(60));
            }
        }
        Err(e) if probe => eprintln!("{e}"),
        Err(e) => draw_error(&e),
    }
}
