//! Service marks take precedence over operator marks on the local dashboard.

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Brand {
    Ice,
    Ic,
    RegioSBahn,
    DeutscheBahn,
    NordWestBahn,
}

pub(crate) struct Logo {
    pub(crate) bytes: &'static [u8],
    pub(crate) width: usize,
    pub(crate) height: usize,
}

fn starts_with_category(line: &str, category: &str) -> bool {
    line.strip_prefix(category)
        .and_then(|suffix| suffix.chars().next())
        .map(|next| next.is_ascii_digit() || next.is_ascii_whitespace() || next == '(')
        .unwrap_or(line == category)
}

pub(crate) fn select(line: &str, operator: &str) -> Option<Brand> {
    let line = line.trim().to_ascii_uppercase();
    let operator = operator.trim().to_lowercase();

    if starts_with_category(&line, "ICE") {
        Some(Brand::Ice)
    } else if starts_with_category(&line, "IC") {
        Some(Brand::Ic)
    } else if starts_with_category(&line, "RS") {
        Some(Brand::RegioSBahn)
    } else if operator.contains("deutsche bahn")
        || operator == "db"
        || operator.starts_with("db regio")
        || operator.starts_with("db fernverkehr")
    {
        Some(Brand::DeutscheBahn)
    } else if operator.contains("nordwestbahn") {
        Some(Brand::NordWestBahn)
    } else {
        None
    }
}

impl Brand {
    pub(crate) fn logo(self) -> Logo {
        match self {
            Self::Ice => Logo {
                bytes: include_bytes!("../assets/ice.png"),
                width: 120,
                height: 66,
            },
            Self::Ic => Logo {
                bytes: include_bytes!("../assets/ic.png"),
                width: 120,
                height: 66,
            },
            Self::RegioSBahn => Logo {
                bytes: include_bytes!("../assets/regio-s-bahn.png"),
                width: 224,
                height: 66,
            },
            Self::DeutscheBahn => Logo {
                bytes: include_bytes!("../assets/deutsche-bahn.png"),
                width: 94,
                height: 66,
            },
            Self::NordWestBahn => Logo {
                bytes: include_bytes!("../assets/nordwestbahn.png"),
                width: 190,
                height: 66,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::Canvas;

    #[test]
    fn service_marks_take_priority() {
        assert_eq!(select("ICE 123", "DB Fernverkehr"), Some(Brand::Ice));
        assert_eq!(select("IC56 (52037)", "DB Regio"), Some(Brand::Ic));
        assert_eq!(select("RS3", "NordWestBahn"), Some(Brand::RegioSBahn));
        assert_eq!(select("rs 30", ""), Some(Brand::RegioSBahn));
        assert_eq!(select("RE1", "DB Regio AG"), Some(Brand::DeutscheBahn));
        assert_eq!(select("RE18", "NordWestBahn"), Some(Brand::NordWestBahn));
        assert_eq!(select("RE1", "Unknown"), None);
        assert_eq!(select("ICELAND", ""), None);
    }

    #[test]
    fn all_logo_assets_can_be_rendered() {
        for brand in [
            Brand::Ice,
            Brand::Ic,
            Brand::RegioSBahn,
            Brand::DeutscheBahn,
            Brand::NordWestBahn,
        ] {
            let logo = brand.logo();
            assert!(logo.height >= 66);
            assert!(Canvas::new(758, 1024)
                .logo(logo.bytes, 0, 0, logo.width, logo.height)
                .is_ok());
        }
    }
}
