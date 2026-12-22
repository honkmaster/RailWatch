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
    origin_station: String,
    origin_coordinates: Option<(f64, f64)>,
    destination: String,
    operator: String,
    train: String,
    fetched: DateTime<Utc>,
}

#[derive(Clone, PartialEq, Eq)]
struct ScheduledSegment {
    from: String,
    to: String,
    departure: DateTime<Utc>,
    arrival: DateTime<Utc>,
}

fn scheduled_segment(segment: &Value) -> Option<ScheduledSegment> {
    let from = value_string(field(segment, &["from", "name"]));
    let to = value_string(field(segment, &["to", "name"]));
    if from.is_empty() || to.is_empty() || from == to {
        return None;
    }
    let departure = timestamp(segment.get("scheduledDeparture"))?;
    let arrival = timestamp(segment.get("scheduledArrival"))?;
    if arrival <= departure {
        return None;
    }
    Some(ScheduledSegment {
        from,
        to,
        departure,
        arrival,
    })
}

// Only the observed IC 56/5xxxx convention is recognised; other pairs remain visible.
fn ic_codeshare_numbers(ic: &str, codeshare: &str) -> bool {
    let Some(number) = ic.strip_prefix("IC ") else {
        return false;
    };
    let Some(shared) = codeshare
        .strip_prefix("IC56 (")
        .and_then(|s| s.strip_suffix(')'))
    else {
        return false;
    };
    number.len() == 4
        && number.bytes().all(|b| b.is_ascii_digit())
        && shared == format!("5{number}")
}

fn possible_codeshare(
    ic: &Passage,
    shared: &Passage,
    segments: &HashMap<String, Vec<ScheduledSegment>>,
) -> bool {
    !ic.trip_id.is_empty()
        && !shared.trip_id.is_empty()
        && ic.trip_id != shared.trip_id
        && ic_codeshare_numbers(&ic.line, &shared.line)
        && ic.from == shared.from
        && ic.to == shared.to
        && segments
            .get(&ic.trip_id)
            .zip(segments.get(&shared.trip_id))
            .is_some_and(|(a, b)| {
                a.iter().any(|segment| {
                    segment.from == ic.from && segment.to == ic.to && b.contains(segment)
                })
            })
}

fn merge_codeshares(
    passages: &mut Vec<Passage>,
    segments: &HashMap<String, Vec<ScheduledSegment>>,
) {
    let mut remove = Vec::new();
    for (shared_index, shared) in passages.iter().enumerate() {
        if shared.operator != "DB Fernverkehr (Codesharing)" {
            continue;
        }
        let matches: Vec<_> = passages
            .iter()
            .enumerate()
            .filter(|(_, ic)| {
                ic.operator == "DB Fernverkehr AG" && possible_codeshare(ic, shared, segments)
            })
            .map(|(index, _)| index)
            .collect();
        if matches.len() == 1 {
            let ic_index = matches[0];
            // Never merge when more than one codeshare claims the same IC.
            let count = passages
                .iter()
                .filter(|candidate| {
                    candidate.operator == "DB Fernverkehr (Codesharing)"
                        && possible_codeshare(&passages[ic_index], candidate, segments)
                })
                .count();
            if count == 1 {
                remove.push(shared_index);
            }
        }
    }
    for index in remove.into_iter().rev() {
        passages.remove(index);
    }
}

fn generic_station_name(name: &str) -> bool {
    let normalized = name
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    matches!(
        normalized.as_str(),
        "hauptbahnhof" | "hbf" | "bahnhof" | "central station" | "central"
    )
}

// Match only German DHID station roots, not arbitrary IDs or nearby stops.
fn german_station_key(id: &str) -> Option<String> {
    let rest = id
        .rsplit_once("_de:")
        .map(|(_, rest)| rest)
        .or_else(|| id.strip_prefix("de:"))?;
    let mut parts = rest.split(':');
    let region = parts.next()?;
    let station = parts.next()?;
    if region.len() != 5
        || station.is_empty()
        || !region.bytes().all(|c| c.is_ascii_digit())
        || !station.bytes().all(|c| c.is_ascii_digit())
    {
        return None;
    }
    Some(format!("de:{region}:{station}"))
}

fn matching_station_name(results: &Value, station: &str) -> Option<String> {
    let mut match_name: Option<String> = None;
    for candidate in results.as_array()? {
        if candidate.get("type").and_then(Value::as_str) != Some("STOP")
            || german_station_key(
                candidate
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or_default(),
            )
            .as_deref()
                != Some(station)
        {
            continue;
        }
        let name = candidate
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim();
        if name.is_empty() || generic_station_name(name) {
            continue;
        }
        if let Some(ref previous) = match_name {
            if !previous.eq_ignore_ascii_case(name) {
                return None;
            }
        } else {
            match_name = Some(name.to_string());
        }
    }
    match_name
}

