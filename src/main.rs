use chrono::{DateTime, Duration, Utc};
use chrono_tz::Tz;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::HashMap, env, io::Read, process::Command, thread, time};
mod canvas;
mod touch;

const FBINK: &str = "/mnt/us/libkh/bin/fbink";
const API: &str = "https://api.transitous.org/api/v6/map/trips";
const CACHE: &str = "/mnt/us/extensions/Railwatch/cache.json";
const USER_AGENT: &str = concat!("Railwatch/", env!("CARGO_PKG_VERSION"), " (Kindle; mailto:contact@example.org)");
const PASSAGE_GRACE_SECONDS: i64 = 120;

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
    #[serde(default)]
    automatic_refresh: bool,
}

fn default_timezone() -> String {
    "Europe/Berlin".into()
}

#[derive(Serialize, Deserialize)]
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
    quality: String,
    distance: f64,
}

#[derive(Serialize, Deserialize)]
struct Snapshot {
    version: u8,
    latitude: f64,
    longitude: f64,
    fetched_at: DateTime<Utc>,
    passages: Vec<Passage>,
}

fn save_snapshot(cfg: &Config, passages: Vec<Passage>, fetched_at: DateTime<Utc>) -> Snapshot {
    let snapshot = Snapshot {
        version: 1,
        latitude: cfg.latitude,
        longitude: cfg.longitude,
        fetched_at,
        passages,
    };
    if let Ok(bytes) = serde_json::to_vec(&snapshot) {
        let temporary = format!("{CACHE}.tmp");
        if std::fs::write(&temporary, bytes).is_ok() {
            let _ = std::fs::rename(temporary, CACHE);
        }
    }
    snapshot
}

fn load_snapshot(cfg: &Config) -> Option<Snapshot> {
    let bytes = std::fs::read(CACHE).ok()?;
    let snapshot: Snapshot = serde_json::from_slice(&bytes).ok()?;
    if snapshot.version != 1
        || snapshot.latitude != cfg.latitude
        || snapshot.longitude != cfg.longitude
        || snapshot.fetched_at > Utc::now() + Duration::minutes(5)
    {
        return None;
    }
    Some(snapshot)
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
                if index >= bytes.len() || shift >= 60 || !(63..=126).contains(&bytes[index]) {
                    return Vec::new();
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
        lat = match lat.checked_add(values[0]) { Some(v) => v, None => return Vec::new() };
        lon = match lon.checked_add(values[1]) { Some(v) => v, None => return Vec::new() };
        let point = (lat as f64 / 100_000.0, lon as f64 / 100_000.0);
        if !(-90.0..=90.0).contains(&point.0) || !(-180.0..=180.0).contains(&point.1) {
            return Vec::new();
        }
        points.push(point);
    }
    points
}

