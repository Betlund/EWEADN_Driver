//! Key table (128 × 4 bytes) model and semantic action encoding.
//!
//! Firmware slot encoding (recovered from the vendor SDK's `V()` encoder):
//!
//! | page type | meaning | byte 1 | byte 2 | byte 3 |
//! |-----------|---------|--------|--------|--------|
//! | 0 | default / unset | 0 | 0 | 0 |
//! | 1 | mouse | param1 | param2 | 0 |
//! | 2 | keyboard | 0 | HID usage | 0 |
//! | 3 | consumer | value low byte | value high byte | 0 |
//! | 11 | SOCD | mode (1..4) | 0 | 0 |
//! | 13 | function | value >> 16 | value >> 8 | value |
//!
//! Page types 6..10 and 12 are advanced keys that the classic X87 firmware does
//! not expose; they are decoded into [`Action::Raw`] so that reading a device
//! never loses information.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::catalog::{catalog, keymap};
use crate::consts::{PageType, KEY_SLOT_BYTES, KEY_SLOT_COUNT, KEY_TABLE_SIZE};
use crate::{ProtoError, Result};

/// One 4-byte firmware key table entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct KeySlot {
    /// Firmware page type (see [`PageType`]).
    pub page_type: u8,
    /// Page specific parameter 1.
    pub param1: u8,
    /// Page specific parameter 2.
    pub param2: u8,
    /// Page specific parameter 3.
    pub param3: u8,
}

impl KeySlot {
    /// All zero slot: "use the firmware default".
    pub const EMPTY: KeySlot = KeySlot {
        page_type: 0,
        param1: 0,
        param2: 0,
        param3: 0,
    };

    /// Build a slot from its four bytes.
    pub const fn new(page_type: u8, param1: u8, param2: u8, param3: u8) -> KeySlot {
        KeySlot {
            page_type,
            param1,
            param2,
            param3,
        }
    }

    /// Build from a 4-byte little endian slice.
    pub fn from_bytes(bytes: [u8; KEY_SLOT_BYTES]) -> KeySlot {
        KeySlot {
            page_type: bytes[0],
            param1: bytes[1],
            param2: bytes[2],
            param3: bytes[3],
        }
    }

    /// Serialize to its four bytes.
    pub fn to_bytes(self) -> [u8; KEY_SLOT_BYTES] {
        [self.page_type, self.param1, self.param2, self.param3]
    }

    /// Whether the slot is the all-zero "default" sentinel.
    pub fn is_empty(&self) -> bool {
        *self == KeySlot::EMPTY
    }

    /// Page type enum, when known.
    pub fn page_type(&self) -> Option<PageType> {
        PageType::from_id(self.page_type)
    }
}

/// A user assignable key action.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Action {
    /// Standard USB HID keyboard usage (page 0x07).
    Keyboard {
        /// HID usage id, e.g. 0x04 for `A`.
        usage: u8,
    },
    /// Consumer control usage (page 0x0C).
    Consumer {
        /// 16-bit consumer usage id.
        value: u16,
    },
    /// Mouse button or wheel action.
    Mouse {
        /// 1 = button, 3 = wheel.
        param1: u8,
        /// Button mask or wheel delta.
        param2: u8,
    },
    /// Vendor function action (`FUNC` page, 24-bit id).
    Func {
        /// 24-bit vendor function id.
        value: u32,
    },
    /// SOCD (snap tap) conflict resolution mode.
    Socd {
        /// 1 = first wins, 2 = second wins, 3 = last wins, 4 = neutral.
        mode: u8,
    },
}

