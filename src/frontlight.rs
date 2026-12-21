//! Temporary Paperwhite 2 frontlight control; the supervisor restores the value.
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::Path;

const BRIGHTNESS: &str = "/sys/class/backlight/max77696-bl/brightness";
const MAX_BRIGHTNESS: &str = "/sys/class/backlight/max77696-bl/max_brightness";
const SAVED: &str = "/tmp/railwatch-frontlight-before";

fn turn_off(brightness: &Path, max_brightness: &Path, saved: &Path) -> io::Result<()> {
    let parse = |path: &Path| -> io::Result<u32> {
        fs::read_to_string(path)?
            .trim()
            .parse()
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid brightness"))
    };
    let previous = parse(brightness)?;
    let maximum = parse(max_brightness)?;
    if previous > maximum {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "brightness exceeds maximum",
        ));
    }
    // Never overwrite an unrecovered value from an earlier run.
    let mut state = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(saved)?;
    if let Err(error) = writeln!(state, "{previous}").and_then(|_| state.sync_all()) {
        drop(state);
        let _ = fs::remove_file(saved);
        return Err(error);
    }
    // Retain the saved value if writing fails: cleanup can still attempt recovery.
    fs::write(brightness, b"0")
}

pub(crate) fn disable() {
    if let Err(error) = turn_off(
        Path::new(BRIGHTNESS),
        Path::new(MAX_BRIGHTNESS),
        Path::new(SAVED),
    ) {
        eprintln!("Frontlicht konnte nicht ausgeschaltet werden: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_and_turns_off_without_overwriting_recovery_state() {
        let dir =
            std::env::temp_dir().join(format!("railwatch-frontlight-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let brightness = dir.join("brightness");
        let maximum = dir.join("max_brightness");
        let saved = dir.join("saved");
        fs::write(&brightness, "42\n").unwrap();
        fs::write(&maximum, "100\n").unwrap();
        turn_off(&brightness, &maximum, &saved).unwrap();
        assert_eq!(fs::read_to_string(&brightness).unwrap(), "0");
        assert_eq!(fs::read_to_string(&saved).unwrap(), "42\n");
        assert!(turn_off(&brightness, &maximum, &saved).is_err());
        assert_eq!(fs::read_to_string(&saved).unwrap(), "42\n");
        fs::remove_file(&saved).unwrap();
        fs::write(&brightness, "101").unwrap();
        assert!(turn_off(&brightness, &maximum, &saved).is_err());
        assert!(!saved.exists());
        assert_eq!(fs::read_to_string(&brightness).unwrap(), "101");
        fs::remove_file(brightness).unwrap();
        fs::remove_file(maximum).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}