fn meters(a: (f64, f64), b: (f64, f64)) -> f64 {
    let (lat1, lat2) = (a.0.to_radians(), b.0.to_radians());
    let (dlat, dlon) = ((b.0 - a.0).to_radians(), (b.1 - a.1).to_radians());
    let h = (dlat / 2.0).sin().powi(2)
        + lat1.cos() * lat2.cos() * (dlon / 2.0).sin().powi(2);
    let h = h.clamp(0.0, 1.0);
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
    if !["RAIL", "TRAIN", "SUBURBAN", "REGIONAL", "LONG_DISTANCE"]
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
        (Some(a), Some(b)) if realtime && b > a && total / (b - a).num_seconds() as f64 <= 125.0 => (a, b, "Echtzeit-Schätzung"),
        _ => match (scheduled_start, scheduled_end) {
            (Some(a), Some(b)) if b > a && total / (b - a).num_seconds() as f64 <= 125.0 => (a, b, "Fahrplan-Schätzung"),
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
        quality: quality.into(),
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

#[derive(Clone)]
struct TripDetails {
    origin: String,
    destination: String,
    operator: String,
    train: String,
    fetched: DateTime<Utc>,
}

struct FetchError {
    message: String,
    retry_after: Option<time::Duration>,
    status: Option<u16>,
}

impl From<String> for FetchError {
    fn from(message: String) -> Self {
        Self { message, retry_after: None, status: None }
    }
}

fn fetch_error(error: ureq::Error) -> FetchError {
    let retry_after = match &error {
        ureq::Error::Status(_, response) => response.header("Retry-After").and_then(|value| {
            value.parse::<u64>().ok().map(time::Duration::from_secs).or_else(|| {
                DateTime::parse_from_rfc2822(value).ok().map(|when| {
                    time::Duration::from_secs((when.with_timezone(&Utc) - Utc::now()).num_seconds().max(0) as u64)
                })
            })
        }),
        _ => None,
    };
    let status = match &error { ureq::Error::Status(code, _) => Some(*code), _ => None };
    FetchError { message: format!("Datenabruf fehlgeschlagen: {error}"), retry_after, status }
}

fn poll_interval(next: Option<DateTime<Utc>>, now: DateTime<Utc>) -> time::Duration {
    let seconds = next.map(|at| (at - now).num_seconds().max(0));
    time::Duration::from_secs(match seconds {
        Some(s) if s <= 5 * 60 => 60,
        Some(s) if s <= 15 * 60 => 120,
        Some(s) if s <= 60 * 60 => 300,
        _ => 900,
    })
}

fn still_visible(at: DateTime<Utc>, now: DateTime<Utc>) -> bool {
    at >= now - Duration::seconds(PASSAGE_GRACE_SECONDS)
}

fn transitous(cfg: &Config, details: &mut HashMap<String, TripDetails>) -> Result<Vec<Passage>, FetchError> {
    let now = Utc::now();
    let start = now - Duration::minutes(20);
    let end = now + Duration::minutes(120);
    let pad = 0.035;
    let min = format!("{:.5},{:.5}", cfg.latitude - pad, cfg.longitude + pad);
    let max = format!("{:.5},{:.5}", cfg.latitude + pad, cfg.longitude - pad);
    let body = ureq::get(API)
        .set("User-Agent", USER_AGENT)
        .query("min", &min)
        .query("max", &max)
        .query("zoom", "13")
        .query("startTime", &start.to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
        .query("endTime", &end.to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
        .query("precision", "5")
        .timeout(time::Duration::from_secs(20))
        .call()
        .map_err(fetch_error)?
        .into_reader();
    let mut buffer = Vec::new();
    body.take(10_000_001).read_to_end(&mut buffer)
        .map_err(|e| format!("Antwort konnte nicht gelesen werden: {e}"))?;
    if buffer.len() > 10_000_000 {
        return Err(String::from("Transitous-Antwort zu gross.").into());
    }
    let data: Value =
        serde_json::from_slice(&buffer).map_err(|e| format!("Ungültige Transitous-Antwort: {e}"))?;
    let segments = data
        .as_array()
        .or_else(|| data.get("trips").and_then(Value::as_array))
        .or_else(|| data.get("segments").and_then(Value::as_array))
        .ok_or_else(|| "Transitous-Antwort enthält keine Zugabschnitte.".to_string())?;
    let mut passages: Vec<_> = segments
        .iter()
        .filter_map(|s| make_passage(s, cfg))
        .filter(|p| still_visible(p.at, now) && p.at <= end)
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
        !a.trip_id.is_empty() && a.trip_id == b.trip_id
            && a.from == b.from
            && a.to == b.to
            && (a.at - b.at).num_minutes().abs() < 2
    });
    details.retain(|_, entry| now - entry.fetched < Duration::hours(6));
    for passage in passages.iter_mut().take(4) {
        if passage.trip_id.is_empty() { continue; }
        if let Some(entry) = details.get(&passage.trip_id) {
            passage.origin = entry.origin.clone();
            passage.destination = entry.destination.clone();
            passage.operator = entry.operator.clone();
            passage.train = entry.train.clone();
            continue;
        }
        let response = ureq::get("https://api.transitous.org/api/v6/trip")
            .set("User-Agent", USER_AGENT)
            .timeout(time::Duration::from_secs(8))
            .query("tripId", &passage.trip_id)
            .call();
        let response = match response {
            Ok(response) => response,
            Err(error @ ureq::Error::Status(429 | 503, _)) => return Err(fetch_error(error)),
            Err(_) => continue,
        };
        {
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
                        if details.len() >= 256 { details.clear(); }
                        details.insert(passage.trip_id.clone(), TripDetails {
                            origin: passage.origin.clone(), destination: passage.destination.clone(),
                            operator: passage.operator.clone(), train: passage.train.clone(), fetched: now,
                        });
                    }
                }
            }
        }
    }
    Ok(passages)
}