impl Action {
    /// Encode into the 4-byte firmware representation.
    pub fn to_slot(&self) -> Result<KeySlot> {
        let slot = match *self {
            Action::Keyboard { usage } => {
                if usage == 0 {
                    return Err(ProtoError::InvalidAction {
                        page_type: PageType::Keyboard as u8,
                        param1: 0,
                        param2: usage,
                        param3: 0,
                    });
                }
                KeySlot::new(PageType::Keyboard as u8, 0, usage, 0)
            }
            Action::Consumer { value } => KeySlot::new(
                PageType::Consumer as u8,
                (value & 0xFF) as u8,
                (value >> 8) as u8,
                0,
            ),
            Action::Mouse { param1, param2 } => {
                KeySlot::new(PageType::Mouse as u8, param1, param2, 0)
            }
            Action::Func { value } => {
                if value > 0xFF_FFFF {
                    return Err(ProtoError::InvalidAction {
                        page_type: PageType::Func as u8,
                        param1: 0,
                        param2: 0,
                        param3: 0,
                    });
                }
                KeySlot::new(
                    PageType::Func as u8,
                    ((value >> 16) & 0xFF) as u8,
                    ((value >> 8) & 0xFF) as u8,
                    (value & 0xFF) as u8,
                )
            }
            Action::Socd { mode } => {
                if !(1..=4).contains(&mode) {
                    return Err(ProtoError::InvalidAction {
                        page_type: PageType::Socd as u8,
                        param1: mode,
                        param2: 0,
                        param3: 0,
                    });
                }
                KeySlot::new(PageType::Socd as u8, mode, 0, 0)
            }
        };
        Ok(slot)
    }

    /// Decode a firmware slot into a semantic action.
    ///
    /// Returns `None` for the all-zero default slot and for advanced page types
    /// that the driver does not model (the raw slot stays available through
    /// [`KeyTable::slot`]).
    pub fn from_slot(slot: KeySlot) -> Option<Action> {
        match slot.page_type() {
            Some(PageType::Default) => None,
            Some(PageType::Keyboard) => Some(Action::Keyboard { usage: slot.param2 }),
            Some(PageType::Consumer) => Some(Action::Consumer {
                value: u16::from_le_bytes([slot.param1, slot.param2]),
            }),
            Some(PageType::Mouse) => Some(Action::Mouse {
                param1: slot.param1,
                param2: slot.param2,
            }),
            Some(PageType::Func) => Some(Action::Func {
                value: (u32::from(slot.param1) << 16)
                    | (u32::from(slot.param2) << 8)
                    | u32::from(slot.param3),
            }),
            Some(PageType::Socd) => Some(Action::Socd { mode: slot.param1 }),
            _ => None,
        }
    }

    /// Human readable label resolved through the embedded action catalog.
    pub fn label(&self) -> String {
        let catalog = catalog();
        match self {
            Action::Keyboard { usage } => catalog
                .keyboard_action(*usage)
                .map(|definition| definition.label.clone())
                .unwrap_or_else(|| format!("HID 0x{usage:02X}")),
            Action::Consumer { value } => catalog
                .consumer_action(*value)
                .map(|definition| definition.label.clone())
                .unwrap_or_else(|| format!("Consumer 0x{value:04X}")),
            Action::Mouse { param1, param2 } => catalog
                .mouse_action(*param1, *param2)
                .map(|definition| definition.label.clone())
                .unwrap_or_else(|| format!("Mouse {param1}/{param2}")),
            Action::Func { value } => catalog
                .func_action(*value)
                .map(|definition| definition.label.clone())
                .unwrap_or_else(|| format!("Func {value}")),
            Action::Socd { mode } => catalog
                .socd_mode(*mode)
                .map(|definition| definition.label.clone())
                .unwrap_or_else(|| format!("SOCD {mode}")),
        }
    }

    /// Validate that the action is known to the embedded catalog and encodable.
    pub fn validate(&self) -> Result<()> {
        self.to_slot()?;
        let catalog = catalog();
        let known = match self {
            Action::Keyboard { usage } => catalog.keyboard_action(*usage).is_some(),
            Action::Consumer { value } => catalog.consumer_action(*value).is_some(),
            Action::Mouse { param1, param2 } => catalog.mouse_action(*param1, *param2).is_some(),
            Action::Func { value } => catalog.func_action(*value).is_some(),
            Action::Socd { mode } => catalog.socd_mode(*mode).is_some(),
        };
        if known {
            Ok(())
        } else {
            let slot = self.to_slot()?;
            Err(ProtoError::InvalidAction {
                page_type: slot.page_type,
                param1: slot.param1,
                param2: slot.param2,
                param3: slot.param3,
            })
        }
    }

