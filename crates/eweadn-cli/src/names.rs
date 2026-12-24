//! Parsing of physical key names, lighting modes, colors and action specs.

use std::collections::HashMap;
use std::sync::OnceLock;

use eweadn_proto::{catalog, keymap, Action, Rgb};

/// Resolve a physical key name to its firmware slot.
pub fn key_slot(name: &str) -> Result<u8, String> {
    let normalized = normalize(name);
    let map = key_name_map();
    if let Some(slot) = map.get(&normalized) {
        return Ok(*slot);
    }
    // Accept a bare slot number too.
    if let Ok(slot) = normalized.parse::<u8>() {
        if keymap().is_physical(slot) {
            return Ok(slot);
        }
    }
    Err(format!(
        "未知按键名「{name}」。可用按键: {}",
        available_keys_hint()
    ))
}

/// Human readable label of a slot.
pub fn slot_label(slot: u8) -> String {
    keymap().slot_label(slot)
}

fn normalize(name: &str) -> String {
    name.trim().to_lowercase().replace([' ', '-', '_'], "")
}

fn key_name_map() -> &'static HashMap<String, u8> {
    static MAP: OnceLock<HashMap<String, u8>> = OnceLock::new();
    MAP.get_or_init(|| {
        let mut map = HashMap::new();
        for key in keymap().keys() {
            let label = normalize(&key.label);
            // Ambiguous labels (Shift / Ctrl / Alt appear twice) are only
            // reachable through the explicit aliases below.
            if map.insert(label.clone(), key.slot).is_some() {
                map.remove(&label);
            }
        }
        let aliases: &[(&str, u8)] = &[
            ("escape", 0),
            ("esc", 0),
            ("space", 83),
            ("spacebar", 83),
            ("backspace", 92),
            ("tab", 32),
            ("capslock", 48),
            ("enter", 76),
            ("return", 76),
            ("lshift", 64),
            ("shiftl", 64),
            ("leftshift", 64),
            ("rshift", 75),
            ("shiftr", 75),
            ("rightshift", 75),
            ("lctrl", 80),
            ("ctrll", 80),
            ("leftctrl", 80),
            ("rctrl", 87),
            ("ctrlr", 87),
            ("rightctrl", 87),
            ("lalt", 82),
            ("altl", 82),
            ("leftalt", 82),
            ("ralt", 84),
            ("altr", 84),
            ("rightalt", 84),
            ("lwin", 81),
            ("winl", 81),
            ("leftwin", 81),
            ("winkey", 81),
            ("super", 81),
            ("menu", 86),
            ("app", 86),
            ("application", 86),
            ("fn", 85),
            ("printscreen", 99),
            ("prtsc", 99),
            ("print", 99),
            ("scrolllock", 100),
            ("scroll", 100),
            ("pause", 102),
            ("insert", 103),
            ("ins", 103),
            ("home", 104),
            ("pageup", 105),
            ("pgup", 105),
            ("delete", 106),
            ("del", 106),
            ("end", 107),
            ("pagedown", 108),
            ("pgdn", 108),
            ("up", 90),
            ("arrowup", 90),
            ("down", 89),
            ("arrowdown", 89),
            ("left", 88),
            ("arrowleft", 88),
            ("right", 91),
            ("arrowright", 91),
            ("grave", 16),
            ("backtick", 16),
            ("tilde", 16),
            ("minus", 27),
            ("equal", 28),
            ("equals", 28),
            ("leftbracket", 43),
            ("rightbracket", 44),
            ("backslash", 60),
            ("semicolon", 58),
            ("quote", 59),
            ("apostrophe", 59),
            ("comma", 72),
            ("period", 73),
            ("dot", 73),
            ("slash", 74),
            ("forwardslash", 74),
        ];
        for (alias, slot) in aliases {
            map.insert(normalize(alias), *slot);
        }
        map
    })
}

fn available_keys_hint() -> String {
    let mut letters: Vec<String> = keymap()
        .keys()
        .filter(|key| key.label.len() == 1)
        .map(|key| key.label.clone())
        .collect();
    letters.sort();
    let mut special = vec![
        "Esc".to_string(),
        "Tab".to_string(),
        "Caps".to_string(),
        "Enter".to_string(),
        "Space".to_string(),
        "Backspace".to_string(),
        "LShift".to_string(),
        "RShift".to_string(),
        "LCtrl".to_string(),
        "RCtrl".to_string(),
        "LAlt".to_string(),
        "RAlt".to_string(),
        "Up".to_string(),
        "Down".to_string(),
        "Left".to_string(),
        "Right".to_string(),
    ];
    special.extend((1..=12).map(|index| format!("F{index}")));
    format!("{}, {}", letters.join(""), special.join(" "))
}

