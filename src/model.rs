use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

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
    pub(crate) contact_email: String,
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
    pub(crate) distance: f64,
}
