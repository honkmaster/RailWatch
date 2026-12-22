use chrono::{DateTime, Duration, Utc};
use chrono_tz::Tz;
use std::process::Command;

use crate::branding::{self, Brand};
use crate::canvas;
use crate::model::{Config, DisplayMode, Passage};
use crate::power;
use crate::schedule::still_visible;

const FBINK: &str = "/mnt/us/libkh/bin/fbink";
const SCREEN_PATH: &str = "/tmp/railwatch-screen.png";
const LARGE_SHARED_ROUTE_SPACING: i32 = 310;

fn fbink_args(path: &str, flash: bool, kindle4: bool) -> Vec<&str> {
    let mut args = vec!["-q"];
    if flash {
        args.push("-f");
    }
    args.push("-c");
    if kindle4 {
        // Keep the original aspect ratio and fit the entire dashboard on the
        // 600x800 screen. FBInk scales the image, including error screens.
        args.extend(["-g", "w=-2,h=-2,halign=CENTER"]);
    }
    args.extend(["-i", path]);
    args
}

fn display_image(path: &str, flash: bool) -> std::io::Result<std::process::ExitStatus> {
    let kindle4 = std::env::var_os("RAILWATCH_KINDLE4").is_some();
    Command::new(FBINK)
        .args(fbink_args(path, flash, kindle4))
        .status()
}

pub(crate) fn flash_screen() {
    match display_image(SCREEN_PATH, true) {
        Ok(status) if status.success() => {}
        Ok(status) => eprintln!("Vollständige Bildschirmaktualisierung fehlgeschlagen: {status}"),
        Err(error) => eprintln!("Vollständige Bildschirmaktualisierung fehlgeschlagen: {error}"),
    }
}

pub(crate) fn draw_message(title: &str, detail: &str) {
    draw_message_oriented(title, detail, DisplayMode::Portrait);
}

pub(crate) fn draw_message_oriented(title: &str, detail: &str, orientation: DisplayMode) {
    if orientation == DisplayMode::Landscape {
        let mut c = canvas::Canvas::new(1024, 758);
        c.bold("Zugradar", 42, 60, 42.0, 15);
        c.train_icon(932, 56);
        c.rect(42, 130, 940, 2, 60);
        c.bold(title, 42, 245, 42.0, 20);
        c.text(detail, 42, 305, 24.0, 75);
        let path = SCREEN_PATH;
        if c.save_rotated(path).is_ok() {
            let _ = display_image(path, false);
        }
        return;
    }
    let mut c = canvas::Canvas::new(758, 1024);
    c.bold("Zugradar", 42, 60, 42.0, 15);
    c.train_icon(668, 56);
    c.rect(42, 130, 674, 2, 60);
    c.bold(title, 42, 245, 42.0, 20);
    c.text(detail, 42, 305, 24.0, 75);
    let path = SCREEN_PATH;
    if c.save(path).is_ok() {
        let _ = display_image(path, false);
    }
}

pub(crate) fn draw_error(message: &str, retrying: bool, orientation: DisplayMode) {
    eprintln!("{message}");
    draw_message_oriented(
        "Daten nicht verfügbar",
        if retrying {
            "Erneuter Versuch folgt automatisch."
        } else {
            "Verbindung prüfen und in KUAL neu laden."
        },
        orientation,
    );
}

fn short(text: &str, max: usize) -> String {
    if text.chars().count() > max {
        format!("{}…", text.chars().take(max - 1).collect::<String>())
    } else {
        text.to_string()
    }
}

fn readable_station(text: &str) -> String {
    let mut result = String::new();
    let mut chars = text.char_indices();
    while let Some((start, ch)) = chars.next() {
        if ch != '(' {
            result.push(ch);
            continue;
        }
        let mut depth = 1;
        for (_, inner) in chars.by_ref() {
            match inner {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                _ => {}
            }
        }
        if depth != 0 {
            // Preserve malformed or unfinished names rather than removing data.
            result.push_str(&text[start..]);
            break;
        }
    }
    result
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .replace(" Hauptbahnhof", " Hbf")
}