fn draw_message(title: &str, detail: &str) {
    let mut c = canvas::Canvas::new(758, 1024);
    c.bold("Zugradar", 42, 60, 42.0, 15);
    c.train_icon(668, 56);
    c.rect(42, 130, 674, 2, 60);
    c.bold(title, 42, 245, 42.0, 20);
    c.text(detail, 42, 305, 24.0, 75);
    let path = "/tmp/railwatch-screen.png";
    if c.save(path).is_ok() {
        let _ = Command::new(FBINK).args(["-q", "-c", "-i", path]).status();
    }
}

fn draw_error(message: &str) {
    eprintln!("{message}");
    draw_message("Daten nicht verfügbar", "WLAN prüfen und in KUAL neu laden.");
}

fn short(text: &str, max: usize) -> String {
    let text = text.replace("(Oldb)", "").replace(" Hauptbahnhof", " Hbf");
    if text.chars().count() > max {
        format!("{}…", text.chars().take(max - 1).collect::<String>())
    } else {
        text
    }
}

fn operator_logo(operator: &str) -> Option<(&'static [u8], usize, usize)> {
    let operator = operator.to_lowercase();
    if operator.contains("nordwestbahn") {
        Some((include_bytes!("../assets/nordwestbahn.png"), 190, 66))
    } else if operator.contains("deutsche bahn")
        || operator == "db"
        || operator.starts_with("db regio")
        || operator.starts_with("db fernverkehr")
    {
        Some((include_bytes!("../assets/deutsche-bahn.png"), 80, 56))
    } else {
        None
    }
}

fn line_and_number(p: &Passage) -> (&str, Option<&str>) {
    let display = p.line.trim();
    if let Some((line, suffix)) = display.rsplit_once(" (") {
        if let Some(number) = suffix.strip_suffix(')') {
            if !line.is_empty() && !number.is_empty() && number.chars().all(|c| c.is_ascii_digit()) {
                return (line, Some(number));
            }
        }
    }
    let number = p.train.trim();
    let number = if !number.is_empty() && number.chars().all(|c| c.is_ascii_digit()) {
        Some(number)
    } else {
        None
    };
    (display, number)
}

fn fit_text(c: &canvas::Canvas, text: &str, preferred: f32, max_width: f32) -> f32 {
    let width = c.text_width(text, preferred);
    if width <= max_width || width == 0.0 { preferred } else { preferred * max_width / width }
}

