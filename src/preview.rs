use chrono::{Duration, Utc};

use crate::dashboard::{render, render_landscape};
use crate::model::{Config, DisplayMode, Passage};

pub(crate) fn render_preview(args: &[String]) {
    let shared = args.iter().any(|arg| arg == "--shared");
    let large = args.iter().any(|arg| arg == "--large");
    let mut cfg: Config =
        serde_json::from_str(include_str!("../config.example.json")).expect("example config");
    if large {
        cfg.display_mode = DisplayMode::Large;
    }
    let westbound = args.iter().any(|arg| arg == "--westbound");
    let eastbound = args.iter().any(|arg| arg == "--eastbound");
    if westbound || eastbound {
        cfg.track_direction = Some(90.0);
    }
    let now = Utc::now();
    let sample = [
        ("Norddeich Mole", "Hannover Hbf", "Verden (Aller)", "RE 1"),
        ("Bremen-Vegesack", "Verden (Aller)", "Bremen Hbf", "RS 1"),
        ("Bremerhaven-Lehe", "Hannover Hbf", "Bremen Hbf", "RE 8"),
        ("Oldenburg Hbf", "Bremen Hbf", "Bremen Hbf", "RS 3"),
        ("Hannover Hbf", "Norddeich Mole", "Bremen Hbf", "RE 1"),
        ("Bremen-Vegesack", "Verden (Aller)", "Bremen Hbf", "RS 1"),
        ("Hannover Hbf", "Bremerhaven-Lehe", "Bremen Hbf", "RE 8"),
    ];
    let mut passages: Vec<Passage> = sample
        .iter()
        .enumerate()
        .map(|(i, &(to, origin, from, line))| Passage {
            at: now
                + Duration::seconds(if i == 0 && args.iter().any(|arg| arg == "--now") {
                    -30
                } else {
                    (4 + i as i64 * 16) * 60
                }),
            segment_departure: now - Duration::minutes(4),
            line: if i == 0 && args.iter().any(|arg| arg == "--ice") {
                "ICE 123".into()
            } else if i == 0 && args.iter().any(|arg| arg == "--ic") {
                "IC58 (23456)".into()
            } else if i == 0 && args.iter().any(|arg| arg == "--rs") {
                "RS3".into()
            } else if i == 0 && args.iter().any(|arg| arg == "--long") {
                "RE1 (4411)".into()
            } else {
                line.into()
            },
            train: (23456 + i).to_string(),
            operator: if i == 0 && !args.iter().any(|arg| arg == "--nwb") {
                "DB Regio AG".into()
            } else {
                "NordWestBahn".into()
            },
            trip_id: String::new(),
            destination: if i == 0 && westbound {
                "Oldenburg Hbf"
            } else if i == 0 && eastbound {
                "Bremen Hbf"
            } else {
                to
            }
            .into(),
            origin: if i == 0 && westbound {
                "Bremen Hbf"
            } else if i == 0 && eastbound {
                "Oldenburg Hbf"
            } else {
                origin
            }
            .into(),
            from: from.into(),
            to: to.into(),
            quality: "Echtzeitprognose".into(),
            delay_seconds: if i == 0 { Some(300) } else { None },
            local_bearing: if i == 0 && westbound {
                Some(270.0)
            } else if i == 0 && eastbound {
                Some(90.0)
            } else {
                None
            },
            distance: 173.0,
        })
        .collect();
    if shared {
        cfg.track_direction = Some(90.0);
        cfg.label = "Beispielstandort".into();
        let p = &mut passages[0];
        p.at = now + Duration::seconds(150);
        p.line = "RS3".into();
        p.origin = "Oldenburg".into();
        p.destination = "Hannover".into();
        p.local_bearing = Some(90.0);
        let p = &mut passages[1];
        p.at = now + Duration::seconds(150);
        p.line = "RS3".into();
        p.origin = "Bremen".into();
        p.destination = "Oldenburg".into();
        p.local_bearing = Some(270.0);
    }
    if shared && args.iter().any(|arg| arg == "--long-shared") {
        let p = &mut passages[0];
        p.line = "RE1".into();
        p.origin = "Hannover Hauptbahnhof".into();
        p.destination = "Norddeich(Norden) Mole".into();
        p.local_bearing = Some(270.0);
        let p = &mut passages[1];
        p.line = "RS30".into();
        p.origin = "Bremen Hbf".into();
        p.destination = "Bad Zwischenahn".into();
    }
    if args.iter().any(|arg| arg == "--before") {
        for p in passages.iter_mut().take(if shared { 2 } else { 1 }) {
            p.segment_departure = now + Duration::minutes(2);
        }
    }
    if large {
        let path = if shared {
            "large-shared-preview.png"
        } else {
            "large-preview.png"
        };
        render(
            &cfg,
            chrono_tz::Europe::Berlin,
            &passages,
            now,
            false,
            false,
            path,
        )
        .expect("large preview");
        println!("Wrote {path} (synthetic sample data)");
        return;
    }
    if shared && !args.iter().any(|arg| arg == "--portrait") {
        render_landscape(
            &cfg,
            chrono_tz::Europe::Berlin,
            &passages,
            now,
            false,
            false,
            "shared-preview.png",
            false,
        )
        .expect("shared preview");
        println!("Wrote shared-preview.png (synthetic sample data)");
        return;
    }
    if args.iter().any(|arg| arg == "--landscape") {
        let path = if args.iter().any(|arg| arg == "--nwb") {
            "landscape-preview-wide-logo.png"
        } else {
            "landscape-preview.png"
        };
        render_landscape(
            &cfg,
            chrono_tz::Europe::Berlin,
            &passages,
            now,
            false,
            false,
            path,
            false,
        )
        .expect("landscape preview");
        println!("Wrote {path} (synthetic sample data)");
    } else {
        render(
            &cfg,
            chrono_tz::Europe::Berlin,
            &passages,
            now,
            false,
            false,
            "preview.png",
        )
        .expect("preview");
        println!("Wrote preview.png (synthetic sample data)");
    }
}