    /// Category key used by the UI (`keyboard`, `consumer`, `mouse`, `func`, `socd`).
    pub fn kind(&self) -> &'static str {
        match self {
            Action::Keyboard { .. } => "keyboard",
            Action::Consumer { .. } => "consumer",
            Action::Mouse { .. } => "mouse",
            Action::Func { .. } => "func",
            Action::Socd { .. } => "socd",
        }
    }
}

fn fixed_slot(slot: u8) -> bool {
    keymap().fixed_slots.contains(&slot)
}

/// The complete 128-slot key table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyTable {
    slots: [KeySlot; KEY_SLOT_COUNT],
}

impl Default for KeyTable {
    fn default() -> Self {
        KeyTable::factory_default()
    }
}

impl KeyTable {
    /// All zero table.
    pub fn empty() -> KeyTable {
        KeyTable {
            slots: [KeySlot::EMPTY; KEY_SLOT_COUNT],
        }
    }

    /// Factory default table for the embedded key map.
    pub fn factory_default() -> KeyTable {
        let mut table = KeyTable::empty();
        for key in keymap().keys() {
            if (key.slot as usize) < KEY_SLOT_COUNT {
                table.slots[key.slot as usize] = key.default;
            }
        }
        table
    }

    /// Table with a sparse set of profile overrides applied on top of the
    /// factory defaults.
    ///
    /// SOCD (snap tap) is special: the firmware stores one signature of the
    /// form `[pageType=11, mode, key1_usage, key2_usage]` in *both* slots of the
    /// key pair, so a single override is only meaningful together with its
    /// peer.  Incomplete or inconsistent SOCD groups are ignored (the affected
    /// keys keep their factory behaviour) instead of being written as an
    /// invalid signature - the latter makes those keys stop working entirely.
    pub fn with_overrides(overrides: &BTreeMap<u8, Action>) -> Result<KeyTable> {
        let mut table = KeyTable::factory_default();

        let socd_entries: Vec<(u8, u8)> = overrides
            .iter()
            .filter_map(|(slot, action)| match action {
                Action::Socd { mode } => Some((*slot, *mode)),
                _ => None,
            })
            .collect();
        let mut encoded_socd_slots: BTreeSet<u8> = BTreeSet::new();
        if socd_entries.len() == 2 && socd_entries[0].1 == socd_entries[1].1 {
            let mode = socd_entries[0].1;
            let first = keymap().key(socd_entries[0].0).cloned();
            let second = keymap().key(socd_entries[1].0).cloned();
            if let (Some(first), Some(second)) = (first, second) {
                if first.slot != second.slot && !fixed_slot(first.slot) && !fixed_slot(second.slot)
                {
                    // param2/param3 carry the HID usage (hex16) of both keys.
                    let (low, high) = if first.default.param2 <= second.default.param2 {
                        (first, second)
                    } else {
                        (second, first)
                    };
                    let signature = KeySlot::new(
                        PageType::Socd as u8,
                        mode,
                        low.default.param2,
                        high.default.param2,
                    );
                    table.slots[low.slot as usize] = signature;
                    table.slots[high.slot as usize] = signature;
                    encoded_socd_slots.insert(low.slot);
                    encoded_socd_slots.insert(high.slot);
                }
            }
        }

        for (slot, action) in overrides {
            match action {
                Action::Socd { .. } => {
                    // Encoded above when the pair is complete; otherwise keep
                    // the factory default and let the UI show a hint.
                    // Incomplete / inconsistent SOCD groups keep the factory
                    // default; the GUI shows a hint instead of writing an
                    // invalid signature that would disable the keys.
                    let _ = &encoded_socd_slots;
                }
                _ => table.set_action(*slot, action)?,
            }
        }
        Ok(table)
    }