/// Parse a lighting mode: catalog id, Chinese name or number.
pub fn lighting_mode(text: &str) -> Result<u8, String> {
    let trimmed = text.trim();
    if let Some(mode) = catalog()
        .lighting_modes
        .iter()
        .find(|mode| mode.id.eq_ignore_ascii_case(trimmed) || mode.name == trimmed)
    {
        return Ok(mode.mode);
    }
    parse_number(trimmed)
        .map(|value| value as u8)
        .ok_or_else(|| {
            let names: Vec<&str> = catalog()
                .lighting_modes
                .iter()
                .map(|mode| mode.id.as_str())
                .collect();
            format!("未知灯效「{text}」，可用: {}", names.join(", "))
        })
}

/// Parse `R,G,B` or `#RRGGBB`.
pub fn rgb(text: &str) -> Result<Rgb, String> {
    let trimmed = text.trim();
    if trimmed.starts_with('#') {
        return Rgb::from_hex(trimmed).ok_or_else(|| format!("颜色格式错误: {text}"));
    }
    let parts: Vec<&str> = trimmed.split(',').collect();
    if parts.len() != 3 {
        return Err(format!("颜色格式应为 R,G,B 或 #RRGGBB，收到「{text}」"));
    }
    let mut channels = [0u8; 3];
    for (index, part) in parts.iter().enumerate() {
        let value = parse_number(part.trim()).ok_or_else(|| format!("颜色分量无效: {part}"))?;
        if value > 255 {
            return Err(format!("颜色分量超出 0..255: {value}"));
        }
        channels[index] = value as u8;
    }
    Ok(Rgb::new(channels[0], channels[1], channels[2]))
}

/// Parse a decimal / hexadecimal number.
pub fn parse_number(text: &str) -> Option<u64> {
    let text = text.trim();
    if let Some(hex) = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        u64::from_str_radix(hex, 16).ok()
    } else {
        text.parse::<u64>().ok()
    }
}

/// Parse an action specification.
///
/// * `keyboard:USAGE` or `keyboard:KEYNAME`
/// * `consumer:VALUE`
/// * `mouse:PARAM1:PARAM2`
/// * `func:VALUE`
/// * `socd:MODE` or `socd:MODE:PEER_KEY`
pub fn action(spec: &str) -> Result<Action, String> {
    let normalized = spec.trim().to_ascii_lowercase();
    if matches!(normalized.as_str(), "disabled" | "disable" | "none" | "off") {
        return Ok(Action::disabled());
    }
    let (kind, rest) = spec
        .split_once(':')
        .ok_or_else(|| format!("动作格式应为 type:value，收到「{spec}」"))?;
    let rest = rest.trim();
    match kind.trim().to_lowercase().as_str() {
        "keyboard" | "key" => {
            let usage = if let Some(value) = parse_number(rest) {
                u8::try_from(value).map_err(|_| format!("HID usage 超出范围: {value}"))?
            } else {
                let slot = key_slot(rest)?;
                keymap()
                    .key(slot)
                    .and_then(|key| u8::try_from(key.usage).ok())
                    .ok_or_else(|| format!("按键「{rest}」没有对应的 HID usage"))?
            };
            Ok(Action::Keyboard { usage })
        }
        "consumer" | "media" => {
            let value = catalog()
                .consumer
                .iter()
                .find(|item| item.label == rest)
                .map(|item| item.value)
                .or_else(|| parse_number(rest).map(|value| value as u16))
                .ok_or_else(|| format!("未知多媒体动作「{rest}」"))?;
            Ok(Action::Consumer { value })
        }
        "mouse" => {
            let parts: Vec<&str> = rest.split(':').collect();
            if parts.len() != 2 {
                return Err("鼠标动作格式应为 mouse:PARAM1:PARAM2".to_string());
            }
            let param1 = parse_number(parts[0])
                .and_then(|value| u8::try_from(value).ok())
                .ok_or_else(|| format!("鼠标参数无效: {}", parts[0]))?;
            let param2 = parse_number(parts[1])
                .and_then(|value| u8::try_from(value).ok())
                .ok_or_else(|| format!("鼠标参数无效: {}", parts[1]))?;
            Ok(Action::Mouse { param1, param2 })
        }
        "func" => {
            let value = catalog()
                .func
                .iter()
                .find(|item| item.label == rest)
                .map(|item| item.value)
                .or_else(|| parse_number(rest).map(|value| value as u32))
                .ok_or_else(|| format!("未知功能动作「{rest}」"))?;
            Ok(Action::Func { value })
        }
        "socd" => {
            let (mode_part, peer_part) = match rest.split_once(':') {
                Some((m, p)) => (m.trim(), Some(p.trim())),
                None => (rest, None),
            };
            let mode = parse_number(mode_part)
                .and_then(|value| u8::try_from(value).ok())
                .ok_or_else(|| format!("SOCD 模式无效: {rest}"))?;
            let peer = match peer_part {
                Some(peer_name) if !peer_name.is_empty() => {
                    let peer_slot = key_slot(peer_name)?;
                    if !keymap().is_remappable(peer_slot) {
                        return Err(format!(
                            "{} 键由固件固定，无法参与 SOCD",
                            slot_label(peer_slot)
                        ));
                    }
                    Some(peer_slot)
                }
                _ => None,
            };
            Ok(Action::Socd {
                mode,
                peer,
                first: None,
            })
        }
        other => Err(format!(
            "未知动作类型「{other}」，可用: keyboard / consumer / mouse / func / socd / disabled"
        )),
    }
}

