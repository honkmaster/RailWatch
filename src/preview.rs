use chrono::{Duration, Utc};

use crate::dashboard::render;
use crate::model::{Config, Passage};

pub(crate) fn render_preview(args: &[String]) {
    let cfg: Config =
        serde_json::from_str(include_str!("../config.example.json")).expect("example config");
    let now = Utc::now();
    let sample = [
        ("Norddeich Mole", "Hannover Hbf", "Verden (Aller)", "RE 1"),
        ("Bremen-Vegesack", "Verden (Aller)", "Bremen Hbf", "RS 1"),
        ("Bremerhaven-Lehe", "Hannover Hbf", "Bremen Hbf", "RE 8"),
        ("Oldenburg Hbf", "Bremen Hbf", "Bremen Hbf", "RS 3"),
    ];
    let passages: Vec<Passage> = sample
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
            train: ["23456", "83389", "44211", "83401"][i].into(),
            operator: if i == 0 && !args.iter().any(|arg| arg == "--nwb") {
                "DB Regio AG".into()
            } else {
                "NordWestBahn".into()
            },
            trip_id: String::new(),
            destination: to.into(),
            origin: origin.into(),
            from: from.into(),
            to: to.into(),
            quality: "Echtzeitprognose".into(),
            delay_seconds: Some(300),
            distance: 173.0,
        })
        .collect();
    render(
        &cfg,
        chrono_tz::Europe::Berlin,
        &passages,
        now,
        false,
        "preview.png",
    )
    .expect("preview");
    println!("Wrote preview.png (synthetic sample data)");
}
