//! The emulated device models and how they differ: the X4 Classic (buttons
//! only) and the X4 Pro (same ESP32-S3 board and panel, but a GT911
//! touchscreen with a capacitive Home key, two side keys and other display
//! pins).

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Board {
    #[default]
    X4Classic,
    X4Pro,
}

/// GPIOs of the e-paper panel (GP-SPI2 plus control lines).
#[derive(Clone, Copy, Debug)]
pub struct PanelPins {
    pub sclk: u32,
    pub mosi: u32,
    pub cs: u32,
    pub dc: u32,
    pub rst: u32,
    /// BUSY_N: low while the controller is busy.
    pub busy: u32,
}

/// GT911 wiring (X4 Pro).
pub const TOUCH_INT: u32 = 10;
pub const TOUCH_RST: u32 = 4;
/// Active-low power rail of the touch controller.
pub const TOUCH_PWR: u32 = 2;

impl Board {
    pub fn from_id(id: u32) -> Board {
        match id {
            1 => Board::X4Pro,
            _ => Board::X4Classic,
        }
    }

    pub fn id(self) -> u32 {
        match self {
            Board::X4Classic => 0,
            Board::X4Pro => 1,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Board::X4Classic => "X4 Classic",
            Board::X4Pro => "X4 Pro",
        }
    }

    pub fn has_touch(self) -> bool {
        self == Board::X4Pro
    }

    pub fn panel_pins(self) -> PanelPins {
        match self {
            Board::X4Classic => PanelPins { sclk: 12, mosi: 11, cs: 13, dc: 14, rst: 10, busy: 18 },
            Board::X4Pro => PanelPins { sclk: 12, mosi: 11, cs: 13, dc: 18, rst: 14, busy: 6 },
        }
    }

    /// Guess the device a firmware image is built for from the board names
    /// it carries: CrossPoint's USB product and profile names, and the stock
    /// Xteink board tags. None when the image names neither device.
    pub fn detect(fw: &[u8]) -> Option<Board> {
        const CLASSIC: [&[u8]; 3] = [b"CrossPoint_X4_Classic", b"xteink_x4_classic", b"ESP32S3_X4_CLA"];
        const PRO: [&[u8]; 3] = [b"CrossPoint_X4_Pro", b"xteink_x4_pro", b"ESP32S3_X4_TL"];
        let has = |pats: &[&[u8]]| pats.iter().any(|p| fw.windows(p.len()).any(|w| w == *p));
        if has(&CLASSIC) {
            Some(Board::X4Classic)
        } else if has(&PRO) {
            Some(Board::X4Pro)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detect_board_names() {
        assert_eq!(Board::detect(b"..USB CrossPoint_X4_Pro.."), Some(Board::X4Pro));
        assert_eq!(Board::detect(b"..xteink_x4_classic.."), Some(Board::X4Classic));
        assert_eq!(Board::detect(b"..ESP32S3_X4_TL_SSD1677.."), Some(Board::X4Pro));
        assert_eq!(Board::detect(b"nothing here"), None);
    }
}
