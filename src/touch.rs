//! PW2 input: capture touches only when a separate power-button exit is available.
#[cfg(target_os = "linux")]
mod device {
    use std::fs::{File, OpenOptions};
    use std::io::Read;
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::OpenOptionsExt;
    use std::{thread, time::Duration};

    const EV_SYN: u16 = 0;
    const EV_KEY: u16 = 1;
    const EV_ABS: u16 = 3;
    const SYN_REPORT: u16 = 0;
    const BTN_TOUCH: u16 = 330;
    const KEY_POWER: u16 = 116;
    const ABS_X: u16 = 0;
    const ABS_Y: u16 = 1;
    const ABS_MT_POSITION_X: u16 = 53;
    const ABS_MT_POSITION_Y: u16 = 54;
    const ABS_MT_TRACKING_ID: u16 = 57;

    #[repr(C)]
    #[derive(Default, Clone, Copy)]
    struct AbsInfo {
        value: i32,
        minimum: i32,
        maximum: i32,
        fuzz: i32,
        flat: i32,
        resolution: i32,
    }

    // Linux _IOC(_IOC_READ, 'E', number, size).
    fn request(number: u32, size: usize) -> libc::c_ulong {
        ((2u32 << 30) | ((size as u32) << 16) | (b'E' as u32) << 8 | number) as libc::c_ulong
    }

    fn bits(file: &File, kind: u16) -> Option<[u8; 64]> {
        let mut bits = [0u8; 64];
        let result = unsafe {
            libc::ioctl(
                file.as_raw_fd(),
                request(0x20 + kind as u32, bits.len()) as _,
                bits.as_mut_ptr(),
            )
        };
        if result < 0 {
            None
        } else {
            Some(bits)
        }
    }

    fn has(bits: &[u8], code: u16) -> bool {
        bits.get(code as usize / 8)
            .map(|v| v & (1 << (code % 8)) != 0)
            .unwrap_or(false)
    }

    fn range(file: &File, code: u16) -> Option<(i32, i32)> {
        let mut info = AbsInfo::default();
        let result = unsafe {
            libc::ioctl(
                file.as_raw_fd(),
                request(0x40 + code as u32, std::mem::size_of::<AbsInfo>()) as _,
                &mut info,
            )
        };
        if result < 0 || info.maximum <= info.minimum {
            None
        } else {
            Some((info.minimum, info.maximum))
        }
    }

    struct TouchDevice {
        file: File,
        x_code: u16,
        y_code: u16,
        x_range: (i32, i32),
        y_range: (i32, i32),
        x: Option<i32>,
        y: Option<i32>,
        down: bool,
    }

    impl TouchDevice {
        fn open(path: &str) -> Option<Self> {
            let file = OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_NONBLOCK)
                .open(path)
                .ok()?;
            let keys = bits(&file, EV_KEY)?;
            let abs = bits(&file, EV_ABS)?;
            if !has(&keys, BTN_TOUCH) {
                return None;
            }
            let (x_code, y_code) = if has(&abs, ABS_MT_POSITION_X) && has(&abs, ABS_MT_POSITION_Y) {
                (ABS_MT_POSITION_X, ABS_MT_POSITION_Y)
            } else if has(&abs, ABS_X) && has(&abs, ABS_Y) {
                (ABS_X, ABS_Y)
            } else {
                return None;
            };
            let x_range = range(&file, x_code)?;
            let y_range = range(&file, y_code)?;
            Some(Self {
                file,
                x_code,
                y_code,
                x_range,
                y_range,
                x: None,
                y: None,
                down: false,
            })
        }

        fn grab(&self) -> bool {
            // EVIOCGRAB = _IOW('E', 0x90, int). Closing the fd releases the grab.
            unsafe { libc::ioctl(self.file.as_raw_fd(), 0x40044590u32 as _, 1 as libc::c_int) == 0 }
        }

