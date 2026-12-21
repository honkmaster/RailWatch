use chrono::Utc;

use crate::model::{Config, Passage};

pub(crate) fn config(lat: f64, lon: f64) -> Config {
    Config {
        display_mode: crate::model::DisplayMode::Portrait,
        track_direction: None,
        version: 1,
        name: "Test".into(),
        latitude: lat,
        longitude: lon,
        timezone: "Europe/Berlin".into(),
        label: String::new(),
        automatic_refresh: false,
        frontlight_off: false,
        contact_email: "test@example.org".into(),
    }
}

pub(crate) fn example_passage(line: &str, train: &str) -> Passage {
    let now = Utc::now();
    Passage {
        at: now,
        segment_departure: now,
        line: line.into(),
        train: train.into(),
        operator: String::new(),
        trip_id: String::new(),
        destination: String::new(),
        origin: String::new(),
        from: String::new(),
        to: String::new(),
        quality: String::new(),
        delay_seconds: None,
        local_bearing: None,
        distance: 0.0,
    }
}

pub(crate) fn line(points: &[(i64, i64)]) -> String {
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
