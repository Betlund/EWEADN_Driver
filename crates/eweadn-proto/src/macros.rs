//! Macro storage encoding (`SET_MACRO` 0x25).
//!
//! The firmware stores up to 100 macros.  Bytes `0..400` hold a table of
//! little-endian `u32` offsets (0 = empty slot); macro bodies start at address
//! 400.  Every body begins with a 4-byte header where the first two bytes are
//! `action_count * 2`, followed by `action_count` 4-byte actions:
//!
//! ```text
//! 0..2  delay in milliseconds (u16 LE)
//! 2     key code
//! 3     flags: 0xB0 keyboard press, 0x30 keyboard release,
//!              0x90 mouse/system press, 0x10 mouse/system release
//! ```

use serde::{Deserialize, Serialize};

use crate::consts::{Command, MACRO_POINTER_TABLE_SIZE, MACRO_SLOT_COUNT};
use crate::frame::{build_packets, Frame};
use crate::{ProtoError, Result};

/// Kind of macro action.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MacroActionKind {
    /// A keyboard HID usage.
    Keyboard,
    /// A mouse button or system action.
    MouseOrSystem,
}

/// One 4-byte macro action.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MacroAction {
    /// Delay before this action, in milliseconds.
    pub delay_ms: u16,
    /// Key code (keyboard usage for [`MacroActionKind::Keyboard`]).
    pub key_code: u8,
    /// Action kind.
    pub kind: MacroActionKind,
    /// Whether this is a press (`true`) or release (`false`) event.
    pub pressed: bool,
}

/// One macro: id 0..=99 and an ordered list of actions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Macro {
    /// Macro slot id (0..=99).
    pub id: u8,
    /// Actions in playback order.
    pub actions: Vec<MacroAction>,
}

impl MacroAction {
    fn flags(self) -> u8 {
        match (self.kind, self.pressed) {
            (MacroActionKind::Keyboard, true) => 0xB0,
            (MacroActionKind::Keyboard, false) => 0x30,
            (MacroActionKind::MouseOrSystem, true) => 0x90,
            (MacroActionKind::MouseOrSystem, false) => 0x10,
        }
    }

    fn from_bytes(bytes: [u8; 4]) -> MacroAction {
        // 0xB0 keyboard press, 0x30 keyboard release,
        // 0x90 mouse/system press, 0x10 mouse/system release.
        let flags = bytes[3];
        MacroAction {
            delay_ms: u16::from_le_bytes([bytes[0], bytes[1]]),
            key_code: bytes[2],
            kind: if flags & 0x20 != 0 {
                MacroActionKind::Keyboard
            } else {
                MacroActionKind::MouseOrSystem
            },
            pressed: flags & 0x80 != 0,
        }
    }

    fn to_bytes(self) -> [u8; 4] {
        let delay = self.delay_ms.to_le_bytes();
        [delay[0], delay[1], self.key_code, self.flags()]
    }
}

/// Encode the complete macro data area (`0..` with the pointer table first).
pub fn encode_macros(macros: &[Macro]) -> Result<Vec<u8>> {
    let mut pointer_table = [0u8; MACRO_POINTER_TABLE_SIZE];
    let mut bodies: Vec<u8> = Vec::new();
    let mut cursor = MACRO_POINTER_TABLE_SIZE;

    // Deterministic order regardless of caller ordering.
    let mut sorted: Vec<&Macro> = macros.iter().collect();
    sorted.sort_by_key(|mac| mac.id);

    for mac in sorted {
        if mac.id as usize >= MACRO_SLOT_COUNT {
            return Err(ProtoError::InvalidSlot(mac.id));
        }
        if mac.actions.is_empty() {
            continue;
        }
        let count = u16::try_from(mac.actions.len()).map_err(|_| ProtoError::MalformedPayload {
            command: "SET_MACRO",
            message: "macro has too many actions",
        })?;
        let offset = cursor as u32;
        pointer_table[mac.id as usize * 4..mac.id as usize * 4 + 4]
            .copy_from_slice(&offset.to_le_bytes());
        let header_value = count.checked_mul(2).ok_or(ProtoError::MalformedPayload {
            command: "SET_MACRO",
            message: "macro body length overflow",
        })?;
        bodies.extend_from_slice(&header_value.to_le_bytes());
        bodies.extend_from_slice(&[0, 0]);
        for action in &mac.actions {
            bodies.extend_from_slice(&action.to_bytes());
        }
        cursor += 4 + mac.actions.len() * 4;
    }

    let mut payload = Vec::with_capacity(cursor);
    payload.extend_from_slice(&pointer_table);
    payload.extend_from_slice(&bodies);
    Ok(payload)
}

/// Decode the macro data area.
pub fn decode_macros(payload: &[u8]) -> Result<Vec<Macro>> {
    if payload.len() < MACRO_POINTER_TABLE_SIZE {
        return Err(ProtoError::MalformedPayload {
            command: "GET_MACRO",
            message: "macro payload shorter than the pointer table",
        });
    }
    let mut macros = Vec::new();
    for id in 0..MACRO_SLOT_COUNT {
        let offset = u32::from_le_bytes([
            payload[id * 4],
            payload[id * 4 + 1],
            payload[id * 4 + 2],
            payload[id * 4 + 3],
        ]) as usize;
        if offset == 0 {
            continue;
        }
        if offset + 4 > payload.len() {
            return Err(ProtoError::MalformedPayload {
                command: "GET_MACRO",
                message: "macro body offset out of range",
            });
        }
        let byte_len = usize::from(u16::from_le_bytes([payload[offset], payload[offset + 1]]));
        if byte_len % 2 != 0 {
            return Err(ProtoError::MalformedPayload {
                command: "GET_MACRO",
                message: "macro body length is not a multiple of two",
            });
        }
        // Header stores the action length in 16-bit words (2 words per action).
        let action_count = byte_len / 2;
        let actions_start = offset + 4;
        let actions_end = actions_start + action_count * 4;
        if actions_end > payload.len() {
            return Err(ProtoError::MalformedPayload {
                command: "GET_MACRO",
                message: "macro actions exceed payload",
            });
        }
        let mut actions = Vec::with_capacity(action_count);
        for index in 0..action_count {
            let start = actions_start + index * 4;
            actions.push(MacroAction::from_bytes([
                payload[start],
                payload[start + 1],
                payload[start + 2],
                payload[start + 3],
            ]));
        }
        macros.push(Macro {
            id: id as u8,
            actions,
        });
    }
    Ok(macros)
}

