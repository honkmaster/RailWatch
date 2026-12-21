use chrono::{Duration, Utc};
use chrono_tz::Tz;
use std::{env, thread, time};

use crate::cache::{load_snapshot, save_snapshot};
use crate::dashboard::{draw, draw_error, draw_message, draw_message_oriented, flash_screen};
use crate::model::Config;
use crate::model::Passage;
use crate::preview::render_preview;
use crate::schedule::{poll_interval, still_visible};
use crate::touch;
use crate::transitous::Transitous;

const FULL_REFRESH_INTERVAL: time::Duration = time::Duration::from_secs(3600);

fn refresh_if_due(last: &mut time::Instant) {
    if last.elapsed() >= FULL_REFRESH_INTERVAL {
        flash_screen();
        *last = time::Instant::now();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::example_passage;

    #[test]
    fn only_empty_results_with_visible_previous_passages_are_suspicious() {
        let now = Utc::now();
        let mut passage = example_passage("RE 1", "1234");
        passage.at = now + Duration::minutes(10);
        assert!(contradicts_previous(
            &[],
            std::slice::from_ref(&passage),
            now
        ));
        assert!(!contradicts_previous(
            std::slice::from_ref(&passage),
            std::slice::from_ref(&passage),
            now
        ));
        assert!(!contradicts_previous(&[], &[], now));
        passage.at = now - Duration::minutes(3);
        assert!(!contradicts_previous(&[], &[passage], now));
    }
}

fn contradicts_previous(
    passages: &[Passage],
    previous: &[Passage],
    now: chrono::DateTime<Utc>,
) -> bool {
    passages.is_empty() && previous.iter().any(|p| still_visible(p.at, now))
}

pub(crate) fn run() {
    let args: Vec<String> = env::args().collect();
    if args.iter().any(|a| a == "--preview") {
        render_preview(&args);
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
        .map_err(|e| ("Konfiguration fehlt", format!("Dateifehler: {e}")))
        .and_then(|s| {
            serde_json::from_str::<Config>(&s)
                .map_err(|e| ("Konfiguration ungültig", format!("JSON-Fehler: {e}")))
        }) {
        Ok(cfg) => cfg,
        Err((title, e)) => {
            if probe {
                eprintln!("{e}");
            } else {
                eprintln!("{e}");
                draw_message(title, "railwatch.json auf dem Kindle prüfen.");
            }
            return;
        }
    };
    let mut unconfirmed = false;
    if config.version != 1
        || !config.latitude.is_finite()
        || !(-90.0..=90.0).contains(&config.latitude)
        || !config.longitude.is_finite()
        || !(-180.0..=180.0).contains(&config.longitude)
        || config
            .track_direction
            .is_some_and(|bearing| !bearing.is_finite() || !(0.0..360.0).contains(&bearing))
    {
        if probe {
            eprintln!("Koordinaten, Gleisrichtung oder JSON-Version ungueltig.");
        } else {
            draw_message(
                "Konfiguration ungültig",
                "Koordinaten, Gleisrichtung und Version prüfen.",
            );
        }
        return;
    }
    if !config.valid_contact_email() {
        let message = "Bitte contact_email in railwatch.json setzen.";
        if probe {
            eprintln!("{message}");
        } else {
            draw_message("Kontaktadresse fehlt", message);
        }
        return;
    }
    let tz = config
        .timezone
        .parse::<Tz>()
        .unwrap_or(chrono_tz::Europe::Berlin);
    if !probe {
        if config.frontlight_off {
            crate::frontlight::disable();
        }
        touch::enable(config.display_mode == crate::model::DisplayMode::Landscape);
        thread::sleep(time::Duration::from_secs(3));
        draw_message_oriented(
            "Daten werden geladen",
            "Bitte einen Moment warten.",
            config.display_mode,
        );
    }
    let mut provider = Transitous::default();
    let initial = provider.fetch(&config, probe);
    if probe {
        match initial {
            Ok(passages) => {
                println!("{} candidate passages", passages.len());
                for p in passages.iter().take(10) {
                    println!(
                        "{} {} {} -> {} | trip: {} -> {} ({}, {:.0} m)",
                        p.at.with_timezone(&tz),
                        p.line,
                        p.from,
                        p.to,
                        p.origin,
                        p.destination,
                        p.quality,
                        p.distance
                    );
                }
            }
            Err(error) => eprintln!("{}", error.message),
        }
        return;
    }
    let (mut snapshot, mut offline, mut failures, mut retry_delay) = match initial {
        Ok(passages) => (
            Some(save_snapshot(&config, passages, Utc::now())),
            false,
            0u32,
            None,
        ),
        Err(error) => {
            eprintln!("{}", error.message);
            if matches!(error.status, Some(400..=499))
                && error.status != Some(408)
                && error.status != Some(429)
            {
                eprintln!("{}", error.message);
                draw_message_oriented(
                    "Anfrage fehlgeschlagen",
                    "Bitte das Railwatch-Log prüfen.",
                    config.display_mode,
                );
                return;
            }
            (load_snapshot(&config), true, 1, error.retry_after)
        }
    };
    let mut last_full_refresh = time::Instant::now();
    loop {
        refresh_if_due(&mut last_full_refresh);
        if let Some(ref current) = snapshot {
            draw(
                &config,
                tz,
                &current.passages,
                current.fetched_at,
                offline,
                unconfirmed,
            );
        } else {
            draw_error(
                "Keine gespeicherten Daten.",
                config.automatic_refresh,
                config.display_mode,
            );
        }
        if !config.automatic_refresh {
            if offline
                || snapshot
                    .as_ref()
                    .map(|s| Utc::now() - s.fetched_at >= Duration::minutes(10))
                    .unwrap_or(true)
            {
                // Keep the stale/error screen visible without further network requests.
                loop {
                    thread::sleep(
                        FULL_REFRESH_INTERVAL.saturating_sub(last_full_refresh.elapsed()),
                    );
                    refresh_if_due(&mut last_full_refresh);
                }
            }
            thread::sleep(time::Duration::from_secs(300));
            continue;
        }
        let next = snapshot.as_ref().and_then(|s| {
            s.passages
                .iter()
                .find(|p| still_visible(p.at, Utc::now()))
                .map(|p| p.at)
        });
        let delay = if failures == 0 {
            poll_interval(next, Utc::now())
        } else {
            let base =
                time::Duration::from_secs((60u64 << failures.saturating_sub(1).min(4)).min(900));
            let jitter =
                time::Duration::from_secs((Utc::now().timestamp_subsec_nanos() % 16) as u64);
            base.saturating_add(jitter)
                .max(retry_delay.unwrap_or_default())
        };
        let started = time::Instant::now();
        while started.elapsed() < delay {
            let remaining = delay.saturating_sub(started.elapsed());
            let display_interval = if offline {
                remaining
            } else {
                let nearest = snapshot.as_ref().and_then(|s| {
                    s.passages
                        .iter()
                        .find(|p| still_visible(p.at, Utc::now()))
                        .map(|p| p.at)
                });
                match nearest {
                    Some(at) if at - Utc::now() <= Duration::minutes(15) => {
                        time::Duration::from_secs(60)
                    }
                    _ => time::Duration::from_secs(300),
                }
            };
            let until_full_refresh =
                FULL_REFRESH_INTERVAL.saturating_sub(last_full_refresh.elapsed());
            thread::sleep(remaining.min(display_interval).min(until_full_refresh));
            refresh_if_due(&mut last_full_refresh);
            if started.elapsed() < delay {
                if let Some(ref current) = snapshot {
                    draw(
                        &config,
                        tz,
                        &current.passages,
                        current.fetched_at,
                        offline,
                        unconfirmed,
                    );
                }
            }
        }
        match provider.fetch(&config, false) {
            Ok(passages) => {
                let now = Utc::now();
                if snapshot
                    .as_ref()
                    .is_some_and(|s| contradicts_previous(&passages, &s.passages, now))
                {
                    eprintln!("Leere Antwort widerspricht vorherigen Vorbeifahrten; erneuter Versuch folgt.");
                    unconfirmed = true;
                    failures = failures.saturating_add(1);
                } else {
                    snapshot = Some(save_snapshot(&config, passages, now));
                    unconfirmed = false;
                    failures = 0;
                }
                retry_delay = None;
                offline = false;
            }
            Err(error) => {
                eprintln!("{}", error.message);
                offline = true;
                unconfirmed = false;
                failures = failures.saturating_add(1);
                retry_delay = error.retry_after;
                if matches!(error.status, Some(400..=499))
                    && error.status != Some(408)
                    && error.status != Some(429)
                {
                    draw_message_oriented(
                        "Anfrage fehlgeschlagen",
                        "Bitte das Railwatch-Log prüfen.",
                        config.display_mode,
                    );
                    break;
                }
            }
        }
    }
}