fn short_station(text: &str, max: usize) -> String {
    short(&readable_station(text), max)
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

fn marker_progress(now: DateTime<Utc>, departure: DateTime<Utc>, at: DateTime<Utc>) -> Option<f64> {
    if now < departure {
        return None;
    }
    let total = (at - departure).num_seconds().max(1) as f64;
    let elapsed = (now - departure).num_seconds().max(0) as f64;
    Some((elapsed / total).clamp(0.0, 1.0))
}

/// Compare the train's local heading to the configured direction of the
/// diagram's right side. Near-perpendicular geometry is ambiguous.
fn travels_right(track_direction: Option<f64>, local_bearing: Option<f64>) -> Option<bool> {
    let (track, heading) = (track_direction?, local_bearing?);
    if !track.is_finite() || !heading.is_finite() {
        return None;
    }
    let alignment = (heading - track).to_radians().cos();
    if alignment.abs() < 0.25 {
        None
    } else {
        Some(alignment > 0.0)
    }
}

// A shared countdown is only accurate when both passages have the same
// displayed minute and are both upcoming or both in the grace period.
fn shared_pair<'a>(upcoming: &[&'a Passage], now: DateTime<Utc>) -> Option<[&'a Passage; 2]> {
    let [first, second, ..] = upcoming else {
        return None;
    };
    let countdown = |at: DateTime<Utc>| (at - now).num_seconds().max(0).saturating_add(59) / 60;
    if (second.at - first.at).num_seconds().abs() <= 60
        && (first.at <= now) == (second.at <= now)
        && countdown(first.at) == countdown(second.at)
    {
        Some([first, second])
    } else {
        None
    }
}

fn draw_large_empty(
    c: &mut canvas::Canvas,
    offline: bool,
    unconfirmed: bool,
    stale: bool,
    automatic: bool,
) {
    if stale {
        let label = if offline {
            "Keine Verbindung"
        } else if unconfirmed {
            "Daten unbestätigt"
        } else {
            "Daten veraltet"
        };
        let size = fit_text(c, label, 76.0, 674.0);
        c.bold(label, 42, 390, size, 20);
        let detail = if automatic {
            "Erneuter Versuch folgt."
        } else {
            "Bitte in KUAL neu laden."
        };
        let size = fit_text(c, detail, 42.0, 674.0);
        c.text(detail, 42, 470, size, 65);
        return;
    }
    let label = "Keine Vorbeifahrt";
    let size = fit_text(c, label, 72.0, 674.0);
    c.bold(label, 42, 390, size, 20);
    c.text("im Abfragezeitraum", 42, 465, 42.0, 65);
}

