//! Buffer-size presets. Windows owns memory placement and all controller timings.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Profile {
    Auto,
    Ddr3,
    Ddr4,
    Ddr5,
}

impl Profile {
    pub(super) fn detect(types: &[u16]) -> Self {
        match types.first() {
            Some(first) if types.iter().all(|n| n == first) => match first {
                24 => Self::Ddr3,
                26 => Self::Ddr4,
                34 => Self::Ddr5,
                _ => Self::Auto,
            },
            _ => Self::Auto,
        }
    }
    pub(super) fn select(key: &str, detected: Self) -> Self {
        match key {
            "ddr3" => Self::Ddr3,
            "ddr4" => Self::Ddr4,
            "ddr5" => Self::Ddr5,
            _ => detected,
        }
    }
    pub(super) fn preset(self) -> usize {
        match self {
            Self::Ddr3 => 64,
            Self::Ddr5 => 256,
            _ => 128,
        }
    }
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Ddr3 => "DDR3",
            Self::Ddr4 => "DDR4",
            Self::Ddr5 => "DDR5",
            Self::Auto => "тип неизвестен",
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn memory_type_uses_smbios_and_never_guesses() {
        for (code, kind, mib) in [(24, "DDR3", 64), (26, "DDR4", 128), (34, "DDR5", 256)] {
            let d = Profile::detect(&[code, code]);
            assert_eq!(d.name(), kind);
            assert_eq!(Profile::select("ram", d).preset(), mib);
            for manual in ["ddr3", "ddr4", "ddr5"] {
                assert_eq!(Profile::select(manual, d).name(), manual.to_uppercase());
            }
        }
        for unavailable in [&[][..], &[0], &[24, 26], &[35]] {
            assert_eq!(Profile::detect(unavailable), Profile::Auto)
        }
    }
}
