use log::{debug, info, trace, warn};
use std::env;

use crate::layout::{
    raw_button_to_opendeck_position, raw_encoder_to_opendeck_encoder,
    raw_touch_to_opendeck_position,
};

//from https://github.com/adierkens/loupedeck-rs/blob/main/lib/src/loupedeck/constants.rs
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u16)]
enum MessageHeader {
    Confirm = 0x0302,
    SerialOut = 0x0303,
    VersionOut = 0x0307,
    Tick = 0x0400,
    SetBrightness = 0x0409,
    ConfirmFrameBuffer = 0x0410,
    SetVibration = 0x041b,
    ButtonPress = 0x0500,
    KnobRotate = 0x0501,
    Reset = 0x0506,
    DrawOut = 0x050f,
    DrawIn = 0x040f,
    SetColor = 0x0702,
    TouchDown = 0x094d,
    TouchUp = 0x096d,
    VersionIn = 0x0c07,
    Mcu = 0x180d,
    SerialIn = 0x1f03,
    WriteFrameBuffer = 0xff10,
}

impl MessageHeader {
    fn from_u16(value: u16) -> Option<Self> {
        match value {
            0x0302 => Some(Self::Confirm),
            0x0303 => Some(Self::SerialOut),
            0x0307 => Some(Self::VersionOut),
            0x0400 => Some(Self::Tick),
            0x0409 => Some(Self::SetBrightness),
            0x0410 => Some(Self::ConfirmFrameBuffer),
            0x041b => Some(Self::SetVibration),
            0x0500 => Some(Self::ButtonPress),
            0x0501 => Some(Self::KnobRotate),
            0x0506 => Some(Self::Reset),
            0x050f => Some(Self::DrawOut),
            0x040f => Some(Self::DrawIn),
            0x0702 => Some(Self::SetColor),
            0x094d => Some(Self::TouchDown),
            0x096d => Some(Self::TouchUp),
            0x0c07 => Some(Self::VersionIn),
            0x180d => Some(Self::Mcu),
            0x1f03 => Some(Self::SerialIn),
            0xff10 => Some(Self::WriteFrameBuffer),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
enum Button {
    Knob0 = 0x01,
    Knob1 = 0x02,
    Knob2 = 0x03,
    Knob3 = 0x04,
    Knob4 = 0x05,
    Knob5 = 0x06,
    Home = 0x07,
    Circle1 = 0x08,
    Circle2 = 0x09,
    Circle3 = 0x0a,
    Circle4 = 0x0b,
    Circle5 = 0x0c,
    Circle6 = 0x0d,
    Circle7 = 0x0e,
}

impl Button {
    fn from_u8(value: u8) -> Option<Self> {
        match value {
            0x01 => Some(Self::Knob0),
            0x02 => Some(Self::Knob1),
            0x03 => Some(Self::Knob2),
            0x04 => Some(Self::Knob3),
            0x05 => Some(Self::Knob4),
            0x06 => Some(Self::Knob5),
            0x07 => Some(Self::Home),
            0x08 => Some(Self::Circle1),
            0x09 => Some(Self::Circle2),
            0x0a => Some(Self::Circle3),
            0x0b => Some(Self::Circle4),
            0x0c => Some(Self::Circle5),
            0x0d => Some(Self::Circle6),
            0x0e => Some(Self::Circle7),
            _ => None,
        }
    }

    fn raw(self) -> u8 {
        self as u8
    }

    fn knob_index(self) -> Option<u8> {
        match self {
            Self::Knob0 | Self::Knob1 | Self::Knob2 | Self::Knob3 | Self::Knob4 | Self::Knob5 => {
                Some(self.raw() - 1)
            }
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
enum PressDirection {
    Down = 0x00,
    Up = 0x01,
}

impl PressDirection {
    fn from_u8(value: u8) -> Option<Self> {
        match value {
            0x00 => Some(Self::Down),
            0x01 => Some(Self::Up),
            _ => None,
        }
    }

    fn is_down(self) -> bool {
        self == Self::Down
    }
}

/// High-level Loupedeck events after parsing raw serial packets.
#[derive(Debug, Clone)]
pub enum LoupedeckEvent {
    /// Touch screen pressed at coordinates
    TouchDown { x: u16, y: u16 },
    /// Touch screen released at coordinates
    TouchUp { x: u16, y: u16 },
    /// Physical lower button pressed
    ButtonDown { raw: u8 },
    /// Physical lower button released
    ButtonUp { raw: u8 },
    /// Encoder/knob pressed
    EncoderDown { raw: u8 },
    /// Encoder/knob released
    EncoderUp { raw: u8 },
    /// Encoder/knob twisted
    EncoderTwist { raw: u8, delta: i16 },
    /// Unknown packet type
    Unknown { packet_type: u8, payload: Vec<u8> },
}

/// OpenDeck output events that get forwarded to the outbound event manager.
#[derive(Debug, Clone)]
pub enum OpenDeckEvent {
    /// Key/button down at virtual grid position
    KeyDown(usize),
    /// Key/button up at virtual grid position
    KeyUp(usize),
    /// Encoder down (press)
    EncoderDown(usize),
    /// Encoder up (release)
    EncoderUp(usize),
    /// Encoder twist (rotation)
    EncoderChange(usize, i16),
}

/// Check if debug event dumping is enabled.
pub fn dump_events_enabled() -> bool {
    env::var("LOUPEDECK_DUMP_EVENTS").ok().as_deref() == Some("1")
}

/// Parse raw Loupedeck serial packets into high-level events.
///
/// Observed Loupedeck Live payloads after frame decoding:
///
/// - Draw ack:       10 <packet_id> 01
/// - Button/touch:   00 00 <button_id> <state> where state 0=down, 1=up
/// - Encoder delta:  01 00 <encoder_id> <delta> where delta is signed i8
/// - Touch down:     4d 00 00 <x_hi> <x_lo> <y_hi> <y_lo> <...>
/// - Touch up:       6d 00 00 <x_hi> <x_lo> <y_hi> <y_lo> <...>
///
/// Note: encoder ids are reported as 1-based for the six knobs, so they are
/// normalized to 0-based before forwarding to OpenDeck.
pub fn parse_loupedeck_packet(payload: &[u8]) -> Option<LoupedeckEvent> {
    if payload.len() < 2 {
        return None;
    }

    let header = u16::from_be_bytes([payload[0], payload[1]]);

    trace!("Parsing header=0x{:04x}, len={}", header, payload.len());

    let Some(header) = MessageHeader::from_u16(header) else {
        return Some(LoupedeckEvent::Unknown {
            packet_type: payload[1],
            payload: payload.to_vec(),
        });
    };

    let event = match header {
        // 05 00 <tx_id> <button_id> <dir>
        // button_id 01..06 are knob press buttons; 07..0e are Home/Circle1..7.
        // dir: 00 = down, 01 = up.
        MessageHeader::ButtonPress => {
            if payload.len() < 5 {
                return None;
            }

            let Some(button) = Button::from_u8(payload[3]) else {
                return Some(LoupedeckEvent::Unknown {
                    packet_type: payload[1],
                    payload: payload.to_vec(),
                });
            };
            let Some(dir) = PressDirection::from_u8(payload[4]) else {
                return Some(LoupedeckEvent::Unknown {
                    packet_type: payload[1],
                    payload: payload.to_vec(),
                });
            };

            if let Some(encoder_id) = button.knob_index() {
                if dir.is_down() {
                    LoupedeckEvent::EncoderDown { raw: encoder_id }
                } else {
                    LoupedeckEvent::EncoderUp { raw: encoder_id }
                }
            } else if dir.is_down() {
                LoupedeckEvent::ButtonDown { raw: button.raw() }
            } else {
                LoupedeckEvent::ButtonUp { raw: button.raw() }
            }
        }

        // 05 01 <tx_id> <knob_id> <delta>
        // knob_id is 01..06; OpenDeck encoder ids are 0..5.
        // delta is signed i8; ff is -1, 01 is +1.
        MessageHeader::KnobRotate => {
            if payload.len() < 5 {
                return None;
            }

            let encoder_id = payload[3].saturating_sub(1);
            let delta = payload[4] as i8 as i16;
            LoupedeckEvent::EncoderTwist {
                raw: encoder_id,
                delta,
            }
        }

        // 09 4d <tx_id> <touch_id> <x_hi> <x_lo> <y_hi> <y_lo> ...
        MessageHeader::TouchDown | MessageHeader::TouchUp => {
            if payload.len() < 8 {
                return None;
            }

            let x = u16::from_be_bytes([payload[4], payload[5]]);
            let y = u16::from_be_bytes([payload[6], payload[7]]);

            if header == MessageHeader::TouchDown {
                LoupedeckEvent::TouchDown { x, y }
            } else {
                LoupedeckEvent::TouchUp { x, y }
            }
        }

        //Not very interesting packets. aside from maybe ConfirmFrameBuffer
        // potentially, with more devices supported a mcu and version calls would be needed but eh
        MessageHeader::Confirm
        | MessageHeader::SerialOut
        | MessageHeader::VersionOut
        | MessageHeader::Tick
        | MessageHeader::ConfirmFrameBuffer
        | MessageHeader::DrawIn
        | MessageHeader::VersionIn
        | MessageHeader::Mcu
        | MessageHeader::SerialIn
        | MessageHeader::SetBrightness
        | MessageHeader::SetVibration
        | MessageHeader::Reset
        | MessageHeader::DrawOut
        | MessageHeader::SetColor
        | MessageHeader::WriteFrameBuffer => return None,
    };

    Some(event)
}

/// Map a LoupedeckEvent to one or more OpenDeck events.
pub fn event_to_opendeck(event: &LoupedeckEvent) -> Vec<OpenDeckEvent> {
    match event {
        LoupedeckEvent::ButtonDown { raw } => {
            if let Some(position) = raw_button_to_opendeck_position(*raw) {
                vec![OpenDeckEvent::KeyDown(position)]
            } else {
                warn!("Button {} out of range", raw);
                Vec::new()
            }
        }
        LoupedeckEvent::ButtonUp { raw } => {
            if let Some(position) = raw_button_to_opendeck_position(*raw) {
                vec![OpenDeckEvent::KeyUp(position)]
            } else {
                warn!("Button {} out of range", raw);
                Vec::new()
            }
        }
        LoupedeckEvent::EncoderDown { raw } => {
            if let Some(encoder) = raw_encoder_to_opendeck_encoder(*raw) {
                vec![OpenDeckEvent::EncoderDown(encoder)]
            } else {
                warn!("Encoder {} out of range", raw);
                Vec::new()
            }
        }
        LoupedeckEvent::EncoderUp { raw } => {
            if let Some(encoder) = raw_encoder_to_opendeck_encoder(*raw) {
                vec![OpenDeckEvent::EncoderUp(encoder)]
            } else {
                warn!("Encoder {} out of range", raw);
                Vec::new()
            }
        }
        LoupedeckEvent::EncoderTwist { raw, delta } => {
            if let Some(encoder) = raw_encoder_to_opendeck_encoder(*raw) {
                vec![OpenDeckEvent::EncoderChange(encoder, *delta)]
            } else {
                warn!("Encoder {} out of range", raw);
                Vec::new()
            }
        }
        LoupedeckEvent::TouchDown { x, y } => {
            if let Some(position) = raw_touch_to_opendeck_position(*x, *y) {
                vec![OpenDeckEvent::KeyDown(position)]
            } else {
                debug!("Touch ({}, {}) outside mapped regions", x, y);
                Vec::new()
            }
        }
        LoupedeckEvent::TouchUp { x, y } => {
            if let Some(position) = raw_touch_to_opendeck_position(*x, *y) {
                vec![OpenDeckEvent::KeyUp(position)]
            } else {
                debug!("Touch ({}, {}) outside mapped regions", x, y);
                Vec::new()
            }
        }
        LoupedeckEvent::Unknown {
            packet_type,
            payload,
        } => {
            if dump_events_enabled() {
                let hex: Vec<String> = payload
                    .iter()
                    .take(32)
                    .map(|b| format!("{:02x}", b))
                    .collect();
                warn!(
                    "Unknown packet type 0x{:02x}, payload[0..{}]={}",
                    packet_type,
                    hex.len(),
                    hex.join(" ")
                );
            }
            Vec::new()
        }
    }
}

/// Log a parsed event, with full details if dump mode is enabled.
pub fn log_event(event: &LoupedeckEvent) {
    if dump_events_enabled() {
        match event {
            LoupedeckEvent::ButtonDown { raw } => {
                info!("EVENT: ButtonDown raw={}", raw);
            }
            LoupedeckEvent::ButtonUp { raw } => {
                info!("EVENT: ButtonUp raw={}", raw);
            }
            LoupedeckEvent::EncoderDown { raw } => {
                info!("EVENT: EncoderDown raw={}", raw);
            }
            LoupedeckEvent::EncoderUp { raw } => {
                info!("EVENT: EncoderUp raw={}", raw);
            }
            LoupedeckEvent::EncoderTwist { raw, delta } => {
                info!("EVENT: EncoderTwist raw={} delta={}", raw, delta);
            }
            LoupedeckEvent::TouchDown { x, y } => {
                info!("EVENT: TouchDown x={} y={}", x, y);
            }
            LoupedeckEvent::TouchUp { x, y } => {
                info!("EVENT: TouchUp x={} y={}", x, y);
            }
            LoupedeckEvent::Unknown {
                packet_type,
                payload,
            } => {
                let hex: Vec<String> = payload
                    .iter()
                    .take(32)
                    .map(|b| format!("{:02x}", b))
                    .collect();
                info!(
                    "EVENT: Unknown type=0x{:02x} payload[0..{}]={}",
                    packet_type,
                    hex.len(),
                    hex.join(" ")
                );
            }
        }
    } else {
        match event {
            LoupedeckEvent::ButtonDown { raw } => {
                info!("EVENT: ButtonDown raw={}", raw);
            }
            LoupedeckEvent::ButtonUp { raw } => {
                info!("EVENT: ButtonUp raw={}", raw);
            }
            LoupedeckEvent::EncoderDown { raw } => {
                info!("EVENT: EncoderDown raw={}", raw);
            }
            LoupedeckEvent::EncoderUp { raw } => {
                info!("EVENT: EncoderUp raw={}", raw);
            }
            LoupedeckEvent::EncoderTwist { raw, delta } => {
                info!("EVENT: EncoderTwist raw={} delta={}", raw, delta);
            }
            LoupedeckEvent::TouchDown { x, y } => {
                info!("EVENT: TouchDown x={} y={}", x, y);
            }
            LoupedeckEvent::TouchUp { x, y } => {
                info!("EVENT: TouchUp x={} y={}", x, y);
            }
            LoupedeckEvent::Unknown { packet_type, .. } => {
                debug!("Unknown packet type: 0x{:02x}", packet_type);
            }
        }
    }
}