/// Build the `SET_MACRO` request sequence for a set of macros.
///
/// The pointer table is written first; when macro bodies follow at address 400
/// the pointer-table fragments suppress `is_last`, otherwise the final pointer
/// table fragment sets `is_last = true` so clearing all macros commits cleanly.
pub fn build_set_macro_frames(macros: &[Macro]) -> Result<Vec<Frame>> {
    let payload = encode_macros(macros)?;
    let pointer_table = &payload[..MACRO_POINTER_TABLE_SIZE];
    let bodies = &payload[MACRO_POINTER_TABLE_SIZE..];
    let mut frames = build_packets(
        Command::SetMacro,
        pointer_table,
        Some(MACRO_POINTER_TABLE_SIZE),
        0,
        bodies.is_empty(),
    );
    if !bodies.is_empty() {
        frames.extend(build_packets(
            Command::SetMacro,
            bodies,
            Some(bodies.len()),
            MACRO_POINTER_TABLE_SIZE as u16,
            true,
        ));
    }
    Ok(frames)
}

/// Total payload size needed to read back a macro area of `body_bytes` bytes.
pub fn macro_read_size(body_bytes: usize) -> usize {
    MACRO_POINTER_TABLE_SIZE + body_bytes
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::consts::MAX_PAYLOAD;
    use crate::frame::RequestView;

    fn sample_macros() -> Vec<Macro> {
        vec![
            Macro {
                id: 0,
                actions: vec![
                    MacroAction {
                        delay_ms: 0,
                        key_code: 0x04,
                        kind: MacroActionKind::Keyboard,
                        pressed: true,
                    },
                    MacroAction {
                        delay_ms: 50,
                        key_code: 0x04,
                        kind: MacroActionKind::Keyboard,
                        pressed: false,
                    },
                ],
            },
            Macro {
                id: 7,
                actions: vec![MacroAction {
                    delay_ms: 1200,
                    key_code: 0x01,
                    kind: MacroActionKind::MouseOrSystem,
                    pressed: true,
                }],
            },
        ]
    }

    #[test]
    fn pointer_table_and_bodies_layout() {
        let payload = encode_macros(&sample_macros()).unwrap();
        assert_eq!(&payload[0..4], &400u32.to_le_bytes());
        assert_eq!(&payload[28..32], &412u32.to_le_bytes());
        // Body 0 header: two actions -> 4 (length in 16-bit words).
        assert_eq!(&payload[400..404], &[4, 0, 0, 0]);
        // First action: keyboard press of 'A' with no delay.
        assert_eq!(&payload[404..408], &[0, 0, 0x04, 0xB0]);
        // Second action: release after 50 ms.
        assert_eq!(&payload[408..412], &[50, 0, 0x04, 0x30]);
        // Body 7 header: one action -> 2.
        assert_eq!(&payload[412..416], &[2, 0, 0, 0]);
        assert_eq!(&payload[416..420], &[0xB0, 0x04, 0x01, 0x90]);
    }

    #[test]
    fn encode_decode_roundtrip() {
        let macros = sample_macros();
        let payload = encode_macros(&macros).unwrap();
        let decoded = decode_macros(&payload).unwrap();
        assert_eq!(decoded, macros);
    }

    #[test]
    fn frames_use_expected_addresses_and_last_flags() {
        let frames = build_set_macro_frames(&sample_macros()).unwrap();
        // 400 pointer bytes -> 8 fragments; bodies 24 bytes -> 1 fragment.
        assert_eq!(frames.len(), 9);
        for (index, frame) in frames.iter().take(8).enumerate() {
            let view = RequestView::parse(frame).unwrap();
            assert_eq!(view.addr, (index * MAX_PAYLOAD) as u16);
            assert!(
                !view.is_last,
                "pointer table fragments must not set is_last"
            );
        }
        let last = RequestView::parse(frames.last().unwrap()).unwrap();
        assert_eq!(last.addr, 400);
        assert_eq!(last.content_len as usize, 20);
        assert!(last.is_last);
    }

    #[test]
    fn empty_macro_list_only_writes_pointer_table() {
        let frames = build_set_macro_frames(&[]).unwrap();
        assert_eq!(frames.len(), 8);
        assert!(frames[..7].iter().all(|frame| frame[6] == 0));
        assert_eq!(frames[7][6], 1);
    }

    #[test]
    fn invalid_ids_are_rejected() {
        let macros = vec![Macro {
            id: 200,
            actions: vec![],
        }];
        assert!(encode_macros(&macros).is_err());
    }

    #[test]
    fn truncated_payload_is_rejected() {
        assert!(decode_macros(&[0u8; 10]).is_err());
        let mut payload = encode_macros(&sample_macros()).unwrap();
        payload.truncate(410);
        assert!(decode_macros(&payload).is_err());
    }
}
