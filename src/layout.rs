pub const SCREEN_WIDTH: u16 = 480;
pub const SCREEN_HEIGHT: u16 = 270;

//a hacky way to support strip screens
pub const TOTAL_COLS: usize = 6;
// even hackier way to support buttons
pub const TOTAL_ROWS: usize = 5;

//more dirty hacks
pub const DISPLAY_COLS: usize = 6;
pub const DISPLAY_ROWS: usize = 3;
pub const DISPLAY_KEY_COUNT: usize = DISPLAY_COLS * DISPLAY_ROWS;

pub const ENCODER_COUNT: usize = 6;
pub const LOWER_BUTTON_START: usize = DISPLAY_KEY_COUNT;

pub const STRIP_WIDTH: u16 = 60;
pub const TILE_WIDTH: u16 = 90;
pub const TILE_HEIGHT: u16 = 90;
pub const MATRIX_X_OFFSET: u16 = 60;
pub const RIGHT_STRIP_X: u16 = 420;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub col: usize,
    pub row: usize,
}

/// Convert only real display positions 0..17 to drawable display rects.
pub fn opendeck_position_to_rect(position: usize) -> Option<Rect> {
    if position >= DISPLAY_KEY_COUNT {
        return None;
    }

    Some(Rect {
        col: position % DISPLAY_COLS,
        row: position / DISPLAY_COLS,
    })
}

pub fn rect_to_pixels(rect: Rect) -> (u16, u16, u16, u16) {
    if rect.col >= DISPLAY_COLS || rect.row >= DISPLAY_ROWS {
        return (0, 0, 0, 0);
    }

    let y = rect.row as u16 * TILE_HEIGHT;

    match rect.col {
        0 => (0, y, STRIP_WIDTH, TILE_HEIGHT),
        1..=4 => (
            MATRIX_X_OFFSET + (rect.col as u16 - 1) * TILE_WIDTH,
            y,
            TILE_WIDTH,
            TILE_HEIGHT,
        ),
        5 => (RIGHT_STRIP_X, y, STRIP_WIDTH, TILE_HEIGHT),
        _ => (0, 0, 0, 0),
    }
}

pub fn raw_touch_to_opendeck_position(x: u16, y: u16) -> Option<usize> {
    if y >= SCREEN_HEIGHT {
        return None;
    }

    let row = (y / TILE_HEIGHT) as usize;
    if row >= DISPLAY_ROWS {
        return None;
    }

    let col = if x < MATRIX_X_OFFSET {
        0
    } else if x < RIGHT_STRIP_X {
        1 + ((x - MATRIX_X_OFFSET) / TILE_WIDTH) as usize
    } else if x < SCREEN_WIDTH {
        DISPLAY_COLS - 1
    } else {
        return None;
    };

    if col >= DISPLAY_COLS {
        return None;
    }

    Some(row * DISPLAY_COLS + col)
}

/// Convert Loupedeck physical button IDs to OpenDeck key positions.
/// The lower buttons are mapped into positions 18..25.
pub fn raw_button_to_opendeck_position(raw: u8) -> Option<usize> {
    match raw {
        0x07..=0x0e => Some(LOWER_BUTTON_START + (raw as usize - 0x07)),
        // not observed, but makes sense
        //0x00..=0x06 => Some(LOWER_BUTTON_START + raw as usize),
        _ => None,
    }
}

/// Convert already-normalized encoder IDs to OpenDeck encoder indices.
/// Parser normalizes knob IDs 0x01..0x06 into 0..5.
pub fn raw_encoder_to_opendeck_encoder(raw: u8) -> Option<usize> {
    let raw = raw as usize;

    if raw < ENCODER_COUNT {
        Some(raw)
    } else {
        None
    }
}

//regions to clear screen. maybe over engineered, speed gain is unknown
pub fn clear_regions() -> [(u16, u16, u16, u16); 6] {
    [
        (0, 0, STRIP_WIDTH, SCREEN_HEIGHT),
        (60, 0, TILE_WIDTH, SCREEN_HEIGHT),
        (150, 0, TILE_WIDTH, SCREEN_HEIGHT),
        (240, 0, TILE_WIDTH, SCREEN_HEIGHT),
        (330, 0, TILE_WIDTH, SCREEN_HEIGHT),
        (420, 0, STRIP_WIDTH, SCREEN_HEIGHT),
    ]
}
