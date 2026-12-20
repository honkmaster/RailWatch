use chrono::{DateTime, Duration, Utc};
use std::time;

const PASSAGE_GRACE_SECONDS: i64 = 120;

pub(crate) fn poll_interval(next: Option<DateTime<Utc>>, now: DateTime<Utc>) -> time::Duration {
    let seconds = next.map(|at| (at - now).num_seconds().max(0));
    time::Duration::from_secs(match seconds {
        Some(s) if s <= 5 * 60 => 60,
        Some(s) if s <= 15 * 60 => 120,
        Some(s) if s <= 60 * 60 => 300,
        _ => 900,
    })
}

pub(crate) fn still_visible(at: DateTime<Utc>, now: DateTime<Utc>) -> bool {
    at >= now - Duration::seconds(PASSAGE_GRACE_SECONDS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adaptive_polling_boundaries() {
        let now = DateTime::from_timestamp(1_800_000_000, 0).unwrap();
        let interval =
            |minutes: i64| poll_interval(Some(now + Duration::minutes(minutes)), now).as_secs();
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
}