struct CachedStation {
    name: Option<String>,
    expires: time::Instant,
}

#[derive(Default)]
struct StationResolver {
    cache: HashMap<String, CachedStation>,
    blocked_until: Option<time::Instant>,
}

enum StationLookup {
    Found(Option<String>),
    Failed {
        retry_after: time::Duration,
        rate_limited: bool,
    },
}

impl StationResolver {
    fn resolve_with(
        &mut self,
        origin: &str,
        station_id: &str,
        coordinates: Option<(f64, f64)>,
        now: time::Instant,
        mut lookup: impl FnMut(&str, f64, f64) -> StationLookup,
    ) -> Option<String> {
        if !generic_station_name(origin) {
            return None;
        }
        let station = german_station_key(station_id)?;
        let (lat, lon) = coordinates.filter(|(lat, lon)| {
            lat.is_finite()
                && lon.is_finite()
                && (-90.0..=90.0).contains(lat)
                && (-180.0..=180.0).contains(lon)
        })?;
        if let Some(entry) = self.cache.get(&station) {
            if now < entry.expires {
                return entry.name.clone();
            }
        }
        if self.blocked_until.is_some_and(|until| now < until) {
            return None;
        }
        let (name, ttl) = match lookup(&station, lat, lon) {
            StationLookup::Found(name) => (name, time::Duration::from_secs(6 * 3600)),
            StationLookup::Failed {
                retry_after,
                rate_limited,
            } => {
                let retry_after = retry_after.max(time::Duration::from_secs(15 * 60));
                if rate_limited {
                    self.blocked_until = now.checked_add(retry_after);
                }
                (None, retry_after)
            }
        };
        if self.cache.len() >= 256 {
            self.cache.clear();
        }
        self.cache.insert(
            station,
            CachedStation {
                name: name.clone(),
                expires: now.checked_add(ttl).unwrap_or(now),
            },
        );
        name
    }
}

fn lookup_station(user_agent: &str, station: &str, lat: f64, lon: f64) -> StationLookup {
    let response = ureq::get("https://api.transitous.org/api/v1/reverse-geocode")
        .set("User-Agent", user_agent)
        .query("place", &format!("{lat},{lon}"))
        .query("type", "STOP")
        .query("numResults", "10")
        .timeout(time::Duration::from_secs(8))
        .call();
    match response {
        Ok(response) => {
            let mut body = Vec::new();
            if response
                .into_reader()
                .take(1_000_001)
                .read_to_end(&mut body)
                .is_err()
                || body.len() > 1_000_000
            {
                return StationLookup::Failed {
                    retry_after: time::Duration::ZERO,
                    rate_limited: false,
                };
            }
            match serde_json::from_slice::<Value>(&body) {
                Ok(results) if results.is_array() => {
                    StationLookup::Found(matching_station_name(&results, station))
                }
                _ => StationLookup::Failed {
                    retry_after: time::Duration::ZERO,
                    rate_limited: false,
                },
            }
        }
        Err(error) => {
            let error = fetch_error(error);
            eprintln!("Haltestellenauflösung fehlgeschlagen: {}", error.message);
            StationLookup::Failed {
                retry_after: error.retry_after.unwrap_or_default(),
                rate_limited: matches!(error.status, Some(429 | 503)),
            }
        }
    }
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
    stations: StationResolver,
}