/// Describe an action in one line using catalog labels.
pub fn describe_action(action: &Action) -> String {
    if let Action::Socd {
        peer: Some(peer), ..
    } = action
    {
        return format!(
            "{} · 与 {} 配对",
            action.label(),
            keymap().slot_label(*peer)
        );
    }
    action.label()
}

/// Map a polling rate in Hz to the firmware value.
pub fn report_rate_value(hz: u16) -> Result<u8, String> {
    match hz {
        125 => Ok(0),
        250 => Ok(1),
        500 => Ok(2),
        1000 => Ok(3),
        other => Err(format!("回报率只支持 125/250/500/1000，收到 {other}")),
    }
}

/// Resolve a profile reference (id, name or unique prefix) against a profile list.
pub fn resolve_profile(profiles: &[serde_json::Value], target: &str) -> Result<String, String> {
    let target = target.trim();
    if target.is_empty() {
        return Err("请提供配置方案 id 或名称".to_string());
    }
    let ids: Vec<(String, String)> = profiles
        .iter()
        .filter_map(|profile| {
            Some((
                profile.get("id")?.as_str()?.to_string(),
                profile.get("name")?.as_str()?.to_string(),
            ))
        })
        .collect();
    if let Some((id, _)) = ids.iter().find(|(id, _)| id == target) {
        return Ok(id.clone());
    }
    let matches: Vec<&(String, String)> = ids
        .iter()
        .filter(|(id, name)| name == target || id.starts_with(target))
        .collect();
    match matches.len() {
        1 => Ok(matches[0].0.clone()),
        0 => Err(format!(
            "找不到配置方案「{target}」，可用: {}",
            ids.iter()
                .map(|(_, name)| name.as_str())
                .collect::<Vec<_>>()
                .join(" / ")
        )),
        _ => Err(format!(
            "「{target}」匹配到多个方案: {}",
            matches
                .iter()
                .map(|(_, name)| name.as_str())
                .collect::<Vec<_>>()
                .join(" / ")
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_names_resolve() {
        assert_eq!(key_slot("A").unwrap(), 49);
        assert_eq!(key_slot("a").unwrap(), 49);
        assert_eq!(key_slot("Esc").unwrap(), 0);
        assert_eq!(key_slot("LShift").unwrap(), 64);
        assert_eq!(key_slot("RShift").unwrap(), 75);
        assert_eq!(key_slot("Up").unwrap(), 90);
        assert_eq!(key_slot("space").unwrap(), 83);
        assert_eq!(key_slot("F12").unwrap(), 12);
        assert_eq!(key_slot("49").unwrap(), 49);
        assert!(key_slot("Nope").is_err());
    }

    #[test]
    fn colors_parse() {
        assert_eq!(rgb("255,0,0").unwrap(), Rgb::new(255, 0, 0));
        assert_eq!(rgb("#ff0000").unwrap(), Rgb::new(255, 0, 0));
        assert!(rgb("256,0,0").is_err());
        assert!(rgb("1,2").is_err());
    }

    #[test]
    fn actions_parse() {
        assert_eq!(action("keyboard:4").unwrap(), Action::Keyboard { usage: 4 });
        assert_eq!(action("keyboard:b").unwrap(), Action::Keyboard { usage: 5 });
        assert_eq!(
            action("consumer:233").unwrap(),
            Action::Consumer { value: 233 }
        );
        assert_eq!(
            action("mouse:1:2").unwrap(),
            Action::Mouse {
                param1: 1,
                param2: 2
            }
        );
        assert_eq!(action("func:11").unwrap(), Action::Func { value: 11 });
        assert_eq!(
            action("socd:4").unwrap(),
            Action::Socd {
                mode: 4,
                peer: None,
                first: None
            }
        );
        assert_eq!(
            action("socd:1:D").unwrap(),
            Action::Socd {
                mode: 1,
                peer: Some(51),
                first: None
            }
        );
        for spec in ["disabled", "disable", "none", "off", "DISABLED"] {
            assert_eq!(action(spec).unwrap(), Action::disabled());
        }
        assert!(action("bogus:1").is_err());
    }

    #[test]
    fn lighting_modes_parse() {
        assert_eq!(lighting_mode("breathing").unwrap(), 7);
        assert_eq!(lighting_mode("动态呼吸").unwrap(), 7);
        assert_eq!(lighting_mode("0x07").unwrap(), 7);
        assert_eq!(lighting_mode("7").unwrap(), 7);
        assert!(lighting_mode("nope").is_err());
    }

    #[test]
    fn report_rates() {
        assert_eq!(report_rate_value(1000).unwrap(), 3);
        assert!(report_rate_value(8000).is_err());
    }
}