    /// Decode the 512-byte `GET_KEY` payload.
    pub fn decode(payload: &[u8]) -> Result<KeyTable> {
        if payload.len() < KEY_TABLE_SIZE {
            return Err(ProtoError::MalformedPayload {
                command: "GET_KEY",
                message: "key table payload shorter than 512 bytes",
            });
        }
        let mut slots = [KeySlot::EMPTY; KEY_SLOT_COUNT];
        for (index, slot) in slots.iter_mut().enumerate() {
            let offset = index * KEY_SLOT_BYTES;
            *slot = KeySlot::from_bytes([
                payload[offset],
                payload[offset + 1],
                payload[offset + 2],
                payload[offset + 3],
            ]);
        }
        Ok(KeyTable { slots })
    }

    /// Encode the table to the 512-byte `SET_KEY` payload.
    pub fn encode(&self) -> [u8; KEY_TABLE_SIZE] {
        let mut payload = [0u8; KEY_TABLE_SIZE];
        for (index, slot) in self.slots.iter().enumerate() {
            let offset = index * KEY_SLOT_BYTES;
            payload[offset..offset + KEY_SLOT_BYTES].copy_from_slice(&slot.to_bytes());
        }
        payload
    }

    /// Read one slot.
    pub fn slot(&self, index: u8) -> Option<KeySlot> {
        self.slots.get(index as usize).copied()
    }

    /// Semantic action of one slot, if it can be represented.
    pub fn action(&self, index: u8) -> Option<Action> {
        self.slot(index).and_then(Action::from_slot)
    }

    /// Overwrite a slot with a semantic action.
    pub fn set_action(&mut self, index: u8, action: &Action) -> Result<()> {
        let slot = action.to_slot()?;
        let target = self
            .slots
            .get_mut(index as usize)
            .ok_or(ProtoError::InvalidSlot(index))?;
        *target = slot;
        Ok(())
    }

    /// Restore a slot to its factory default.
    pub fn reset_slot(&mut self, index: u8) -> Result<()> {
        let key = keymap().key(index).ok_or(ProtoError::InvalidSlot(index))?;
        self.slots[index as usize] = key.default;
        Ok(())
    }

    /// Raw slots.
    pub fn slots(&self) -> &[KeySlot; KEY_SLOT_COUNT] {
        &self.slots
    }

    /// Slot indices whose value differs from `other`.
    pub fn changed_slots(&self, other: &KeyTable) -> Vec<u8> {
        self.slots
            .iter()
            .zip(other.slots.iter())
            .enumerate()
            .filter_map(|(index, (left, right))| (left != right).then_some(index as u8))
            .collect()
    }