// The diagram follows the configured left/right track bearing where known.
fn draw_large(
    c: &mut canvas::Canvas,
    cfg: &Config,
    tz: Tz,
    upcoming: &[&Passage],
    now: DateTime<Utc>,
    offline: bool,
    unconfirmed: bool,
    stale: bool,
    automatic: bool,
) -> Option<Brand> {
    if stale || upcoming.is_empty() {
        draw_large_empty(c, offline, unconfirmed, stale, automatic);
        return None;
    }
    let first = upcoming[0];
    let shared = shared_pair(upcoming, now);
    let countdown_baseline = 280;
    if first.at <= now {
        c.bold("Erwartet", 42, countdown_baseline, 112.0, 10);
    } else {
        let minutes = ((first.at - now).num_seconds() + 59) / 60;
        c.text("In", 42, countdown_baseline, 55.0, 10);
        let label = format!("{minutes} Min.");
        let size = fit_text(c, &label, 150.0, 580.0);
        c.bold(&label, 136, countdown_baseline, size, 10);
    }
    let trains = match shared {
        Some(pair) => pair.into_iter().collect::<Vec<_>>(),
        None => vec![first],
    };
    let mut displayed_ice = None;
    for (i, p) in trains.iter().enumerate() {
        let line_y = if shared.is_some() {
            455 + i as i32 * LARGE_SHARED_ROUTE_SPACING
        } else {
            570
        };
        let origin = readable_station(if p.origin.is_empty() {
            &p.from
        } else {
            &p.origin
        });
        let destination = readable_station(if p.destination.is_empty() {
            &p.to
        } else {
            &p.destination
        });
        let direction = travels_right(cfg.track_direction, p.local_bearing);
        let origin_on_right = direction == Some(false);
        let origin_label = if p.origin.is_empty() { "AB" } else { "VON" };
        let destination_label = if p.destination.is_empty() {
            "NÄCHSTER HALT"
        } else {
            "NACH"
        };
        let origin_label_y = line_y - if shared.is_some() { 120 } else { 150 };
        if origin_on_right {
            c.text_right(origin_label, 716, origin_label_y, 27.0, 80);
        } else {
            c.text(origin_label, 42, origin_label_y, 27.0, 80);
        }
        let brand = branding::select(&p.line, &p.operator);
        let preferred = if shared.is_some() { 58.0 } else { 72.0 };
        let origin_size = fit_text(c, &origin, preferred, 674.0);
        let destination_size = fit_text(c, &destination, preferred, 674.0);
        let origin_x = if origin_on_right {
            716 - c.text_width(&origin, origin_size).ceil() as i32
        } else {
            42
        };
        c.bold(
            &origin,
            origin_x,
            line_y - if shared.is_some() { 60 } else { 72 },
            origin_size,
            20,
        );
        if origin_on_right {
            c.text(destination_label, 42, line_y + 70, 27.0, 80);
        } else {
            c.text_right(destination_label, 716, line_y + 70, 27.0, 80);
        }
        let destination_x = if origin_on_right {
            42
        } else {
            716 - c.text_width(&destination, destination_size).ceil() as i32
        };
        c.bold(
            &destination,
            destination_x,
            line_y + 145,
            destination_size,
            20,
        );
        c.rect(66, line_y - 2, 628, 4, 60);
        c.circle(66, line_y, 8, 40);
        c.circle(694, line_y, 8, 40);
        for y in ((line_y - 32)..(line_y + 33)).step_by(9) {
            c.rect(377, y, 3, 5, 95);
        }
        let (line, _) = line_and_number(p);
        let label = match direction {
            Some(true) => format!("{line} →"),
            Some(false) => format!("← {line}"),
            None => line.to_string(),
        };
        let progress = marker_progress(now, p.segment_departure, p.at);
        let logo_size = brand.map(|brand| {
            let logo = brand.logo();
            let height = 42usize.min(110 * logo.height / logo.width).max(1);
            let width = (logo.width * height / logo.height).max(1);
            (width, height)
        });
        let size = fit_text(c, &label, 36.0, 150.0);
        let text_width =
            (c.text_width(&label, size).ceil() as i32 + 3).max(if direction.is_none() {
                c.text_width("Richtung unbekannt", 17.0).ceil() as i32
            } else {
                0
            });
        let badge_width = match logo_size {
            Some((width, _)) => 24 + text_width + 12 + width as i32,
            None => 24 + text_width,
        };
        let half = badge_width / 2;
        let x = match direction {
            Some(true) => 66 + (312.0 * progress.unwrap_or(0.0)) as i32,
            Some(false) => 694 - (316.0 * progress.unwrap_or(0.0)) as i32,
            None => 378,
        }
        .clamp(76 + half, 684 - half);
        c.rect(x - half, line_y - 36, badge_width, 72, 28);
        let baseline = if direction.is_none() {
            line_y + 3
        } else {
            line_y + 13
        };
        let badge_left = x - half;
        let logo_on_right = direction == Some(false);
        let text_left = if logo_size.is_some() && !logo_on_right {
            badge_left + 12 + logo_size.unwrap().0 as i32 + 12
        } else {
            badge_left + 12
        };
        let text_center = text_left + text_width / 2;
        c.bold(
            &label,
            text_center - (c.text_width(&label, size) / 2.0) as i32,
            baseline,
            size,
            245,
        );
        if direction.is_none() {
            let detail = "Richtung unbekannt";
            let size = fit_text(c, detail, 17.0, 150.0);
            c.text(
                detail,
                text_center - (c.text_width(detail, size) / 2.0) as i32,
                line_y + 25,
                size,
                245,
            );
        }
        if let Some(brand) = brand {
            let logo = brand.logo();
            let (width, height) = logo_size.unwrap();
            let logo_x = if logo_on_right {
                text_left + text_width + 12
            } else {
                badge_left + 12
            };
            if c.logo_with_ink(
                logo.bytes,
                logo_x,
                line_y - height as i32 / 2,
                width,
                height,
                245,
            )
            .is_ok()
                && brand == Brand::Ice
            {
                displayed_ice = Some(brand);
            }
        }
    }
    if shared.is_none() {
        if let Some(next) = upcoming.get(1) {
            c.rect(42, 778, 674, 2, 60);
            c.text("WEITERE VORBEIFAHRT", 42, 817, 27.0, 35);
            let (line, _) = line_and_number(next);
            let destination = if next.destination.is_empty() {
                format!("via {}", next.to)
            } else {
                next.destination.clone()
            };
            let destination = format!("→ {}", short_station(&destination, 25));
            let destination_size = fit_text(c, &destination, 35.0, 330.0);
            let destination_width = c.text_width(&destination, destination_size);
            let delay = delay_label(next.delay_seconds)
                .map(|value| format!("  {value}"))
                .unwrap_or_default();
            let line_size = fit_text(
                c,
                &format!("{line}{delay}"),
                35.0,
                (716.0 - destination_width - 24.0 - 154.0).max(40.0),
            );
            c.text(
                &next.at.with_timezone(&tz).format("%H:%M").to_string(),
                42,
                878,
                35.0,
                20,
            );
            c.bold(line, 154, 878, line_size, 20);
            let delay_x = 154 + c.text_width(line, line_size).ceil() as i32;
            c.text(&delay, delay_x, 878, line_size, 55);
            c.text_right(&destination, 716, 878, destination_size, 20);
        }
    }
    displayed_ice
}