impl Transitous {
    pub(crate) fn fetch(
        &mut self,
        cfg: &Config,
        diagnostics: bool,
    ) -> Result<Vec<Passage>, FetchError> {
        if let Some(until) = self.stations.blocked_until {
            let remaining = until.saturating_duration_since(time::Instant::now());
            if !remaining.is_zero() {
                return Err(FetchError {
                    message: "Transitous-Anfragen pausiert (Retry-After).".into(),
                    retry_after: Some(remaining),
                    status: Some(429),
                });
            }
            self.stations.blocked_until = None;
        }
        fetch(cfg, &mut self.details, &mut self.stations, diagnostics)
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
    stations: &mut StationResolver,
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
    let mut scheduled: HashMap<String, Vec<ScheduledSegment>> = HashMap::new();
    for segment in segments {
        if let Some(signature) = scheduled_segment(segment) {
            if let Some(trips) = segment.get("trips").and_then(Value::as_array) {
                for trip in trips {
                    let id = value_string(trip.get("tripId"));
                    if !id.is_empty() {
                        let entries = scheduled.entry(id).or_default();
                        if !entries.contains(&signature) {
                            entries.push(signature.clone());
                        }
                    }
                }
            }
        }
    }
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
    let visible_limit = detail_limit(cfg.display_mode);
    // Fetch extra details only for plausible partners of the initially visible
    // passages; this also handles a partner just beyond the visible limit.
    let mut detail_indices: Vec<usize> = (0..passages.len().min(visible_limit)).collect();
    for i in 0..passages.len().min(visible_limit) {
        for j in 0..passages.len() {
            if (possible_codeshare(&passages[i], &passages[j], &scheduled)
                || possible_codeshare(&passages[j], &passages[i], &scheduled))
                && !detail_indices.contains(&j)
            {
                detail_indices.push(j);
            }
        }
    }
    for index in detail_indices {
        let passage = &mut passages[index];
        if passage.trip_id.is_empty() {
            continue;
        }
        let entry = if let Some(entry) = details.get(&passage.trip_id) {
            entry.clone()
        } else {
            // A station lookup may have received a server-wide backoff.
            if stations
                .blocked_until
                .is_some_and(|until| time::Instant::now() < until)
            {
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
            let Ok(body) = response.into_string() else {
                continue;
            };
            let Ok(detail) = serde_json::from_str::<Value>(&body) else {
                continue;
            };
            let Some(leg) = detail
                .get("legs")
                .and_then(Value::as_array)
                .and_then(|legs| legs.first())
            else {
                continue;
            };
            let mut destination = value_string(leg.get("headsign"));
            if destination.is_empty() {
                destination = value_string(field(leg, &["to", "name"]));
            }
            let origin_station = field(leg, &["from", "parentId"])
                .and_then(Value::as_str)
                .filter(|value| !value.is_empty())
                .or_else(|| field(leg, &["from", "stopId"]).and_then(Value::as_str))
                .unwrap_or_default()
                .to_string();
            let origin_coordinates = field(leg, &["from", "lat"])
                .and_then(Value::as_f64)
                .zip(field(leg, &["from", "lon"]).and_then(Value::as_f64));
            let entry = TripDetails {
                origin: value_string(field(leg, &["from", "name"])),
                origin_station,
                origin_coordinates,
                destination,
                operator: value_string(leg.get("agencyName")),
                train: value_string(leg.get("tripShortName")),
                fetched: now,
            };
            if details.len() >= 256 {
                details.clear();
            }
            details.insert(passage.trip_id.clone(), entry.clone());
            entry
        };
        passage.origin = stations
            .resolve_with(
                &entry.origin,
                &entry.origin_station,
                entry.origin_coordinates,
                time::Instant::now(),
                |station, lat, lon| lookup_station(&user_agent, station, lat, lon),
            )
            .unwrap_or(entry.origin);
        passage.destination = entry.destination;
        passage.operator = entry.operator;
        passage.train = entry.train;
    }
    merge_codeshares(&mut passages, &scheduled);
    Ok(passages)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{config, line};
    use serde_json::json;

    fn codeshare_fixture() -> (Vec<Passage>, HashMap<String, Vec<ScheduledSegment>>) {
        let mut ic = crate::test_support::example_passage("IC 2431", "IC 2431");
        ic.trip_id = "ic".into();
        ic.operator = "DB Fernverkehr AG".into();
        ic.from = "A".into();
        ic.to = "B".into();
        ic.destination = "Hannover".into();
        ic.quality = "Echtzeitprognose".into();
        let mut shared = crate::test_support::example_passage("IC56 (52431)", "052431");
        shared.trip_id = "shared".into();
        shared.operator = "DB Fernverkehr (Codesharing)".into();
        shared.from = "A".into();
        shared.to = "B".into();
        shared.destination = "Bremen".into();
        shared.at += Duration::minutes(5);
        let segment = ScheduledSegment {
            from: "A".into(),
            to: "B".into(),
            departure: ic.at,
            arrival: ic.at + Duration::minutes(10),
        };
        let signatures = HashMap::from([
            ("ic".into(), vec![segment.clone()]),
            ("shared".into(), vec![segment]),
        ]);
        (vec![shared, ic], signatures)
    }

    #[test]
    fn merges_verified_codeshare_and_keeps_real_time_ic() {
        let (mut passages, signatures) = codeshare_fixture();
        merge_codeshares(&mut passages, &signatures);
        assert_eq!(passages.len(), 1);
        assert_eq!(passages[0].line, "IC 2431");
        assert_eq!(passages[0].destination, "Hannover");
        assert_eq!(passages[0].quality, "Echtzeitprognose");
    }

    #[test]
    fn does_not_merge_without_evidence() {
        let (passages, signatures) = codeshare_fixture();
        assert!(possible_codeshare(&passages[1], &passages[0], &signatures));
        let mut different_time = signatures.clone();
        different_time.get_mut("shared").unwrap()[0].arrival += Duration::minutes(1);
        assert!(!possible_codeshare(
            &passages[1],
            &passages[0],
            &different_time
        ));
        let mut different_direction = codeshare_fixture().0;
        different_direction[0].from = "B".into();
        different_direction[0].to = "A".into();
        assert!(!possible_codeshare(
            &different_direction[1],
            &different_direction[0],
            &signatures
        ));
        let mut no_operator = codeshare_fixture().0;
        no_operator[0].operator.clear();
        merge_codeshares(&mut no_operator, &signatures);
        assert_eq!(no_operator.len(), 2);
        assert!(!ic_codeshare_numbers("IC 2431", "IC56 (52432)"));
        assert!(!ic_codeshare_numbers("ICE 2431", "IC56 (52431)"));
    }

    #[test]
    fn ambiguous_partners_remain_visible() {
        let (mut passages, mut signatures) = codeshare_fixture();
        let mut duplicate = crate::test_support::example_passage("IC56 (52431)", "052431");
        duplicate.trip_id = "other".into();
        duplicate.operator = "DB Fernverkehr (Codesharing)".into();
        duplicate.from = "A".into();
        duplicate.to = "B".into();
        signatures.insert("other".into(), signatures["shared"].clone());
        passages.push(duplicate);
        merge_codeshares(&mut passages, &signatures);
        assert_eq!(passages.len(), 3);
    }

    #[test]
    fn generic_names_are_exact_and_case_insensitive() {
        for name in [
            "Hauptbahnhof",
            "  HAUPTBAHNHOF  ",
            "Hbf",
            "Bahnhof",
            "Central Station",
            "Central",
        ] {
            assert!(generic_station_name(name), "{name}");
        }
        for name in [
            "Hannover Hauptbahnhof",
            "Stuttgart Hbf",
            "Bremen",
            "",
            "Hauptbahnhof Süd",
        ] {
            assert!(!generic_station_name(name), "{name}");
        }
    }

    #[test]
    fn matching_station_requires_same_german_station_id_and_unambiguous_name() {
        let station = german_station_key("de-DELFI_de:08111:6115").unwrap();
        assert_eq!(station, "de:08111:6115");
        let results = json!([
            {"type": "PLACE", "id": "de:08111:6115", "name": "Wrong place"},
            {"type": "STOP", "id": "de-DELFI_de:08111:61150", "name": "Wrong station"},
            {"type": "STOP", "id": "at-Railway_de:08111:6115:1:1", "name": "Stuttgart Hauptbahnhof"}
        ]);
        assert_eq!(
            matching_station_name(&results, &station).as_deref(),
            Some("Stuttgart Hauptbahnhof")
        );
        let ambiguous = json!([
            {"type": "STOP", "id": "de:08111:6115:1", "name": "Stuttgart Hbf"},
            {"type": "STOP", "id": "de:08111:6115:2", "name": "Other name"}
        ]);
        assert_eq!(matching_station_name(&ambiguous, &station), None);
        assert_eq!(german_station_key("de:abc:6115"), None);
        assert_eq!(german_station_key("other:08111:6115"), None);
    }

    #[test]
    fn station_lookup_is_cached_and_respects_backoff() {
        let mut resolver = StationResolver::default();
        let now = time::Instant::now();
        let mut calls = 0;
        let mut lookup = |_: &str, _: f64, _: f64| {
            calls += 1;
            StationLookup::Found(Some("Stuttgart Hauptbahnhof".into()))
        };
        let args = (
            "Hauptbahnhof",
            "de-DELFI_de:08111:6115",
            Some((48.785, 9.183)),
        );
        assert_eq!(
            resolver
                .resolve_with(args.0, args.1, args.2, now, &mut lookup)
                .as_deref(),
            Some("Stuttgart Hauptbahnhof")
        );
        assert_eq!(
            resolver
                .resolve_with(args.0, args.1, args.2, now, &mut lookup)
                .as_deref(),
            Some("Stuttgart Hauptbahnhof")
        );
        assert_eq!(calls, 1);
        assert_eq!(
            resolver.resolve_with(
                "Hannover Hauptbahnhof",
                args.1,
                args.2,
                now,
                |_, _, _| panic!("descriptive names must not trigger lookups")
            ),
            None
        );

        let mut limited = StationResolver::default();
        assert_eq!(
            limited.resolve_with(args.0, args.1, args.2, now, |_, _, _| {
                StationLookup::Failed {
                    retry_after: time::Duration::from_secs(3600),
                    rate_limited: true,
                }
            }),
            None
        );
        assert!(limited.blocked_until.unwrap() >= now + time::Duration::from_secs(3600));
        assert_eq!(
            limited.resolve_with(args.0, "de:08111:9999", args.2, now, |_, _, _| panic!(
                "rate-limited lookup"
            )),
            None
        );
    }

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