        fn event(&mut self, kind: u16, code: u16, value: i32, landscape: bool) -> bool {
            if kind == EV_KEY && code == BTN_TOUCH {
                if value == 0 {
                    self.down = false;
                    self.x = None;
                    self.y = None;
                } else {
                    self.down = true;
                }
            } else if kind == EV_ABS && code == ABS_MT_TRACKING_ID {
                if value < 0 {
                    self.down = false;
                    self.x = None;
                    self.y = None;
                } else {
                    self.down = true;
                }
            } else if kind == EV_ABS && code == self.x_code {
                self.x = Some(value);
            } else if kind == EV_ABS && code == self.y_code {
                self.y = Some(value);
            } else if kind == EV_SYN && code == SYN_REPORT && self.down {
                if let (Some(x), Some(y)) = (self.x, self.y) {
                    let nx = (x - self.x_range.0) as f64 / (self.x_range.1 - self.x_range.0) as f64;
                    let ny = (y - self.y_range.0) as f64 / (self.y_range.1 - self.y_range.0) as f64;
                    return super::in_exit_region_oriented(nx, ny, landscape);
                }
            }
            false
        }
    }

    fn open_power(path: &str) -> Option<File> {
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(path)
            .ok()?;
        let keys = bits(&file, EV_KEY)?;
        // A separate device is required: grabbing the touchscreen must not
        // prevent the fallback power-button listener from receiving events.
        if has(&keys, KEY_POWER) && !has(&keys, BTN_TOUCH) {
            Some(file)
        } else {
            None
        }
    }

    pub fn spawn(landscape: bool) {
        thread::spawn(move || {
            // Let the launch tap and Kindle's screen transition finish first.
            thread::sleep(Duration::from_secs(5));
            let mut devices: Vec<_> = (0..32)
                .filter_map(|i| TouchDevice::open(&format!("/dev/input/event{i}")))
                .collect();
            let mut power_devices: Vec<_> = (0..32)
                .filter_map(|i| open_power(&format!("/dev/input/event{i}")))
                .collect();
            if devices.is_empty() {
                eprintln!("No supported touchscreen found; use KUAL Stop dashboard.");
            } else if power_devices.is_empty() {
                eprintln!("No separate power-button device found; touchscreen capture disabled for safety.");
            } else {
                for device in &devices {
                    if !device.grab() {
                        eprintln!("Could not capture touchscreen; touches may reach the Kindle interface.");
                    }
                }
            }
            if devices.is_empty() && power_devices.is_empty() {
                return;
            }
            // The PW2 kernel uses the 32-bit evdev ABI even when musl's
            // userspace timeval uses 64-bit time_t.
            let event_time_size = std::mem::size_of::<libc::c_long>() * 2;
            let event_size = event_time_size + 8;
            let mut fds: Vec<libc::pollfd> = devices
                .iter()
                .map(|d| libc::pollfd {
                    fd: d.file.as_raw_fd(),
                    events: libc::POLLIN,
                    revents: 0,
                })
                .chain(power_devices.iter().map(|f| libc::pollfd {
                    fd: f.as_raw_fd(),
                    events: libc::POLLIN,
                    revents: 0,
                }))
                .collect();
            loop {
                let ready = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, -1) };
                if ready <= 0 {
                    continue;
                }
                if fds
                    .iter()
                    .skip(devices.len())
                    .any(|fd| fd.revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) != 0)
                {
                    eprintln!(
                        "Power-button listener unavailable; exiting to release touch capture."
                    );
                    std::process::exit(1);
                }
                for (device, fd) in devices.iter_mut().zip(fds.iter()) {
                    if fd.revents & libc::POLLIN == 0 {
                        continue;
                    }
                    let mut data = vec![0u8; event_size * 32];
                    if let Ok(count) = device.file.read(&mut data) {
                        for event in data[..count].chunks_exact(event_size) {
                            let i = event_time_size;
                            let kind = u16::from_ne_bytes([event[i], event[i + 1]]);
                            let code = u16::from_ne_bytes([event[i + 2], event[i + 3]]);
                            let value = i32::from_ne_bytes([
                                event[i + 4],
                                event[i + 5],
                                event[i + 6],
                                event[i + 7],
                            ]);
                            if device.event(kind, code, value, landscape) {
                                eprintln!("Exit requested by touchscreen.");
                                std::process::exit(0);
                            }
                        }
                    }
                }
                for (device, fd) in power_devices.iter_mut().zip(fds.iter().skip(devices.len())) {
                    if fd.revents & libc::POLLIN == 0 {
                        continue;
                    }
                    let mut data = vec![0u8; event_size * 32];
                    if let Ok(count) = device.read(&mut data) {
                        for event in data[..count].chunks_exact(event_size) {
                            let i = event_time_size;
                            let kind = u16::from_ne_bytes([event[i], event[i + 1]]);
                            let code = u16::from_ne_bytes([event[i + 2], event[i + 3]]);
                            let value = i32::from_ne_bytes([
                                event[i + 4],
                                event[i + 5],
                                event[i + 6],
                                event[i + 7],
                            ]);
                            if kind == EV_KEY && code == KEY_POWER && value == 1 {
                                eprintln!("Exit requested by power button.");
                                std::process::exit(0);
                            }
                        }
                    }
                }
            }
        });
    }
}

#[cfg(any(target_os = "linux", test))]
fn in_exit_region(x: f64, y: f64) -> bool {
    (0.84..=1.0).contains(&x) && (0.0..=0.14).contains(&y)
}

#[cfg(any(target_os = "linux", test))]
fn in_exit_region_oriented(x: f64, y: f64, landscape: bool) -> bool {
    if landscape {
        in_exit_region(y, 1.0 - x)
    } else {
        in_exit_region(x, y)
    }
}

pub fn enable(landscape: bool) {
    #[cfg(target_os = "linux")]
    device::spawn(landscape);
    #[cfg(not(target_os = "linux"))]
    let _ = landscape;
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exit_region_is_in_top_right() {
        assert!(in_exit_region(0.94, 0.05));
        assert!(in_exit_region(0.94, 0.12));
        assert!(!in_exit_region(0.5, 0.05));
        assert!(!in_exit_region(0.94, 0.5));
    }

    #[test]
    fn landscape_exit_uses_rotated_coordinates() {
        assert!(in_exit_region_oriented(0.95, 0.94, true));
        assert!(!in_exit_region_oriented(0.05, 0.94, true));
        assert!(!in_exit_region_oriented(0.95, 0.2, true));
    }
}
