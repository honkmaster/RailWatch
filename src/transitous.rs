use chrono::{DateTime, Duration, Utc};
use serde_json::Value;
use std::{collections::HashMap, io::Read, time};

use crate::geometry::{bearing, decode_polyline, meters, project};
use crate::model::{Config, DisplayMode, Passage};
use crate::schedule::still_visible;

const API: &str = "https://api.transitous.org/api/v6/map/trips";
fn user_agent(cfg: &Config) -> Result<String, String> {
    if !cfg.valid_contact_email() {
        return Err("Bitte contact_email in railwatch.json setzen.".into());
    }
    Ok(format!(
        "Railwatch/{} (Kindle; mailto:{})",
        env!("CARGO_PKG_VERSION"),
        cfg.contact_email.trim()
    ))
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
            let seconds = if raw > 10_000_000_000 {
                raw / 1000
            } else {
                raw
            };
            DateTime::from_timestamp(seconds, 0)
        }
        _ => None,
    }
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
    let mut local_bearing = None;
    let mut nearest_bearing_distance = f64::MAX;
    for pair in points.windows(2) {
        let length = meters(pair[0], pair[1]);
        let (distance, fraction) = project(target, pair[0], pair[1]);
        if distance < nearest {
            nearest = distance;
            along = total + length * fraction;
        }
        if distance < nearest_bearing_distance {
            if let Some(b) = bearing(pair[0], pair[1]) {
                nearest_bearing_distance = distance;
                local_bearing = Some(b);
            }
        }
        total += length;
    }
    if nearest > 500.0 || total < 1.0 {
        return None;
    }
    if nearest_bearing_distance > nearest + 50.0 {
        local_bearing = None;
    }
    let predicted_start = timestamp(segment.get("departure"));
    let predicted_end = timestamp(segment.get("arrival"));
    let scheduled_start = timestamp(segment.get("scheduledDeparture"));
    let scheduled_end = timestamp(segment.get("scheduledArrival"));
    let realtime = segment.get("realTime").and_then(Value::as_bool) == Some(true);
    let (start, end, quality) = match (predicted_start, predicted_end) {
        (Some(a), Some(b))
            if realtime && b > a && total / (b - a).num_seconds() as f64 <= 125.0 =>
        {
            (a, b, "Echtzeitprognose")
        }
        _ => match (scheduled_start, scheduled_end) {
            (Some(a), Some(b)) if b > a && total / (b - a).num_seconds() as f64 <= 125.0 => {
                (a, b, "Nach Fahrplan")
            }
            _ => return None,
        },
    };
    let at = start
        + Duration::milliseconds(
            ((end - start).num_milliseconds() as f64 * (along / total).clamp(0.0, 1.0)) as i64,
        );
    let delay_seconds = match (scheduled_start, scheduled_end) {
        (Some(a), Some(b))
            if quality == "Echtzeitprognose"
                && b > a
                && total / (b - a).num_seconds() as f64 <= 125.0 =>
        {
            let scheduled_at = a + Duration::milliseconds(
                ((b - a).num_milliseconds() as f64 * (along / total).clamp(0.0, 1.0)) as i64,
            );
            Some((at - scheduled_at).num_seconds())
        }
        _ => None,
    };
    let trips = segment.get("trips").and_then(Value::as_array);
    let trip = trips.and_then(|ts| ts.first());
    Some(Passage {
        at,
        segment_departure: start,
        line: trip
            .map(|t| value_string(t.get("displayName")))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| value_string(segment.get("displayName")).if_empty("Zug")),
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
        trip_id: trip
            .map(|t| value_string(t.get("tripId")))
            .unwrap_or_default(),
        destination: String::new(),
        origin: String::new(),
        from: value_string(field(segment, &["from", "name"])),
        to: value_string(field(segment, &["to", "name"])),
        quality: quality.into(),
        delay_seconds,
        local_bearing,
        distance: nearest,
    })
}

trait IfEmpty {
    fn if_empty(self, fallback: &str) -> String;
}