fn draw_shared(
    c: &mut canvas::Canvas,
    cfg: &Config,
    pair: [&Passage; 2],
    now: DateTime<Utc>,
    landscape: bool,
) {
    let (right_edge, baseline, row1, row2, line1, line2, top_label, bottom_label) = if landscape {
        (500, 275, 355, 435, 536, 578, 507, 627)
    } else {
        (716, 245, 310, 390, 470, 515, 446, 560)
    };
    if pair[0].at <= now {
        let label = "Vorbeifahrt erwartet";
        let size = fit_text(c, label, 52.0, (right_edge - 42) as f32);
        c.bold(label, 42, baseline, size, 10);
    } else {
        let minutes = ((pair[0].at - now).num_seconds() + 59) / 60;
        c.text("In", 42, baseline, 40.0, 10);
        let label = format!("{minutes} Min.");
        let size = fit_text(c, &label, 86.0, (right_edge - 96) as f32);
        c.bold(&label, 96, baseline, size, 10);
    }
    for (p, y) in pair.iter().zip([row1, row2]) {
        let (line, _) = line_and_number(p);
        c.rect(42, y - 47, 105, 64, 28);
        let size = fit_text(c, line, 34.0, 89.0);
        let x = 94 - (c.text_width(line, size) / 2.0) as i32;
        c.bold(line, x, y - 2, size, 245);
        let (prefix, destination) = if p.destination.is_empty() {
            ("Nächster Halt", &p.to)
        } else {
            ("Richtung", &p.destination)
        };
        c.text(prefix, 165, y - 18, 25.0, 80);
        let destination = short_station(destination, 30);
        let size = fit_text(c, &destination, 33.0, (right_edge - 165) as f32);
        c.text(&destination, 165, y + 12, size, 20);
    }
    let left = 64;
    let right = right_edge - 28;
    let middle = (left + right) / 2;
    for y in [line1, line2] {
        c.rect(left, y - 1, right - left, 3, 90);
        c.circle(left, y, 7, 45);
        c.circle(right, y, 7, 45);
    }
    for y in ((line1 - 20)..(line2 + 20)).step_by(8) {
        c.rect(middle, y, 3, 4, 110);
    }
    let mut endpoints: [Option<(&str, &str)>; 2] = [None, None];
    for (i, p) in pair.iter().enumerate() {
        let direction = travels_right(cfg.track_direction, p.local_bearing);
        let origin = if p.origin.is_empty() {
            &p.from
        } else {
            &p.origin
        };
        let destination = if p.destination.is_empty() {
            &p.to
        } else {
            &p.destination
        };
        if let Some(rightward) = direction {
            endpoints[i] = Some(if rightward {
                (origin, destination)
            } else {
                (destination, origin)
            });
        }
        if let Some(progress) = marker_progress(now, p.segment_departure, p.at) {
            let x = match direction {
                Some(true) => left + ((middle - left) as f64 * progress) as i32,
                Some(false) => right - ((right - middle) as f64 * progress) as i32,
                None => middle,
            }
            .clamp(left + 45, right - 45);
            let y = if i == 0 { line1 } else { line2 };
            let (line, _) = line_and_number(p);
            let marker = match direction {
                Some(true) => format!("{line} →"),
                Some(false) => format!("← {line}"),
                None => line.to_string(),
            };
            c.rect(x - 43, y - 20, 86, 40, 28);
            let size = fit_text(c, &marker, 20.0, 76.0);
            c.bold(
                &marker,
                x - (c.text_width(&marker, size) / 2.0) as i32,
                y + 7,
                size,
                250,
            );
        }
    }
    let width = ((right_edge - 42) / 2 - 12) as f32;
    for (i, labels) in endpoints.iter().enumerate() {
        if let Some((l, r)) = labels {
            let y = if i == 0 { top_label } else { bottom_label };
            for (value, other, is_left) in [
                (*l, endpoints[1].map(|x| x.0), true),
                (*r, endpoints[1].map(|x| x.1), false),
            ] {
                if i == 0 && other == Some(value) {
                    continue;
                }
                let text = short_station(value, 22);
                let size = fit_text(c, &text, 21.0, width);
                if is_left {
                    c.text(&text, 42, y, size, 55);
                } else {
                    c.text_right(&text, right_edge, y, size, 55);
                }
            }
        }
    }
}

