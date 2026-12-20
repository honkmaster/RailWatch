use chrono::{DateTime, Duration, Utc};
use chrono_tz::Tz;
use std::process::Command;

use crate::branding::{self, Brand};
use crate::canvas;
use crate::model::{Config, Passage};
use crate::power;
use crate::schedule::still_visible;

const FBINK: &str = "/mnt/us/libkh/bin/fbink";

pub(crate) fn draw_message(title: &str, detail: &str) {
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

pub(crate) fn draw_error(message: &str, retrying: bool) {
    eprintln!("{message}");
    draw_message(
        "Daten nicht verfügbar",
        if retrying {
            "Erneuter Versuch folgt automatisch."
        } else {
            "Verbindung prüfen und in KUAL neu laden."
        },
    );
}

fn short(text: &str, max: usize) -> String {
    let text = text.replace("(Oldb)", "").replace(" Hauptbahnhof", " Hbf");
    if text.chars().count() > max {
        format!("{}…", text.chars().take(max - 1).collect::<String>())
    } else {
        text
    }
}

fn line_and_number(p: &Passage) -> (&str, Option<&str>) {
    let display = p.line.trim();
    if let Some((line, suffix)) = display.rsplit_once(" (") {
        if let Some(number) = suffix.strip_suffix(')') {
            if !line.is_empty() && !number.is_empty() && number.chars().all(|c| c.is_ascii_digit())
            {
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
    if width <= max_width || width == 0.0 {
        preferred
    } else {
        preferred * max_width / width
    }
}

fn quality_label(quality: &str) -> &str {
    match quality {
        "Echtzeit-Schätzung" => "Echtzeitprognose",
        "Fahrplan-Schätzung" => "Nach Fahrplan",
        other => other,
    }
}

fn delay_label(seconds: Option<i64>) -> Option<String> {
    let minutes = (seconds? + 30) / 60;
    (minutes > 0).then(|| format!("+{minutes} Min."))
}

pub(crate) fn render(
    cfg: &Config,
    tz: Tz,
    passages: &[Passage],
    fetched: DateTime<Utc>,
    offline: bool,
    path: &str,
) -> Result<(), String> {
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
    c.text("NÄCHSTE VORBEIFAHRT", 42, 178, 27.0, 35);
    let display_now = Utc::now();
    let upcoming: Vec<_> = passages
        .iter()
        .filter(|p| still_visible(p.at, display_now))
        .collect();
    let stale_after = if cfg.automatic_refresh { 20 } else { 10 };
    let stale = offline || Utc::now() - fetched >= Duration::minutes(stale_after);
    let mut displayed_brand = None;
    if stale {
        c.bold(
            if offline {
                "Keine Verbindung"
            } else {
                "Daten veraltet"
            },
            42,
            250,
            48.0,
            20,
        );
        c.text(
            if cfg.automatic_refresh {
                "Erneuter Versuch folgt automatisch."
            } else {
                "Bitte in KUAL neu laden."
            },
            42,
            300,
            27.0,
            80,
        );
    } else if let Some(next) = upcoming.first() {
        if let Some(brand) = branding::select(&next.line, &next.operator) {
            let logo = brand.logo();
            if let Err(error) = c.logo(
                logo.bytes,
                716 - logo.width as i32,
                145,
                logo.width,
                logo.height,
            ) {
                eprintln!("Logo could not be rendered: {error}");
            } else {
                displayed_brand = Some(brand);
            }
        }
        let mins = ((next.at - display_now).num_seconds().max(0) + 59) / 60;
        if next.at <= display_now {
            let label = "Vorbeifahrt erwartet";
            let size = fit_text(&c, label, 66.0, 674.0);
            c.bold(label, 42, 275, size, 10);
        } else {
            c.text("In", 42, 275, 40.0, 10);
            c.bold(&format!("{mins} Min."), 96, 275, 86.0, 10);
        }
        c.rect(42, 298, 155, 80, 28);
        let (line, _) = line_and_number(next);
        let size = fit_text(&c, line, 44.0, 139.0);
        let line_x = 119 - (c.text_width(line, size) / 2.0) as i32;
        c.bold(line, line_x, 355, size, 250);
        let direction = if next.destination.is_empty() {
            &next.to
        } else {
            &next.destination
        };
        let prefix = if next.destination.is_empty() {
            "Nächster Halt: "
        } else {
            "Richtung "
        };
        let direction = format!("{}{}", prefix, short(direction, 22));
        let direction_size = fit_text(&c, &direction, 42.0, 505.0);
        c.text(&direction, 211, 332, direction_size, 20);
        let quality = if next.at <= display_now {
            format!(
                "Erwartet {} · {}",
                next.at.with_timezone(&tz).format("%H:%M"),
                quality_label(&next.quality)
            )
        } else {
            quality_label(&next.quality).to_string()
        };
        let detail = match delay_label(next.delay_seconds) {
            Some(delay) => format!("{quality} · {delay}"),
            None => quality,
        };
        let detail_size = fit_text(&c, &detail, 24.0, 505.0);
        c.text(&detail, 211, 367, detail_size, 85);
        let location = short(&cfg.name, 18);
        let location_x = 378 - (c.text_width(&location, 22.0) / 2.0) as i32;
        c.text(&location, location_x, 438, 22.0, 35);
        c.rect(66, 467, 628, 3, 35);
        c.circle(66, 468, 7, 35);
        c.circle(694, 468, 7, 35);
        for i in 0..6 {
            c.rect(377, 446 + i * 7, 3, 4, 35);
        }
        let now = Utc::now();
        if now >= next.segment_departure && now <= next.at {
            let total = (next.at - next.segment_departure).num_seconds().max(1) as f64;
            let elapsed = (now - next.segment_departure).num_seconds().max(0) as f64;
            let badge_x = (66.0 + (elapsed / total).clamp(0.0, 1.0) * 295.0) as i32;
            c.rect(badge_x - 45, 446, 90, 44, 28);
            let marker = format!("{line} →");
            let marker_size = fit_text(&c, &marker, 21.0, 78.0);
            let label_x = badge_x - (c.text_width(&marker, marker_size) / 2.0) as i32;
            c.bold(&marker, label_x, 475, marker_size, 250);
        }
        let origin = if next.origin.is_empty() {
            &next.from
        } else {
            &next.origin
        };
        let destination = if next.destination.is_empty() {
            &next.to
        } else {
            &next.destination
        };
        c.text(&short(origin, 22), 66, 518, 23.0, 50);
        c.text_right(&short(destination, 22), 694, 518, 23.0, 50);
    } else {
        c.text("Keine Vorbeifahrt", 42, 260, 46.0, 20);
        c.text("im Abfragezeitraum gefunden.", 42, 305, 27.0, 80);
    }
    c.rect(42, 578, 674, 2, 60);
    c.text(
        if stale {
            "LETZTE DATEN (VERALTET)"
        } else {
            "WEITERE VORBEIFAHRTEN"
        },
        42,
        628,
        27.0,
        35,
    );
    for (i, p) in upcoming.iter().skip(1).take(3).enumerate() {
        let local = p.at.with_timezone(&tz);
        let y = 692 + i as i32 * 88;
        let destination = if p.destination.is_empty() {
            format!("via {}", p.to)
        } else {
            p.destination.clone()
        };
        let destination = format!("→ {}", short(&destination, 20));
        let (train, _) = line_and_number(p);
        let delay = delay_label(p.delay_seconds)
            .map(|value| format!("  {value}"))
            .unwrap_or_default();
        let left = format!("{train}{delay}");
        let destination_size = fit_text(&c, &destination, 35.0, 330.0);
        let right_width = c.text_width(&destination, destination_size);
        let train_x = 154;
        let left_width = (716.0 - right_width - 24.0 - train_x as f32).max(40.0);
        let left_size = fit_text(&c, &left, 35.0, left_width);
        c.text(&local.format("%H:%M").to_string(), 42, y, 35.0, 20);
        c.bold(train, train_x, y, left_size, 20);
        let delay_x = train_x + c.text_width(train, left_size).ceil() as i32;
        c.text(&delay, delay_x, y, left_size, 55);
        c.text_right(&destination, 716, y, destination_size, 20);
        c.rect(42, y + 28, 674, 1, 150);
    }
    let age = Utc::now() - fetched;
    let status = if offline || age >= Duration::minutes(stale_after) {
        "Letzter Abruf"
    } else {
        "Datenstand"
    };
    c.text(
        &format!("{} {}", status, fetched.with_timezone(&tz).format("%H:%M")),
        42,
        969,
        24.0,
        85,
    );
    let power = power::read();
    {
        let connected = power.connected;
        let percentage = power.percentage;
        let label = percentage.map(|p| format!("{p}%")).unwrap_or_default();
        let label_x = 716 - c.text_width(&label, 24.0).ceil() as i32;
        if percentage.is_some() {
            c.text(&label, label_x, 969, 24.0, 85);
        }
        let icon_right = if percentage.is_some() {
            label_x - 9
        } else {
            716
        };
        match connected {
            Some(true) => {
                let x = icon_right - 30;
                // Side-facing plug: two pins, a rounded body, and a short cord.
                c.line(x + 1, 955, x + 7, 955, 1, 85);
                c.line(x + 1, 963, x + 7, 963, 1, 85);
                c.line(x + 8, 951, x + 8, 967, 1, 85);
                c.line(x + 8, 951, x + 16, 951, 1, 85);
                c.line(x + 16, 951, x + 21, 954, 1, 85);
                c.line(x + 21, 954, x + 23, 959, 1, 85);
                c.line(x + 23, 959, x + 21, 964, 1, 85);
                c.line(x + 21, 964, x + 16, 967, 1, 85);
                c.line(x + 16, 967, x + 8, 967, 1, 85);
                c.line(x + 23, 959, x + 29, 959, 1, 85);
            }
            Some(false) if percentage.is_some() => {
                let x = icon_right - 30;
                // Rounded horizontal battery, with a small inset charge bar.
                c.line(x + 3, 951, x + 23, 951, 1, 85);
                c.line(x + 3, 967, x + 23, 967, 1, 85);
                c.line(x + 1, 953, x + 1, 965, 1, 85);
                c.line(x + 25, 953, x + 25, 965, 1, 85);
                c.line(x + 2, 952, x + 3, 951, 1, 85);
                c.line(x + 23, 951, x + 24, 952, 1, 85);
                c.line(x + 2, 966, x + 3, 967, 1, 85);
                c.line(x + 23, 967, x + 24, 966, 1, 85);
                c.line(x + 28, 956, x + 28, 962, 1, 85);
                let fill = i32::from(percentage.unwrap()) * 18 / 100;
                if fill > 0 {
                    c.rect(x + 4, 955, fill, 9, 85);
                }
            }
            _ => {}
        }
    }
    let attribution = if displayed_brand == Some(Brand::Ice) {
        "Daten: https://transitous.org/sources/ · © OpenStreetMap contributors · ICE: CellarDoor85, CC BY-SA 3.0 DE"
    } else {
        "Daten: https://transitous.org/sources/ · © OpenStreetMap contributors"
    };
    let attribution_size = fit_text(&c, attribution, 17.0, 674.0);
    c.text(attribution, 42, 1005, attribution_size, 85);
    c.save(path)
}

pub(crate) fn draw(
    cfg: &Config,
    tz: Tz,
    passages: &[Passage],
    fetched: DateTime<Utc>,
    offline: bool,
) {
    let path = "/tmp/railwatch-screen.png";
    if let Err(e) = render(cfg, tz, passages, fetched, offline, path) {
        eprintln!("Bildfehler: {e}");
        draw_message("Bildfehler", "Bitte in KUAL neu starten.");
        return;
    }
    let _ = Command::new(FBINK).args(["-q", "-c", "-i", path]).status();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::example_passage;

    #[test]
    fn cached_quality_labels_use_current_wording() {
        assert_eq!(quality_label("Echtzeit-Schätzung"), "Echtzeitprognose");
        assert_eq!(quality_label("Fahrplan-Schätzung"), "Nach Fahrplan");
        assert_eq!(quality_label("Echtzeitprognose"), "Echtzeitprognose");
    }

    #[test]
    fn delay_is_only_shown_for_positive_rounded_minutes() {
        assert_eq!(delay_label(None), None);
        assert_eq!(delay_label(Some(-300)), None);
        assert_eq!(delay_label(Some(29)), None);
        assert_eq!(delay_label(Some(300)), Some("+5 Min.".to_string()));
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
        let label = "RE 1234567890 →";
        let size = fit_text(&c, label, 28.0, 109.0);
        assert!(c.text_width(label, size) <= 110.0);
    }
}