fn render(cfg: &Config, tz: Tz, passages: &[Passage], fetched: DateTime<Utc>, offline: bool, path: &str) -> Result<(), String> {
    let mut c = canvas::Canvas::new(758, 1024);
    c.bold("Zugradar", 42, 60, 42.0, 15);
    c.train_icon(668, 56);
    let subtitle = if cfg.label.is_empty() {
        cfg.name.clone()
    } else {
        cfg.label.clone()
    };
    c.text(&short(&subtitle, 35), 42, 104, 27.0, 80);
    c.rect(42, 130, 674, 2, 60);
    c.text("NÄCHSTE VORBEIFAHRT", 42, 178, 26.0, 20);
    let display_now = Utc::now();
    let upcoming: Vec<_> = passages.iter().filter(|p| still_visible(p.at, display_now)).collect();
    let stale_after = if cfg.automatic_refresh { 20 } else { 10 };
    let stale = offline || Utc::now() - fetched >= Duration::minutes(stale_after);
    if stale {
        c.bold(if offline { "Keine Verbindung" } else { "Daten veraltet" }, 42, 250, 48.0, 20);
        c.text("Bitte in KUAL neu laden.", 42, 300, 27.0, 80);
    } else if let Some(next) = upcoming.first() {
        if let Some((logo, width, height)) = operator_logo(&next.operator) {
            if let Err(error) = c.logo(logo, 716 - width as i32, 145, width, height) {
                eprintln!("Operator logo could not be rendered: {error}");
            }
        }
        let mins = ((next.at - display_now).num_seconds().max(0) + 59) / 60;
        if next.at <= display_now {
            c.bold("Jetzt", 42, 275, 80.0, 10);
        } else {
            c.bold(&format!("In {mins} Min."), 42, 275, 80.0, 10);
        }
        c.rect(42, 298, 125, 68, 28);
        let (line, number) = line_and_number(next);
        let size = fit_text(&c, line, 28.0, 109.0);
        let line_x = 104 - (c.text_width(line, size) / 2.0) as i32;
        c.text(line, line_x, 343, size, 250);
        let direction = if next.destination.is_empty() { &next.to } else { &next.destination };
        let prefix = if next.destination.is_empty() { "Nächster Halt: " } else { "Richtung " };
        c.text(&format!("{}{}", prefix, short(direction, 22)), 184, 325, 29.0, 20);
        let quality = if next.at <= display_now {
            format!("Erwartet {} · Schätzung", next.at.with_timezone(&tz).format("%H:%M"))
        } else {
            next.quality.clone()
        };
        let detail = match number { Some(n) => format!("Zug {n} · {quality}"), None => quality };
        let detail_size = fit_text(&c, &detail, 23.0, 532.0);
        c.text(&detail, 184, 358, detail_size, 85);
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
            let marker_size = fit_text(&c, line, 18.0, 48.0);
            let label_x = badge_x - (c.text_width(line, marker_size) / 2.0) as i32;
            c.bold(line, label_x, 450, marker_size, 250);
        }
        let origin = if next.origin.is_empty() { &next.from } else { &next.origin };
        let destination = if next.destination.is_empty() { &next.to } else { &next.destination };
        c.text(&short(origin, 22), 66, 493, 22.0, 50);
        c.text_right(&short(destination, 22), 694, 493, 22.0, 50);
        c.text(&format!("Anzeige {} · Schätzung", Utc::now().with_timezone(&tz).format("%H:%M")), 42, 525, 18.0, 85);
    } else {
        c.text("Keine Vorbeifahrt", 42, 260, 46.0, 20);
        c.text("im Abfragezeitraum gefunden.", 42, 305, 27.0, 80);
    }
    c.rect(42, 553, 674, 2, 60);
    c.text(if stale { "LETZTE DATEN (VERALTET)" } else { "WEITERE ZÜGE" }, 42, 603, 26.0, 20);
    for (i, p) in upcoming.iter().skip(1).take(3).enumerate() {
        let local = p.at.with_timezone(&tz);
        let y = 665 + i as i32 * 82;
        let destination = if p.destination.is_empty() { format!("via {}", p.to) } else { p.destination.clone() };
        let destination = short(&destination, 22);
        let (line, number) = line_and_number(p);
        let train = match number { Some(n) => format!("{line} ({n})"), None => line.to_string() };
        let left = format!("{}  {}", local.format("%H:%M"), train);
        let right_width = c.text_width(&destination, 29.0);
        let left_width = (716.0 - right_width - 24.0 - 42.0).max(80.0);
        let left_size = fit_text(&c, &left, 29.0, left_width);
        c.text(&left, 42, y, left_size, 20);
        c.text_right(&destination, 716, y, 29.0, 20);
        c.rect(42, y + 28, 674, 1, 150);
    }
    let age = Utc::now() - fetched;
    let status = if offline || age >= Duration::minutes(stale_after) { "Letzter Abruf" } else { "Datenstand" };
    c.text(&format!("{} {}", status, fetched.with_timezone(&tz).format("%H:%M")), 42, 952, 21.0, 85);
    c.text_right("Zeit und Position geschätzt", 716, 952, 21.0, 85);
    let attribution = "Daten: https://transitous.org/sources/ · © OpenStreetMap contributors";
    let attribution_size = fit_text(&c, attribution, 15.0, 674.0);
    c.text(attribution, 42, 995, attribution_size, 85);
    c.save(path)
}