pub(crate) fn render(
    cfg: &Config,
    tz: Tz,
    passages: &[Passage],
    fetched: DateTime<Utc>,
    offline: bool,
    unconfirmed: bool,
    path: &str,
) -> Result<(), String> {
    if cfg.display_mode == DisplayMode::Landscape {
        return render_landscape(cfg, tz, passages, fetched, offline, unconfirmed, path, true);
    }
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
    let display_now = Utc::now();
    let upcoming: Vec<_> = passages
        .iter()
        .filter(|p| still_visible(p.at, display_now))
        .collect();
    let stale_after = if cfg.automatic_refresh { 20 } else { 10 };
    let stale = offline || unconfirmed || Utc::now() - fetched >= Duration::minutes(stale_after);
    let shared = if stale {
        None
    } else {
        shared_pair(&upcoming, display_now)
    };
    let mut displayed_brand = None;
    if cfg.display_mode == DisplayMode::Large {
        displayed_brand = draw_large(
            &mut c,
            cfg,
            tz,
            &upcoming,
            display_now,
            offline,
            unconfirmed,
            stale,
            cfg.automatic_refresh,
        );
    } else {
        c.text(
            if shared.is_some() {
                "NÄCHSTE VORBEIFAHRTEN"
            } else {
                "NÄCHSTE VORBEIFAHRT"
            },
            42,
            178,
            27.0,
            35,
        );
        if stale {
            c.bold(
                if offline {
                    "Keine Verbindung"
                } else if unconfirmed {
                    "Daten unbestätigt"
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
        } else if let Some(pair) = shared {
            draw_shared(&mut c, cfg, pair, display_now, false);
        } else if let Some(next) = upcoming.first() {
            let right = travels_right(cfg.track_direction, next.local_bearing).unwrap_or(true);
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
            let direction = format!("{}{}", prefix, short_station(direction, 22));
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
            if let Some(progress) = marker_progress(now, next.segment_departure, next.at) {
                let badge_x = if right {
                    (66.0 + progress * 312.0) as i32
                } else {
                    (694.0 - progress * 316.0) as i32
                };
                c.rect(badge_x - 45, 446, 90, 44, 28);
                let marker = if right {
                    format!("{line} →")
                } else {
                    format!("← {line}")
                };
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
            let (left, right_label) = if right {
                (origin, destination)
            } else {
                (destination, origin)
            };
            c.text(&short_station(left, 22), 66, 518, 23.0, 50);
            c.text_right(&short_station(right_label, 22), 694, 518, 23.0, 50);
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
        for (i, p) in upcoming
            .iter()
            .skip(if shared.is_some() { 2 } else { 1 })
            .take(3)
            .enumerate()
        {
            let local = p.at.with_timezone(&tz);
            let y = 692 + i as i32 * 88;
            let destination = if p.destination.is_empty() {
                format!("via {}", p.to)
            } else {
                p.destination.clone()
            };
            let destination = format!("→ {}", short_station(&destination, 20));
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
    }
    let age = Utc::now() - fetched;
    let status = if offline || unconfirmed || age >= Duration::minutes(stale_after) {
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

pub(crate) fn render_landscape(
    cfg: &Config,
    tz: Tz,
    passages: &[Passage],
    fetched: DateTime<Utc>,
    offline: bool,
    unconfirmed: bool,
    path: &str,
    rotate: bool,
) -> Result<(), String> {
    let mut c = canvas::Canvas::new(1024, 758);
    c.bold("Zugradar", 42, 59, 42.0, 15);
    c.train_icon(932, 47);
    let subtitle = if cfg.label.is_empty() {
        &cfg.name
    } else {
        &cfg.label
    };
    c.text(&short(subtitle, 35), 42, 98, 25.0, 80);
    c.rect(42, 122, 940, 2, 60);
    c.rect(540, 153, 2, 489, 170);
    let now = Utc::now();
    let upcoming: Vec<_> = passages
        .iter()
        .filter(|p| still_visible(p.at, now))
        .collect();
    let stale_after = if cfg.automatic_refresh { 20 } else { 10 };
    let stale = offline || unconfirmed || now - fetched >= Duration::minutes(stale_after);
    let shared = if stale {
        None
    } else {
        shared_pair(&upcoming, now)
    };
    c.text(
        if shared.is_some() {
            "NÄCHSTE VORBEIFAHRTEN"
        } else {
            "NÄCHSTE VORBEIFAHRT"
        },
        42,
        173,
        25.0,
        35,
    );
    let mut displayed_brand = None;
    if stale {
        let label = if offline {
            "Keine Verbindung"
        } else if unconfirmed {
            "Daten unbestätigt"
        } else {
            "Daten veraltet"
        };
        let size = fit_text(&c, label, 42.0, 458.0);
        c.bold(label, 42, 302, size, 20);
        let detail = if cfg.automatic_refresh {
            "Erneuter Versuch folgt automatisch."
        } else {
            "Bitte in KUAL neu laden."
        };
        let size = fit_text(&c, detail, 24.0, 458.0);
        c.text(detail, 42, 350, size, 80);
    } else if let Some(pair) = shared {
        draw_shared(&mut c, cfg, pair, now, true);
    } else if let Some(next) = upcoming.first() {
        let right = travels_right(cfg.track_direction, next.local_bearing).unwrap_or(true);
        if let Some(brand) = branding::select(&next.line, &next.operator) {
            let logo = brand.logo();
            let height = 40;
            let width = logo.width * height / logo.height;
            if c.logo(logo.bytes, 500 - width as i32, 145, width, height)
                .is_ok()
            {
                displayed_brand = Some(brand);
            }
        }
        if next.at <= now {
            let label = "Vorbeifahrt erwartet";
            let size = fit_text(&c, label, 52.0, 458.0);
            c.bold(label, 42, 302, size, 10);
        } else {
            let minutes = ((next.at - now).num_seconds() + 59) / 60;
            let label = format!("{minutes} Min.");
            let size = fit_text(&c, &label, 86.0, 404.0);
            c.text("In", 42, 302, 40.0, 10);
            c.bold(&label, 96, 302, size, 10);
        }
        let (line, _) = line_and_number(next);
        c.rect(42, 337, 130, 72, 28);
        let line_size = fit_text(&c, line, 40.0, 114.0);
        let line_x = 107 - (c.text_width(line, line_size) / 2.0) as i32;
        c.bold(line, line_x, 388, line_size, 250);
        let (prefix, destination) = if next.destination.is_empty() {
            ("Nächster Halt", &next.to)
        } else {
            ("Richtung", &next.destination)
        };
        c.text(prefix, 190, 360, 25.0, 80);
        let destination = short_station(destination, 30);
        let size = fit_text(&c, &destination, 33.0, 310.0);
        c.text(&destination, 190, 399, size, 20);
        let quality = if next.at <= now {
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
        let size = fit_text(&c, &detail, 23.0, 458.0);
        c.text(&detail, 42, 449, size, 80);
        c.rect(64, 513, 408, 3, 80);
        c.circle(64, 514, 7, 45);
        c.circle(472, 514, 7, 45);
        for i in 0..6 {
            c.rect(267, 492 + i * 7, 3, 4, 80);
        }
        if let Some(progress) = marker_progress(now, next.segment_departure, next.at) {
            let x = if right {
                (64.0 + progress * 204.0) as i32
            } else {
                (472.0 - progress * 204.0) as i32
            };
            c.rect(x - 43, 494, 86, 40, 28);
            let marker = if right {
                format!("{line} →")
            } else {
                format!("← {line}")
            };
            let size = fit_text(&c, &marker, 20.0, 76.0);
            let text_x = x - (c.text_width(&marker, size) / 2.0) as i32;
            c.bold(&marker, text_x, 521, size, 250);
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
        let (left, right_label) = if right {
            (origin, destination)
        } else {
            (destination, origin)
        };
        let left = short_station(left, 22);
        let right_label = short_station(right_label, 22);
        let left_size = fit_text(&c, &left, 21.0, 210.0);
        let right_size = fit_text(&c, &right_label, 21.0, 210.0);
        c.text(&left, 42, 559, left_size, 55);
        c.text_right(&right_label, 500, 559, right_size, 55);
    } else {
        c.text("Keine Vorbeifahrt", 42, 302, 40.0, 20);
        c.text("im Abfragezeitraum gefunden.", 42, 350, 24.0, 80);
    }

    let heading = if stale {
        "LETZTE DATEN (VERALTET)"
    } else {
        "WEITERE VORBEIFAHRTEN"
    };
    c.text(heading, 575, 173, 24.0, 35);
    let skip = if shared.is_some() { 2 } else { 1 };
    let count = upcoming.len().saturating_sub(skip).min(6);
    for (i, p) in upcoming.iter().skip(skip).take(6).enumerate() {
        let y = 230 + i as i32 * 78;
        let (line, _) = line_and_number(p);
        let delay = delay_label(p.delay_seconds)
            .map(|d| format!(" {d}"))
            .unwrap_or_default();
        let line_label = format!("{line}{delay}");
        let destination = if p.destination.is_empty() {
            format!("via {}", p.to)
        } else {
            p.destination.clone()
        };
        let destination = short_station(&destination, 22);
        let dest_size = fit_text(&c, &destination, 25.0, 225.0);
        let dest_width = c.text_width(&destination, dest_size);
        let available = (982.0 - dest_width - 12.0 - 677.0).max(25.0);
        let line_size = fit_text(&c, &line_label, 28.0, available);
        c.text(
            &p.at.with_timezone(&tz).format("%H:%M").to_string(),
            575,
            y,
            28.0,
            20,
        );
        c.bold(line, 677, y, line_size, 20);
        let delay_x = 677 + c.text_width(line, line_size).ceil() as i32;
        c.text(&delay, delay_x, y, line_size, 55);
        c.text_right(&destination, 982, y, dest_size, 40);
        if i + 1 < count {
            c.rect(575, y + 22, 407, 1, 150);
        }
    }
    c.rect(42, 652, 940, 2, 150);
    let status = if stale { "Letzter Abruf" } else { "Datenstand" };
    c.text(
        &format!("{} {}", status, fetched.with_timezone(&tz).format("%H:%M")),
        42,
        697,
        24.0,
        85,
    );
    draw_landscape_power(&mut c);
    let attribution = if displayed_brand == Some(Brand::Ice) {
        "Daten: https://transitous.org/sources/ · © OpenStreetMap contributors · ICE: CellarDoor85, CC BY-SA 3.0 DE"
    } else {
        "Daten: https://transitous.org/sources/ · © OpenStreetMap contributors"
    };
    let size = fit_text(&c, attribution, 17.0, 940.0);
    c.text(attribution, 42, 737, size, 85);
    if rotate {
        c.save_rotated(path)
    } else {
        c.save(path)
    }
}

fn draw_landscape_power(c: &mut canvas::Canvas) {
    let power = power::read();
    let label = power
        .percentage
        .map(|p| format!("{p}%"))
        .unwrap_or_default();
    let x = 982 - c.text_width(&label, 24.0).ceil() as i32;
    if power.percentage.is_some() {
        c.text(&label, x, 697, 24.0, 85);
    }
    let right = if power.percentage.is_some() {
        x - 9
    } else {
        982
    };
    let x = right - 30;
    match (power.connected, power.percentage) {
        (Some(true), _) => {
            for (x0, y0, x1, y1) in [
                (1, 683, 7, 683),
                (1, 691, 7, 691),
                (8, 679, 8, 695),
                (8, 679, 16, 679),
                (16, 679, 21, 682),
                (21, 682, 23, 687),
                (23, 687, 21, 692),
                (21, 692, 16, 695),
                (16, 695, 8, 695),
                (23, 687, 29, 687),
            ] {
                c.line(x + x0, y0, x + x1, y1, 1, 85);
            }
        }
        (Some(false), Some(percentage)) => {
            for (x0, y0, x1, y1) in [
                (3, 679, 23, 679),
                (3, 695, 23, 695),
                (1, 681, 1, 693),
                (25, 681, 25, 693),
                (2, 680, 3, 679),
                (23, 679, 24, 680),
                (2, 694, 3, 695),
                (23, 695, 24, 694),
                (28, 684, 28, 690),
            ] {
                c.line(x + x0, y0, x + x1, y1, 1, 85);
            }
            let fill = i32::from(percentage) * 18 / 100;
            if fill > 0 {
                c.rect(x + 4, 683, fill, 9, 85);
            }
        }
        _ => {}
    }
}

pub(crate) fn draw(
    cfg: &Config,
    tz: Tz,
    passages: &[Passage],
    fetched: DateTime<Utc>,
    offline: bool,
    unconfirmed: bool,
) {
    let path = SCREEN_PATH;
    if let Err(e) = render(cfg, tz, passages, fetched, offline, unconfirmed, path) {
        eprintln!("Bildfehler: {e}");
        draw_message_oriented("Bildfehler", "Bitte in KUAL neu starten.", cfg.display_mode);
        return;
    }
    if let Err(error) = display_image(path, false) {
        eprintln!("Bildschirmausgabe fehlgeschlagen: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::example_passage;

    #[test]
    fn kindle4_scales_all_display_refreshes_to_fit() {
        assert_eq!(
            fbink_args("/tmp/screen.png", false, true),
            [
                "-q",
                "-c",
                "-g",
                "w=-2,h=-2,halign=CENTER",
                "-i",
                "/tmp/screen.png"
            ]
        );
        assert_eq!(
            fbink_args("/tmp/screen.png", true, false),
            ["-q", "-f", "-c", "-i", "/tmp/screen.png"]
        );
    }

    #[test]
    fn abbreviates_city_qualified_hauptbahnhof() {
        assert_eq!(readable_station("Hannover Hauptbahnhof"), "Hannover Hbf");
        assert_eq!(readable_station("Hauptbahnhof"), "Hauptbahnhof");
        assert_eq!(readable_station("Bremen Hbf"), "Bremen Hbf");
        for limit in [20, 22, 30] {
            assert_eq!(
                short_station("Hannover Hauptbahnhof", limit),
                "Hannover Hbf"
            );
        }
        assert_eq!(
            short_station("via Hannover Hauptbahnhof", 25),
            "via Hannover Hbf"
        );
    }

    #[test]
    fn removes_parenthesized_station_qualifiers_without_touching_unfinished_names() {
        assert_eq!(readable_station("Nienburg(Weser)"), "Nienburg");
        assert_eq!(readable_station("Leer (Ostfriesl)"), "Leer");
        assert_eq!(readable_station("Norddeich(Norden) Mole"), "Norddeich Mole");
        assert_eq!(readable_station("Oldenburg(Oldb) Hbf"), "Oldenburg Hbf");
        assert_eq!(readable_station("Ort (Alt (Nord)) Hbf"), "Ort Hbf");
        assert_eq!(readable_station("Ort (Nord"), "Ort (Nord");
        assert_eq!(short("A (private label)", 30), "A (private label)");
    }

    #[test]
    fn shared_view_requires_matching_countdowns_and_passage_state() {
        let now = Utc::now();
        let mut a = example_passage("RS3", "1");
        let mut b = example_passage("RS3", "2");
        a.at = now + Duration::seconds(130);
        b.at = now + Duration::seconds(150);
        assert!(shared_pair(&[&a, &b], now).is_some());
        b.at = now + Duration::seconds(185);
        assert!(shared_pair(&[&a, &b], now).is_none());
        a.at = now - Duration::seconds(10);
        b.at = now + Duration::seconds(10);
        assert!(shared_pair(&[&a, &b], now).is_none());
        assert!(shared_pair(&[&a], now).is_none());
    }

    #[test]
    fn shared_views_render_in_both_orientations() {
        let mut cfg = crate::test_support::config(53.0, 8.0);
        cfg.track_direction = Some(90.0);
        let now = Utc::now();
        let mut a = example_passage("RS3", "1");
        let mut b = example_passage("RS3", "2");
        a.at = now + Duration::seconds(150);
        b.at = a.at;
        a.local_bearing = Some(90.0);
        b.local_bearing = Some(270.0);
        let passages = [a, b];
        let path =
            std::env::temp_dir().join(format!("railwatch-shared-{}.png", std::process::id()));
        for orientation in [
            DisplayMode::Portrait,
            DisplayMode::Landscape,
            DisplayMode::Large,
        ] {
            cfg.display_mode = orientation;
            render(
                &cfg,
                chrono_tz::Europe::Berlin,
                &passages,
                now,
                false,
                false,
                path.to_str().unwrap(),
            )
            .unwrap();
        }
        std::fs::remove_file(path).unwrap();
    }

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
    fn marker_stays_at_passing_point_after_expected_time() {
        let departure = DateTime::from_timestamp(1_800_000_000, 0).unwrap();
        let at = departure + Duration::minutes(10);
        assert_eq!(
            marker_progress(departure - Duration::seconds(1), departure, at),
            None
        );
        assert_eq!(
            marker_progress(departure + Duration::minutes(5), departure, at),
            Some(0.5)
        );
        assert_eq!(marker_progress(at, departure, at), Some(1.0));
        assert_eq!(
            marker_progress(at + Duration::minutes(2), departure, at),
            Some(1.0)
        );
    }

    #[test]
    fn track_direction_selects_both_directions_and_rejects_ambiguous_geometry() {
        assert_eq!(travels_right(Some(90.0), Some(90.0)), Some(true));
        assert_eq!(travels_right(Some(90.0), Some(270.0)), Some(false));
        assert_eq!(travels_right(Some(0.0), Some(359.0)), Some(true));
        assert_eq!(travels_right(Some(90.0), Some(0.0)), None);
        assert_eq!(travels_right(None, Some(270.0)), None);
        assert_eq!(travels_right(Some(90.0), None), None);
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

    #[test]
    fn landscape_render_rotates_for_framebuffer() {
        let cfg = crate::test_support::config(53.0, 8.0);
        let mut passage = example_passage("RE 1", "1234");
        passage.at = Utc::now() + Duration::minutes(4);
        passage.segment_departure = Utc::now() - Duration::minutes(4);
        let path =
            std::env::temp_dir().join(format!("railwatch-landscape-{}.png", std::process::id()));
        render_landscape(
            &cfg,
            chrono_tz::Europe::Berlin,
            &[passage],
            Utc::now(),
            false,
            false,
            path.to_str().unwrap(),
            true,
        )
        .unwrap();
        let decoder = png::Decoder::new(std::fs::File::open(&path).unwrap());
        let reader = decoder.read_info().unwrap();
        assert_eq!((reader.info().width, reader.info().height), (758, 1024));
        std::fs::remove_file(path).unwrap();
    }
}
