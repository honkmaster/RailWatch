//! Read-only power information for supported Kindles.

const CAPACITY: &str = "/sys/devices/system/wario_battery/wario_battery0/battery_capacity";
const KINDLE4_CAPACITY: &str = "/sys/devices/system/yoshi_battery/yoshi_battery0/battery_capacity";
// On the PW2, charger/online can remain 1 with no cable attached; present
// tracks the external charger, including when the battery reports Full.
const PRESENT: &str = "/sys/class/power_supply/max77696-charger/present";
const STATUS: &str = "/sys/class/power_supply/max77696-battery/status";
const CHARGING: &str = "/sys/devices/system/wario_charger/wario_charger0/charging";

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Power {
    pub connected: Option<bool>,
    pub percentage: Option<u8>,
}

fn read_with(mut read: impl FnMut(&str) -> Option<String>) -> Power {
    let percentage = [CAPACITY, KINDLE4_CAPACITY].iter().find_map(|path| {
        read(path)
            .and_then(|value| value.trim().parse::<u8>().ok())
            .filter(|value| *value <= 100)
    });
    let connected = read(PRESENT)
        .and_then(|value| match value.trim() {
            "1" => Some(true),
            "0" => Some(false),
            _ => None,
        })
        .or_else(|| {
            read(STATUS).and_then(|value| match value.trim() {
                "Charging" => Some(true),
                "Discharging" => Some(false),
                _ => None,
            })
        })
        // A charging battery implies external power, but "not charging" does
        // not imply the cable is disconnected (e.g. when the battery is full).
        .or_else(|| match read(CHARGING).as_deref().map(str::trim) {
            Some("1") => Some(true),
            _ => None,
        });
    Power {
        connected,
        percentage,
    }
}

pub(crate) fn read() -> Power {
    let mut power = read_with(|path| std::fs::read_to_string(path).ok());
    if power.percentage.is_none() {
        power.percentage = std::process::Command::new("gasgauge-info")
            .arg("-c")
            .output()
            .ok()
            .filter(|output| output.status.success())
            .and_then(|output| String::from_utf8(output.stdout).ok())
            .and_then(|output| parse_gasgauge(&output));
    }
    power
}

fn parse_gasgauge(output: &str) -> Option<u8> {
    let value = output.trim();
    let value = value.strip_suffix('%').unwrap_or(value).trim();
    value.parse::<u8>().ok().filter(|value| *value <= 100)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(values: &[(&str, &str)]) -> Power {
        read_with(|path| {
            values
                .iter()
                .find(|(key, _)| *key == path)
                .map(|(_, value)| value.to_string())
        })
    }

    #[test]
    fn reads_present_and_valid_capacity() {
        assert_eq!(
            sample(&[
                (PRESENT, "0\n"),
                ("/sys/class/power_supply/max77696-charger/online", "1"),
                (CAPACITY, "99\n"),
                (STATUS, "Discharging"),
                (CHARGING, "0")
            ]),
            Power {
                connected: Some(false),
                percentage: Some(99)
            }
        );
        assert_eq!(
            sample(&[
                (PRESENT, "1\n"),
                (CAPACITY, "99\n"),
                (STATUS, "Full"),
                (CHARGING, "1")
            ]),
            Power {
                connected: Some(true),
                percentage: Some(99)
            }
        );
    }

    #[test]
    fn handles_incomplete_or_invalid_readings() {
        assert_eq!(sample(&[(CAPACITY, "101")]).percentage, None);
        assert_eq!(sample(&[(CAPACITY, "-1")]).percentage, None);
        assert_eq!(sample(&[(STATUS, "Full"), (CHARGING, "0")]).connected, None);
        assert_eq!(sample(&[(STATUS, "Not charging")]).connected, None);
        assert_eq!(sample(&[(CHARGING, "1")]).connected, Some(true));
        assert_eq!(sample(&[(STATUS, "Discharging")]).connected, Some(false));
        assert_eq!(
            sample(&[]),
            Power {
                connected: None,
                percentage: None
            }
        );
    }

    #[test]
    fn reads_kindle4_capacity_without_guessing_charger_state() {
        assert_eq!(
            sample(&[(KINDLE4_CAPACITY, "73\n")]),
            Power {
                connected: None,
                percentage: Some(73),
            }
        );
        assert_eq!(
            sample(&[(CAPACITY, "invalid"), (KINDLE4_CAPACITY, "42")]).percentage,
            Some(42)
        );
        assert_eq!(
            sample(&[(CAPACITY, "80"), (KINDLE4_CAPACITY, "42")]).percentage,
            Some(80)
        );
        assert_eq!(sample(&[(KINDLE4_CAPACITY, "101")]).percentage, None);
    }

    #[test]
    fn parses_gasgauge_percentage_strictly() {
        assert_eq!(parse_gasgauge("73%\n"), Some(73));
        assert_eq!(parse_gasgauge("  42  "), Some(42));
        assert_eq!(parse_gasgauge("101%"), None);
        assert_eq!(parse_gasgauge("-1%"), None);
        assert_eq!(parse_gasgauge("error 42%"), None);
    }
}