    /// Number of slots that are not the all-zero sentinel.
    pub fn populated_slots(&self) -> usize {
        self.slots.iter().filter(|slot| !slot.is_empty()).count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::keymap;

    #[test]
    fn factory_table_covers_every_physical_key() {
        let table = KeyTable::factory_default();
        assert_eq!(table.populated_slots(), 87);
        for key in keymap().keys() {
            assert_eq!(table.slot(key.slot).unwrap(), key.default);
        }
        // The Fn key must be encoded with the firmware specific usage 0xAF.
        assert_eq!(table.slot(85).unwrap().param2, 175);
    }

    #[test]
    fn encode_decode_roundtrip() {
        let mut table = KeyTable::factory_default();
        table
            .set_action(
                49,
                &Action::Keyboard {
                    usage: 0x2A, // Backspace on the A key
                },
            )
            .unwrap();
        let payload = table.encode();
        assert_eq!(&payload[49 * 4..50 * 4], &[2, 0, 0x2A, 0]);
        let decoded = KeyTable::decode(&payload).unwrap();
        assert_eq!(decoded, table);
        assert_eq!(decoded.action(49), Some(Action::Keyboard { usage: 0x2A }));
    }

    #[test]
    fn consumer_encoding_is_little_endian_16bit() {
        let action = Action::Consumer { value: 0x0194 };
        let slot = action.to_slot().unwrap();
        assert_eq!(slot, KeySlot::new(3, 0x94, 0x01, 0));
        assert_eq!(Action::from_slot(slot), Some(action));
    }

    #[test]
    fn func_encoding_is_big_endian_24bit() {
        let action = Action::Func { value: 0x010203 };
        let slot = action.to_slot().unwrap();
        assert_eq!(slot, KeySlot::new(13, 1, 2, 3));
        assert_eq!(Action::from_slot(slot), Some(action));
    }

    #[test]
    fn socd_encoding() {
        let slot = Action::Socd { mode: 3 }.to_slot().unwrap();
        assert_eq!(slot, KeySlot::new(11, 3, 0, 0));
        assert!(Action::Socd { mode: 0 }.to_slot().is_err());
        assert!(Action::Socd { mode: 5 }.to_slot().is_err());
    }

    #[test]
    fn unknown_page_types_decode_to_none_but_preserve_raw() {
        let mut table = KeyTable::empty();
        table.slots[10] = KeySlot::new(8, 1, 2, 3);
        assert_eq!(table.action(10), None);
        assert_eq!(table.slot(10).unwrap(), KeySlot::new(8, 1, 2, 3));
    }

    #[test]
    fn catalog_validation_rejects_unknown_actions() {
        assert!(Action::Keyboard { usage: 0x04 }.validate().is_ok());
        assert!(Action::Keyboard { usage: 0xFE }.validate().is_err());
        assert!(Action::Consumer { value: 0x00E9 }.validate().is_ok());
        assert!(Action::Consumer { value: 0x7777 }.validate().is_err());
        assert!(Action::Func { value: 11 }.validate().is_ok());
        assert!(Action::Func { value: 4000 }.validate().is_err());
    }

    #[test]
    fn socd_pair_writes_shared_signature_to_both_slots() {
        // A (slot 49, HID usage 4) + D (slot 51, usage 7), neutral mode.
        let overrides = BTreeMap::from([
            (49u8, Action::Socd { mode: 4 }),
            (51u8, Action::Socd { mode: 4 }),
        ]);
        let table = KeyTable::with_overrides(&overrides).unwrap();
        let signature = KeySlot::new(11, 4, 4, 7);
        assert_eq!(table.slot(49).unwrap(), signature);
        assert_eq!(table.slot(51).unwrap(), signature);
        // Unrelated keys keep their factory defaults.
        assert_eq!(table.slot(50).unwrap(), keymap().key(50).unwrap().default);
    }

    #[test]
    fn incomplete_or_mismatched_socd_is_ignored() {
        let single = BTreeMap::from([(49u8, Action::Socd { mode: 4 })]);
        let table = KeyTable::with_overrides(&single).unwrap();
        assert_eq!(table.slot(49).unwrap(), keymap().key(49).unwrap().default);

        let mismatched = BTreeMap::from([
            (49u8, Action::Socd { mode: 4 }),
            (51u8, Action::Socd { mode: 1 }),
        ]);
        let table = KeyTable::with_overrides(&mismatched).unwrap();
        assert_eq!(table.slot(49).unwrap(), keymap().key(49).unwrap().default);
        assert_eq!(table.slot(51).unwrap(), keymap().key(51).unwrap().default);
    }

    #[test]
    fn socd_requires_physical_keys() {
        // Slot 85 is the fixed Fn key and cannot participate in a pair.
        let overrides = BTreeMap::from([
            (49u8, Action::Socd { mode: 4 }),
            (85u8, Action::Socd { mode: 4 }),
        ]);
        let table = KeyTable::with_overrides(&overrides).unwrap();
        assert_eq!(table.slot(49).unwrap(), keymap().key(49).unwrap().default);
        assert_eq!(table.slot(85).unwrap(), keymap().key(85).unwrap().default);
    }

    #[test]
    fn changed_slots_reports_differences() {
        let base = KeyTable::factory_default();
        let mut other = base.clone();
        other
            .set_action(80, &Action::Keyboard { usage: 0x04 })
            .unwrap();
        assert_eq!(base.changed_slots(&other), vec![80]);
    }
}
