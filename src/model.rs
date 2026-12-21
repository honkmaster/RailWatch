use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum DisplayMode {
    #[default]
    Portrait,
    Landscape,
    Large,
}

#[derive(Deserialize)]
pub(crate) struct Config {
    pub(crate) version: u8,
    pub(crate) name: String,
    pub(crate) latitude: f64,
    pub(crate) longitude: f64,
    #[serde(default = "default_timezone")]
    pub(crate) timezone: String,
    #[serde(default)]
    pub(crate) label: String,
    #[serde(default)]
    pub(crate) automatic_refresh: bool,
    #[serde(default)]
    pub(crate) frontlight_off: bool,
    #[serde(default)]
    pub(crate) contact_email: String,
    #[serde(default, alias = "orientation")]
    pub(crate) display_mode: DisplayMode,
    /// Compass bearing, in degrees, of the right-hand side of the diagram.
    #[serde(default)]
    pub(crate) track_direction: Option<f64>,
}

impl Config {
    pub(crate) fn valid_contact_email(&self) -> bool {
        let email = self.contact_email.trim();
        let Some((local, domain)) = email.split_once('@') else {
            return false;
        };
        !local.is_empty()
            && domain.contains('.')
            && !domain.starts_with('.')
            && !domain.ends_with('.')
            && email
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._%+-@".contains(&b))
            && !domain.contains('@')
    }
}

fn default_timezone() -> String {
    "Europe/Berlin".into()
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Passage {
    pub(crate) at: DateTime<Utc>,
    pub(crate) segment_departure: DateTime<Utc>,
    pub(crate) line: String,
    pub(crate) train: String,
    pub(crate) operator: String,
    pub(crate) trip_id: String,
    pub(crate) destination: String,
    pub(crate) origin: String,
    pub(crate) from: String,
    pub(crate) to: String,
    pub(crate) quality: String,
    #[serde(default)]
    pub(crate) delay_seconds: Option<i64>,
    /// Travel bearing of the route segment nearest the configured location.
    #[serde(default)]
    pub(crate) local_bearing: Option<f64>,
    pub(crate) distance: f64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_mode_defaults_to_portrait_and_accepts_legacy_orientation() {
        let json = include_str!("../config.example.json");
        let without = json.replace(",\n  \"display_mode\": \"portrait\"", "");
        assert_eq!(
            serde_json::from_str::<Config>(&without)
                .unwrap()
                .display_mode,
            DisplayMode::Portrait
        );
        assert_eq!(
            serde_json::from_str::<Config>(&json.replace("\"portrait\"", "\"landscape\""))
                .unwrap()
                .display_mode,
            DisplayMode::Landscape
        );
        assert_eq!(
            serde_json::from_str::<Config>(&json.replace("\"portrait\"", "\"large\""))
                .unwrap()
                .display_mode,
            DisplayMode::Large
        );
        assert_eq!(
            serde_json::from_str::<Config>(
                &json
                    .replace("\"display_mode\"", "\"orientation\"")
                    .replace("\"portrait\"", "\"landscape\"")
            )
            .unwrap()
            .display_mode,
            DisplayMode::Landscape
        );
        assert!(
            serde_json::from_str::<Config>(&json.replace("\"portrait\"", "\"sideways\"")).is_err()
        );
    }

    #[test]
    fn old_cached_passages_have_no_local_bearing() {
        let passage = crate::test_support::example_passage("RE 1", "123");
        let mut value = serde_json::to_value(passage).unwrap();
        value.as_object_mut().unwrap().remove("local_bearing");
        let decoded: Passage = serde_json::from_value(value).unwrap();
        assert!(decoded.local_bearing.is_none());
    }
}