impl IfEmpty for String {
    fn if_empty(self, fallback: &str) -> String {
        if self.is_empty() {
            fallback.into()
        } else {
            self
        }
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

fn detail_limit(mode: DisplayMode) -> usize {
    match mode {
        DisplayMode::Portrait => 4,
        DisplayMode::Landscape => 7,
        DisplayMode::Large => 2,
    }
}

#[derive(Default)]
pub(crate) struct Transitous {
    details: HashMap<String, TripDetails>,
}

impl Transitous {
    pub(crate) fn fetch(
        &mut self,
        cfg: &Config,
        diagnostics: bool,
    ) -> Result<Vec<Passage>, FetchError> {
        fetch(cfg, &mut self.details, diagnostics)
    }
}

pub(crate) struct FetchError {
    pub(crate) message: String,
    pub(crate) retry_after: Option<time::Duration>,
    pub(crate) status: Option<u16>,
}

impl From<String> for FetchError {
    fn from(message: String) -> Self {
        Self {
            message,
            retry_after: None,
            status: None,
        }
    }
}

fn fetch_error(error: ureq::Error) -> FetchError {
    let retry_after = match &error {
        ureq::Error::Status(_, response) => response.header("Retry-After").and_then(|value| {
            value
                .parse::<u64>()
                .ok()
                .map(time::Duration::from_secs)
                .or_else(|| {
                    DateTime::parse_from_rfc2822(value).ok().map(|when| {
                        time::Duration::from_secs(
                            (when.with_timezone(&Utc) - Utc::now()).num_seconds().max(0) as u64,
                        )
                    })
                })
        }),
        _ => None,
    };
    let status = match &error {
        ureq::Error::Status(code, _) => Some(*code),
        _ => None,
    };
    FetchError {
        message: format!("Datenabruf fehlgeschlagen: {error}"),
        retry_after,
        status,
    }
}

fn fetch(
    cfg: &Config,
    details: &mut HashMap<String, TripDetails>,
    diagnostics: bool,
) -> Result<Vec<Passage>, FetchError> {
    let user_agent = user_agent(cfg)?;
    let now = Utc::now();
    let start = now - Duration::minutes(20);
    let end = now + Duration::minutes(120);
    let pad = 0.035;
    let min = format!("{:.5},{:.5}", cfg.latitude - pad, cfg.longitude + pad);
    let max = format!("{:.5},{:.5}", cfg.latitude + pad, cfg.longitude - pad);
    let body = ureq::get(API)
        .set("User-Agent", &user_agent)
        .query("min", &min)
        .query("max", &max)
        .query("zoom", "13")
        .query(
            "startTime",
            &start.to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        )
        .query(
            "endTime",
            &end.to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        )
        .query("precision", "5")
        .timeout(time::Duration::from_secs(20))
        .call()
        .map_err(fetch_error)?
        .into_reader();
    let mut buffer = Vec::new();
    body.take(10_000_001)
        .read_to_end(&mut buffer)
        .map_err(|e| format!("Antwort konnte nicht gelesen werden: {e}"))?;
    if buffer.len() > 10_000_000 {
        return Err(String::from("Transitous-Antwort zu gross.").into());
    }
    let data: Value = serde_json::from_slice(&buffer)
        .map_err(|e| format!("Ungültige Transitous-Antwort: {e}"))?;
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
    if diagnostics {
        eprintln!("{} segments returned", segments.len());
        for s in segments
            .iter()
            .filter(|s| value_string(s.get("mode")) == "SUBURBAN")
        {
            let p = make_passage(s, cfg);
            eprintln!(
                "{} -> {}: {}",
                value_string(field(s, &["from", "name"])),
                value_string(field(s, &["to", "name"])),
                p.map(|x| format!("{} {:.0}m", x.at, x.distance))
                    .unwrap_or_else(|| "not matched".into())
            );
        }
    }
    passages.sort_by_key(|p| p.at);
    passages.dedup_by(|a, b| {
        !a.trip_id.is_empty()
            && a.trip_id == b.trip_id
            && a.from == b.from
            && a.to == b.to
            && (a.at - b.at).num_minutes().abs() < 2
    });
    details.retain(|_, entry| now - entry.fetched < Duration::hours(6));
    for passage in passages.iter_mut().take(detail_limit(cfg.display_mode)) {
        if passage.trip_id.is_empty() {
            continue;
        }
        if let Some(entry) = details.get(&passage.trip_id) {
            passage.origin = entry.origin.clone();
            passage.destination = entry.destination.clone();
            passage.operator = entry.operator.clone();
            passage.train = entry.train.clone();
            continue;
        }
        let response = ureq::get("https://api.transitous.org/api/v6/trip")
            .set("User-Agent", &user_agent)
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
                    if let Some(leg) = detail
                        .get("legs")
                        .and_then(Value::as_array)
                        .and_then(|legs| legs.first())
                    {
                        passage.destination = value_string(leg.get("headsign"));
                        if passage.destination.is_empty() {
                            passage.destination = value_string(field(leg, &["to", "name"]));
                        }
                        passage.operator = value_string(leg.get("agencyName"));
                        passage.train = value_string(leg.get("tripShortName"));
                        passage.origin = value_string(field(leg, &["from", "name"]));
                        if details.len() >= 256 {
                            details.clear();
                        }
                        details.insert(
                            passage.trip_id.clone(),
                            TripDetails {
                                origin: passage.origin.clone(),
                                destination: passage.destination.clone(),
                                operator: passage.operator.clone(),
                                train: passage.train.clone(),
                                fetched: now,
                            },
                        );
                    }
                }
            }
        }
    }
    Ok(passages)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{config, line};
    use serde_json::json;

    #[test]
    fn trip_details_cover_visible_passages() {
        assert_eq!(detail_limit(DisplayMode::Portrait), 4);
        assert_eq!(detail_limit(DisplayMode::Landscape), 7);
        assert_eq!(detail_limit(DisplayMode::Large), 2);
    }

    #[test]
    fn user_agent_requires_safe_configured_contact() {
        let mut cfg = config(53.0, 8.0);
        assert!(user_agent(&cfg)
            .unwrap()
            .contains("mailto:test@example.org"));
        for invalid in ["", "invalid", "x@example.org\r\nInjected: yes", "a@b@c.org"] {
            cfg.contact_email = invalid.into();
            assert!(user_agent(&cfg).is_err());
        }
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
        assert_eq!(passage.quality, "Nach Fahrplan");
        assert!((passage.local_bearing.unwrap() - 90.0).abs() < 0.1);
        let mut reverse = segment.clone();
        reverse["polyline"] = json!(line(&[(5_300_000, 801_000), (5_300_000, 800_000)]));
        assert!(
            (make_passage(&reverse, &config(53.0, 8.005))
                .unwrap()
                .local_bearing
                .unwrap()
                - 270.0)
                .abs()
                < 0.1
        );
        let expected = timestamp(Some(&json!("2026-12-19T23:05:00Z"))).unwrap();
        assert!((passage.at - expected).num_seconds().abs() <= 1);
        assert!(make_passage(&segment, &config(53.01, 8.005)).is_none());
        let mut realtime_segment = segment.clone();
        realtime_segment["arrival"] = json!("2026-12-19T23:10:00Z");
        assert_eq!(
            make_passage(&realtime_segment, &config(53.0, 8.005))
                .unwrap()
                .quality,
            "Echtzeitprognose"
        );
        realtime_segment["departure"] = json!("2026-12-19T23:05:00Z");
        realtime_segment["arrival"] = json!("2026-12-19T23:15:00Z");
        assert_eq!(
            make_passage(&realtime_segment, &config(53.0, 8.005))
                .unwrap()
                .delay_seconds,
            Some(300)
        );
        realtime_segment["realTime"] = json!(false);
        assert_eq!(
            make_passage(&realtime_segment, &config(53.0, 8.005))
                .unwrap()
                .quality,
            "Nach Fahrplan"
        );
        assert_eq!(
            make_passage(&realtime_segment, &config(53.0, 8.005))
                .unwrap()
                .delay_seconds,
            None
        );
    }

    #[test]
    fn parses_utc_timestamp() {
        let time = json!("2026-12-19T23:05:00Z");
        assert_eq!(timestamp(Some(&time)).unwrap().timestamp(), 1797721500);
    }
}