fn draw(cfg: &Config, tz: Tz, passages: &[Passage], fetched: DateTime<Utc>, offline: bool) {
    let path = "/tmp/railwatch-screen.png";
    if let Err(e) = render(cfg, tz, passages, fetched, offline, path) {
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
            at: now + Duration::seconds(if i == 0 && args.iter().any(|arg| arg == "--now") { -30 } else { (4 + i as i64 * 16) * 60 }),
            segment_departure: now - Duration::minutes(4),
            line: if i == 0 && args.iter().any(|arg| arg == "--long") { "RE1 (4411)".into() } else { ["RE 1", "RS 3", "RE 18", "RE 1"][i].into() },
            train: String::new(),
            operator: if i == 0 && !args.iter().any(|arg| arg == "--nwb") { "DB Regio AG".into() } else { "NordWestBahn".into() },
            trip_id: String::new(),
            destination: (*to).into(),
            origin: "Oldenburg Hbf".into(),
            from: "Wüsting".into(),
            to: (*to).into(),
            quality: "Echtzeit-Schätzung".into(),
            distance: 173.0,
        }).collect();
        render(&cfg, chrono_tz::Europe::Berlin, &passages, now, false, "preview.png").expect("preview");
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
    if !probe {
        touch::enable();
        thread::sleep(time::Duration::from_secs(3));
        draw_message("Daten werden geladen", "Bitte einen Moment warten.");
    }
    let mut details = HashMap::new();
    let initial = transitous(&config, &mut details);
    if probe {
        match initial {
            Ok(passages) => {
                println!("{} candidate passages", passages.len());
                for p in passages.iter().take(10) {
                    println!("{} {} {} -> {} | trip: {} -> {} ({}, {:.0} m)", p.at.with_timezone(&tz), p.line, p.from, p.to, p.origin, p.destination, p.quality, p.distance);
                }
            }
            Err(error) => eprintln!("{}", error.message),
        }
        return;
    }
    let (mut snapshot, mut offline, mut failures, mut retry_delay) = match initial {
        Ok(passages) => (Some(save_snapshot(&config, passages, Utc::now())), false, 0u32, None),
        Err(error) => {
            eprintln!("{}", error.message);
            if matches!(error.status, Some(400..=499)) && error.status != Some(408) && error.status != Some(429) {
                draw_error(&error.message);
                return;
            }
            (load_snapshot(&config), true, 1, error.retry_after)
        }
    };
    loop {
        if let Some(ref current) = snapshot {
            draw(&config, tz, &current.passages, current.fetched_at, offline);
        } else {
            draw_error("Keine gespeicherten Daten.");
        }
        if !config.automatic_refresh {
            if offline || snapshot.as_ref().map(|s| Utc::now() - s.fetched_at >= Duration::minutes(10)).unwrap_or(true) {
                // Keep the stale/error screen visible without further network or redraws.
                // The touch listener or KUAL stop action can still terminate the process.
                loop { thread::sleep(time::Duration::from_secs(3600)); }
            }
            thread::sleep(time::Duration::from_secs(300));
            continue;
        }
        let next = snapshot.as_ref().and_then(|s| s.passages.iter().find(|p| still_visible(p.at, Utc::now())).map(|p| p.at));
        let delay = if failures == 0 {
            poll_interval(next, Utc::now())
        } else {
            let base = time::Duration::from_secs((60u64 << failures.saturating_sub(1).min(4)).min(900));
            let jitter = time::Duration::from_secs((Utc::now().timestamp_subsec_nanos() % 16) as u64);
            base.saturating_add(jitter).max(retry_delay.unwrap_or_default())
        };
        let started = time::Instant::now();
        while started.elapsed() < delay {
            let remaining = delay.saturating_sub(started.elapsed());
            let display_interval = if offline {
                remaining
            } else {
                let nearest = snapshot.as_ref().and_then(|s| s.passages.iter().find(|p| still_visible(p.at, Utc::now())).map(|p| p.at));
                match nearest {
                    Some(at) if at - Utc::now() <= Duration::minutes(15) => time::Duration::from_secs(60),
                    _ => time::Duration::from_secs(300),
                }
            };
            thread::sleep(remaining.min(display_interval));
            if started.elapsed() < delay {
                if let Some(ref current) = snapshot {
                    draw(&config, tz, &current.passages, current.fetched_at, offline);
                }
            }
        }
        match transitous(&config, &mut details) {
            Ok(passages) => {
                snapshot = Some(save_snapshot(&config, passages, Utc::now()));
                failures = 0;
                retry_delay = None;
                offline = false;
            }
            Err(error) => {
                eprintln!("{}", error.message);
                offline = true;
                failures = failures.saturating_add(1);
                retry_delay = error.retry_after;
                if matches!(error.status, Some(400..=499)) && error.status != Some(408) && error.status != Some(429) {
                    if let Some(ref current) = snapshot {
                        draw(&config, tz, &current.passages, current.fetched_at, true);
                    } else {
                        draw_error(&error.message);
                    }
                    break;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn config(lat: f64, lon: f64) -> Config {
        Config { version: 1, name: "Test".into(), latitude: lat, longitude: lon,
            timezone: "Europe/Berlin".into(), label: String::new(), automatic_refresh: false }
    }

    fn example_passage(line: &str, train: &str) -> Passage {
        let now = Utc::now();
        Passage {
            at: now, segment_departure: now, line: line.into(), train: train.into(),
            operator: String::new(), trip_id: String::new(), destination: String::new(),
            origin: String::new(), from: String::new(), to: String::new(),
            quality: String::new(), distance: 0.0,
        }
    }

    fn line(points: &[(i64, i64)]) -> String {
        let mut output = String::new();
        let (mut lat, mut lon) = (0, 0);
        for &(next_lat, next_lon) in points {
            for mut delta in [next_lat - lat, next_lon - lon] {
                delta = if delta < 0 { !(delta << 1) } else { delta << 1 };
                while delta >= 0x20 {
                    output.push(char::from_u32(((delta & 0x1f) | 0x20) as u32 + 63).unwrap());
                    delta >>= 5;
                }
                output.push(char::from_u32(delta as u32 + 63).unwrap());
            }
            lat = next_lat;
            lon = next_lon;
        }
        output
    }

    #[test]
    fn decodes_known_polyline() {
        let points = decode_polyline("_p~iF~ps|U_ulLnnqC_mqNvxq`@");
        assert_eq!(points, vec![(38.5, -120.2), (40.7, -120.95), (43.252, -126.453)]);
    }

    #[test]
    fn rejects_truncated_and_invalid_polylines() {
        assert!(decode_polyline("_p~iF~ps|").is_empty());
        assert!(decode_polyline("~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~").is_empty());
        assert!(decode_polyline("!!").is_empty());
    }

    #[test]
    fn projects_to_middle_of_segment() {
        let (distance, fraction) = project((53.0001, 8.005), (53.0, 8.0), (53.0, 8.01));
        assert!((distance - 11.1).abs() < 1.0);
        assert!((fraction - 0.5).abs() < 0.001);
    }

    #[test]
    fn rejects_bus_and_impossible_times() {
        let mut segment = json!({
            "mode": "BUS",
            "polyline": "_p~iF~ps|U_ulLnnqC_mqNvxq`@",
            "departure": "2026-12-19T23:00:00Z",
            "arrival": "2026-12-19T23:00:00Z",
            "scheduledDeparture": "2026-12-19T23:00:00Z",
            "scheduledArrival": "2026-12-19T23:00:00Z",
            "realTime": true
        });
        assert!(make_passage(&segment, &config(38.5, -120.2)).is_none());
        segment["mode"] = json!("SUBURBAN");
        assert!(make_passage(&segment, &config(38.5, -120.2)).is_none());
    }

    #[test]
    fn interpolates_and_falls_back_to_schedule() {
        let segment = json!({
            "mode": "SUBURBAN",
            "polyline": line(&[(5_300_000, 800_000), (5_300_000, 801_000)]),
            "departure": "2026-12-19T23:00:00Z",
            "arrival": "2026-12-19T23:00:00Z",
            "scheduledDeparture": "2026-12-19T23:00:00Z",
            "scheduledArrival": "2026-12-19T23:10:00Z",
            "realTime": true,
            "trips": [{"tripId":"test", "displayName":"RS3"}]
        });
        let passage = make_passage(&segment, &config(53.0, 8.005)).unwrap();
        assert_eq!(passage.quality, "Fahrplan-Schätzung");
        let expected = timestamp(Some(&json!("2026-12-19T23:05:00Z"))).unwrap();
        assert!((passage.at - expected).num_seconds().abs() <= 1);
        assert!(make_passage(&segment, &config(53.01, 8.005)).is_none());
    }

    #[test]
    fn parses_utc_timestamp() {
        let time = json!("2026-12-19T23:05:00Z");
        assert_eq!(timestamp(Some(&time)).unwrap().timestamp(), 1797721500);
    }

    #[test]
    fn adaptive_polling_boundaries() {
        let now = DateTime::from_timestamp(1_800_000_000, 0).unwrap();
        let interval = |minutes: i64| poll_interval(Some(now + Duration::minutes(minutes)), now).as_secs();
        assert_eq!(interval(5), 60);
        assert_eq!(interval(6), 120);
        assert_eq!(interval(15), 120);
        assert_eq!(interval(16), 300);
        assert_eq!(interval(60), 300);
        assert_eq!(interval(61), 900);
        assert_eq!(poll_interval(None, now).as_secs(), 900);
    }

    #[test]
    fn keeps_passage_visible_for_two_minutes() {
        let now = DateTime::from_timestamp(1_800_000_000, 0).unwrap();
        assert!(still_visible(now - Duration::seconds(30), now));
        assert!(still_visible(now - Duration::seconds(120), now));
        assert!(!still_visible(now - Duration::seconds(121), now));
    }

    #[test]
    fn operator_logos_require_an_identified_operator() {
        assert!(operator_logo("NordWestBahn").is_some());
        assert!(operator_logo("DB Regio AG").is_some());
        assert!(operator_logo("DB Fernverkehr AG").is_some());
        assert!(operator_logo("Unknown operator").is_none());
        assert!(operator_logo("").is_none());
        for name in ["DB Regio", "NordWestBahn"] {
            let (image, width, height) = operator_logo(name).unwrap();
            assert!(canvas::Canvas::new(758, 1024).logo(image, 0, 0, width, height).is_ok());
        }
    }

    #[test]
    fn retains_train_number_separately_from_line() {
        let from_display = example_passage("RE1 (4411)", "9999");
        assert_eq!(line_and_number(&from_display), ("RE1", Some("4411")));
        let from_details = example_passage("RS3", "083389");
        assert_eq!(line_and_number(&from_details), ("RS3", Some("083389")));
        let non_number = example_passage("ICE 3 (Ersatz)", "not a number");
        assert_eq!(line_and_number(&non_number), ("ICE 3 (Ersatz)", None));
    }

    #[test]
    fn fitted_train_label_stays_within_badge() {
        let c = canvas::Canvas::new(758, 1024);
        let label = "RE 1234567890";
        let size = fit_text(&c, label, 28.0, 109.0);
        assert!(c.text_width(label, size) <= 110.0);
    }
}
