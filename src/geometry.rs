pub(crate) fn decode_polyline(encoded: &str) -> Vec<(f64, f64)> {
    let bytes = encoded.as_bytes();
    let (mut index, mut lat, mut lon) = (0usize, 0i64, 0i64);
    let mut points = Vec::new();
    while index < bytes.len() {
        let mut values = [0i64; 2];
        for value in &mut values {
            let (mut result, mut shift) = (0i64, 0);
            loop {
                if index >= bytes.len() || shift >= 60 || !(63..=126).contains(&bytes[index]) {
                    return Vec::new();
                }
                let byte = (bytes[index] as i64) - 63;
                index += 1;
                result |= (byte & 0x1f) << shift;
                shift += 5;
                if byte < 0x20 {
                    break;
                }
            }
            *value = if result & 1 != 0 {
                !(result >> 1)
            } else {
                result >> 1
            };
        }
        lat = match lat.checked_add(values[0]) {
            Some(v) => v,
            None => return Vec::new(),
        };
        lon = match lon.checked_add(values[1]) {
            Some(v) => v,
            None => return Vec::new(),
        };
        let point = (lat as f64 / 100_000.0, lon as f64 / 100_000.0);
        if !(-90.0..=90.0).contains(&point.0) || !(-180.0..=180.0).contains(&point.1) {
            return Vec::new();
        }
        points.push(point);
    }
    points
}

pub(crate) fn meters(a: (f64, f64), b: (f64, f64)) -> f64 {
    let (lat1, lat2) = (a.0.to_radians(), b.0.to_radians());
    let (dlat, dlon) = ((b.0 - a.0).to_radians(), (b.1 - a.1).to_radians());
    let h = (dlat / 2.0).sin().powi(2) + lat1.cos() * lat2.cos() * (dlon / 2.0).sin().powi(2);
    let h = h.clamp(0.0, 1.0);
    6_371_000.0 * 2.0 * h.sqrt().atan2((1.0 - h).sqrt())
}

/// Initial compass bearing (clockwise from north) of a non-degenerate segment.
pub(crate) fn bearing(a: (f64, f64), b: (f64, f64)) -> Option<f64> {
    if meters(a, b) < 1.0 {
        return None;
    }
    let (lat1, lat2) = (a.0.to_radians(), b.0.to_radians());
    let dlon = (b.1 - a.1).to_radians();
    let east = dlon.sin() * lat2.cos();
    let north = lat1.cos() * lat2.sin() - lat1.sin() * lat2.cos() * dlon.cos();
    Some(east.atan2(north).to_degrees().rem_euclid(360.0))
}

pub(crate) fn project(point: (f64, f64), a: (f64, f64), b: (f64, f64)) -> (f64, f64) {
    let scale_x = point.0.to_radians().cos() * 111_320.0;
    let ax = a.1 * scale_x;
    let ay = a.0 * 111_320.0;
    let bx = b.1 * scale_x;
    let by = b.0 * 111_320.0;
    let px = point.1 * scale_x;
    let py = point.0 * 111_320.0;
    let dx = bx - ax;
    let dy = by - ay;
    let t = (((px - ax) * dx + (py - ay) * dy) / (dx * dx + dy * dy).max(1.0)).clamp(0.0, 1.0);
    let q = ((ay + t * dy) / 111_320.0, (ax + t * dx) / scale_x);
    (meters(point, q), t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_known_polyline() {
        let points = decode_polyline("_p~iF~ps|U_ulLnnqC_mqNvxq`@");
        assert_eq!(
            points,
            vec![(38.5, -120.2), (40.7, -120.95), (43.252, -126.453)]
        );
    }

    #[test]
    fn rejects_truncated_and_invalid_polylines() {
        assert!(decode_polyline("_p~iF~ps|").is_empty());
        assert!(decode_polyline("~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~").is_empty());
        assert!(decode_polyline("!!").is_empty());
    }

    #[test]
    fn projects_to_middle_of_segment() {
        let (distance, fraction) = project((53.0001, 8.005), (53.0, 8.0), (53.0, 8.01));
        assert!((distance - 11.1).abs() < 1.0);
        assert!((fraction - 0.5).abs() < 0.001);
    }

    #[test]
    fn bearings_follow_route_order_and_wrap_at_north() {
        assert!((bearing((53.0, 8.0), (53.0, 8.01)).unwrap() - 90.0).abs() < 0.1);
        assert!((bearing((53.0, 8.01), (53.0, 8.0)).unwrap() - 270.0).abs() < 0.1);
        assert!(bearing((53.0, 8.0), (53.0, 8.0)).is_none());
    }
}
