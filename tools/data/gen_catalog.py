#!/usr/bin/env python3
"""Generate the checked-in key-map and action catalog JSON files.

The EWEADN X87 (Huafenda ``huafenda87``) protocol has no public documentation.
The data used here was recovered by reverse engineering the vendor WebHID
client (see the sibling ``前行者键盘驱动逆向`` project).  It is distilled into
two JSON files which are embedded into ``eweadn-proto`` at compile time:

    crates/eweadn-proto/data/keymap.json
        Physical TKL-87 layout (slot, HID usage, geometry) and the factory
        default key table.
    crates/eweadn-proto/data/actions.json
        Catalog of assignable actions (keyboard/consumer/mouse/function/SOCD),
        lighting modes and other UI metadata.

Usage (requires the two intermediate JSONs produced by the reverse-engineering
analysis, kept out of this repository for licensing reasons):

    python3 tools/data/gen_catalog.py \
        --tables  /path/to/tables.json \
        --layout  /path/to/layout87.json \
        --outdir  crates/eweadn-proto/data

``tables.json`` is a dump of the vendor SDK tables (KEYCODE_MAP_HFD,
KEYBOARD_EXTEND_MAP_HFD, MOUSE_MAP_HFD, CONSUMER_MAP_HFD, FUNC_MAP_HFD,
KEYCODE_MAP_HFD_LAYOUT); ``layout87.json`` is the resolved physical layout of
the 87-key TKL board.  See ``tools/data/README.md`` for the extraction steps.
"""

from __future__ import annotations

import argparse
import json
from pathlib import Path

# ---------------------------------------------------------------------------
# Physical TKL-87 geometry (standard ANSI TKL, 1u = one 19.05 mm key cap).
#
# Every entry: (slot, usage, label, sublabel, x, width, row)
#   slot     - index inside the firmware's 128-slot key table
#   usage    - USB HID keyboard usage ID (factory default action)
#   label    - primary key cap legend
#   sublabel - shifted legend, or None
#   x, width - geometry in key units, row 0 is the F-row
#
# Slot numbers come from the vendor's KEYCODE_MAP_HFD keyIndex column; they are
# *not* sequential - do not renumber them.
# ---------------------------------------------------------------------------
KEYS: list[tuple[int, int, str, str | None, float, float, int]] = [
    # row 0: F-row + system keys
    (0, 41, "Esc", None, 0.0, 1.0, 0),
    (1, 58, "F1", None, 2.0, 1.0, 0),
    (2, 59, "F2", None, 3.0, 1.0, 0),
    (3, 60, "F3", None, 4.0, 1.0, 0),
    (4, 61, "F4", None, 5.0, 1.0, 0),
    (5, 62, "F5", None, 6.5, 1.0, 0),
    (6, 63, "F6", None, 7.5, 1.0, 0),
    (7, 64, "F7", None, 8.5, 1.0, 0),
    (8, 65, "F8", None, 9.5, 1.0, 0),
    (9, 66, "F9", None, 11.0, 1.0, 0),
    (10, 67, "F10", None, 12.0, 1.0, 0),
    (11, 68, "F11", None, 13.0, 1.0, 0),
    (12, 69, "F12", None, 14.0, 1.0, 0),
    (99, 70, "PrtSc", None, 15.25, 1.0, 0),
    (100, 71, "ScrLk", None, 16.25, 1.0, 0),
    (102, 72, "Pause", None, 17.25, 1.0, 0),
    # row 1: number row + nav
    (16, 53, "`", "~", 0.0, 1.0, 1),
    (17, 30, "1", "!", 1.0, 1.0, 1),
    (18, 31, "2", "@", 2.0, 1.0, 1),
    (19, 32, "3", "#", 3.0, 1.0, 1),
    (20, 33, "4", "$", 4.0, 1.0, 1),
    (21, 34, "5", "%", 5.0, 1.0, 1),
    (22, 35, "6", "^", 6.0, 1.0, 1),
    (23, 36, "7", "&", 7.0, 1.0, 1),
    (24, 37, "8", "*", 8.0, 1.0, 1),
    (25, 38, "9", "(", 9.0, 1.0, 1),
    (26, 39, "0", ")", 10.0, 1.0, 1),
    (27, 45, "-", "_", 11.0, 1.0, 1),
    (28, 46, "=", "+", 12.0, 1.0, 1),
    (92, 42, "Backspace", None, 13.0, 2.0, 1),
    (103, 73, "Insert", None, 15.25, 1.0, 1),
    (104, 74, "Home", None, 16.25, 1.0, 1),
    (105, 75, "PgUp", None, 17.25, 1.0, 1),
    # row 2: QWERTY row + nav
    (32, 43, "Tab", None, 0.0, 1.5, 2),
    (33, 20, "Q", None, 1.5, 1.0, 2),
    (34, 26, "W", None, 2.5, 1.0, 2),
    (35, 8, "E", None, 3.5, 1.0, 2),
    (36, 21, "R", None, 4.5, 1.0, 2),
    (37, 23, "T", None, 5.5, 1.0, 2),
    (38, 28, "Y", None, 6.5, 1.0, 2),
    (39, 24, "U", None, 7.5, 1.0, 2),
    (40, 12, "I", None, 8.5, 1.0, 2),
    (41, 18, "O", None, 9.5, 1.0, 2),
    (42, 19, "P", None, 10.5, 1.0, 2),
    (43, 47, "[", "{", 11.5, 1.0, 2),
    (44, 48, "]", "}", 12.5, 1.0, 2),
    (60, 49, "\\", "|", 13.5, 1.5, 2),
    (106, 76, "Delete", None, 15.25, 1.0, 2),
    (107, 77, "End", None, 16.25, 1.0, 2),
    (108, 78, "PgDn", None, 17.25, 1.0, 2),
    # row 3: home row
    (48, 57, "Caps", None, 0.0, 1.75, 3),
    (49, 4, "A", None, 1.75, 1.0, 3),
    (50, 22, "S", None, 2.75, 1.0, 3),
    (51, 7, "D", None, 3.75, 1.0, 3),
    (52, 9, "F", None, 4.75, 1.0, 3),
    (53, 10, "G", None, 5.75, 1.0, 3),
    (54, 11, "H", None, 6.75, 1.0, 3),
    (55, 13, "J", None, 7.75, 1.0, 3),
    (56, 14, "K", None, 8.75, 1.0, 3),
    (57, 15, "L", None, 9.75, 1.0, 3),
    (58, 51, ";", ":", 10.75, 1.0, 3),
    (59, 52, "'", '"', 11.75, 1.0, 3),
    (76, 40, "Enter", None, 12.75, 2.25, 3),
    # row 4: bottom letter row + up arrow
    (64, 225, "Shift", None, 0.0, 2.25, 4),
    (65, 29, "Z", None, 2.25, 1.0, 4),
    (66, 27, "X", None, 3.25, 1.0, 4),
    (67, 6, "C", None, 4.25, 1.0, 4),
    (68, 25, "V", None, 5.25, 1.0, 4),
    (69, 5, "B", None, 6.25, 1.0, 4),
    (70, 17, "N", None, 7.25, 1.0, 4),
    (71, 16, "M", None, 8.25, 1.0, 4),
    (72, 54, ",", "<", 9.25, 1.0, 4),
    (73, 55, ".", ">", 10.25, 1.0, 4),
    (74, 56, "/", "?", 11.25, 1.0, 4),
    (75, 229, "Shift", None, 12.25, 2.75, 4),
    (90, 82, "\u2191", None, 16.25, 1.0, 4),
    # row 5: bottom row + arrows
    (80, 224, "Ctrl", None, 0.0, 1.25, 5),
    (81, 227, "Win", None, 1.25, 1.25, 5),
    (82, 226, "Alt", None, 2.5, 1.25, 5),
    (83, 44, "", None, 3.75, 6.25, 5),
    (84, 230, "Alt", None, 10.0, 1.25, 5),
    (85, 61697, "Fn", None, 11.25, 1.25, 5),
    (86, 101, "Menu", None, 12.5, 1.25, 5),
    (87, 228, "Ctrl", None, 13.75, 1.25, 5),
    (88, 80, "\u2190", None, 15.25, 1.0, 5),
    (89, 81, "\u2193", None, 16.25, 1.0, 5),
    (91, 79, "\u2192", None, 17.25, 1.0, 5),
]

# The Fn key is fixed by the firmware on the classic X87: it cannot be remapped.
FIXED_SLOTS = [85]
# Firmware sends usage 0xAF (175) for the Fn key instead of the synthetic 61697.
FN_DEFAULT_PARAM2 = 175

TOTAL_WIDTH = 18.25
SLOT_COUNT = 128

# ---------------------------------------------------------------------------
# Standard USB HID keyboard usages (Keyboard/Keypad page 0x07).
# Only well-defined usages are listed; labels are physical key cap legends.
# ---------------------------------------------------------------------------
HID_KEYBOARD: list[tuple[int, str, str, str]] = [
    # usage, label, group, description (Chinese)
    (0x04, "A", "letters", "字母 A"), (0x05, "B", "letters", "字母 B"),
    (0x06, "C", "letters", "字母 C"), (0x07, "D", "letters", "字母 D"),
    (0x08, "E", "letters", "字母 E"), (0x09, "F", "letters", "字母 F"),
    (0x0A, "G", "letters", "字母 G"), (0x0B, "H", "letters", "字母 H"),
    (0x0C, "I", "letters", "字母 I"), (0x0D, "J", "letters", "字母 J"),
    (0x0E, "K", "letters", "字母 K"), (0x0F, "L", "letters", "字母 L"),
    (0x10, "M", "letters", "字母 M"), (0x11, "N", "letters", "字母 N"),
    (0x12, "O", "letters", "字母 O"), (0x13, "P", "letters", "字母 P"),
    (0x14, "Q", "letters", "字母 Q"), (0x15, "R", "letters", "字母 R"),
    (0x16, "S", "letters", "字母 S"), (0x17, "T", "letters", "字母 T"),
    (0x18, "U", "letters", "字母 U"), (0x19, "V", "letters", "字母 V"),
    (0x1A, "W", "letters", "字母 W"), (0x1B, "X", "letters", "字母 X"),
    (0x1C, "Y", "letters", "字母 Y"), (0x1D, "Z", "letters", "字母 Z"),
    (0x1E, "1", "digits", "数字 1 / !"), (0x1F, "2", "digits", "数字 2 / @"),
    (0x20, "3", "digits", "数字 3 / #"), (0x21, "4", "digits", "数字 4 / $"),
    (0x22, "5", "digits", "数字 5 / %"), (0x23, "6", "digits", "数字 6 / ^"),
    (0x24, "7", "digits", "数字 7 / &"), (0x25, "8", "digits", "数字 8 / *"),
    (0x26, "9", "digits", "数字 9 / ("), (0x27, "0", "digits", "数字 0 / )"),
    (0x28, "Enter", "control", "回车"),
    (0x29, "Esc", "control", "退出"),
    (0x2A, "Backspace", "control", "退格"),
    (0x2B, "Tab", "control", "制表符"),
    (0x2C, "Space", "control", "空格"),
    (0x2D, "-", "symbols", "减号 / 下划线"),
    (0x2E, "=", "symbols", "等号 / 加号"),
    (0x2F, "[", "symbols", "左方括号 / 左花括号"),
    (0x30, "]", "symbols", "右方括号 / 右花括号"),
    (0x31, "\\", "symbols", "反斜杠 / 竖线"),
    (0x32, "Non-US #", "symbols", "非美式 # / ~"),
    (0x33, ";", "symbols", "分号 / 冒号"),
    (0x34, "'", "symbols", "单引号 / 双引号"),
    (0x35, "`", "symbols", "反引号 / 波浪号"),
    (0x36, ",", "symbols", "逗号 / 小于号"),
    (0x37, ".", "symbols", "句号 / 大于号"),
    (0x38, "/", "symbols", "斜杠 / 问号"),
    (0x39, "CapsLock", "control", "大写锁定"),
    (0x3A, "F1", "function", "功能键 F1"), (0x3B, "F2", "function", "功能键 F2"),
    (0x3C, "F3", "function", "功能键 F3"), (0x3D, "F4", "function", "功能键 F4"),
    (0x3E, "F5", "function", "功能键 F5"), (0x3F, "F6", "function", "功能键 F6"),
    (0x40, "F7", "function", "功能键 F7"), (0x41, "F8", "function", "功能键 F8"),
    (0x42, "F9", "function", "功能键 F9"), (0x43, "F10", "function", "功能键 F10"),
    (0x44, "F11", "function", "功能键 F11"), (0x45, "F12", "function", "功能键 F12"),
    (0x46, "PrtSc", "control", "打印屏幕"),
    (0x47, "ScrLk", "control", "滚动锁定"),
    (0x48, "Pause", "control", "暂停"),
    (0x49, "Insert", "navigation", "插入"),
    (0x4A, "Home", "navigation", "Home"),
    (0x4B, "PgUp", "navigation", "向上翻页"),
    (0x4C, "Delete", "navigation", "删除"),
    (0x4D, "End", "navigation", "End"),
    (0x4E, "PgDn", "navigation", "向下翻页"),
    (0x4F, "Right", "navigation", "方向键 右"),
    (0x50, "Left", "navigation", "方向键 左"),
    (0x51, "Down", "navigation", "方向键 下"),
    (0x52, "Up", "navigation", "方向键 上"),
    (0x53, "NumLock", "numpad", "数字锁定"),
    (0x54, "Numpad /", "numpad", "小键盘 /"),
    (0x55, "Numpad *", "numpad", "小键盘 *"),
    (0x56, "Numpad -", "numpad", "小键盘 -"),
    (0x57, "Numpad +", "numpad", "小键盘 +"),
    (0x58, "Numpad Enter", "numpad", "小键盘回车"),
    (0x59, "Numpad 1", "numpad", "小键盘 1"),
    (0x5A, "Numpad 2", "numpad", "小键盘 2"),
    (0x5B, "Numpad 3", "numpad", "小键盘 3"),
    (0x5C, "Numpad 4", "numpad", "小键盘 4"),
    (0x5D, "Numpad 5", "numpad", "小键盘 5"),
    (0x5E, "Numpad 6", "numpad", "小键盘 6"),
    (0x5F, "Numpad 7", "numpad", "小键盘 7"),
    (0x60, "Numpad 8", "numpad", "小键盘 8"),
    (0x61, "Numpad 9", "numpad", "小键盘 9"),
    (0x62, "Numpad 0", "numpad", "小键盘 0"),
    (0x63, "Numpad .", "numpad", "小键盘 ."),
    (0x64, "Non-US \\", "symbols", "非美式反斜杠"),
    (0x65, "Menu", "control", "菜单键"),
    (0x66, "Power", "system", "电源"),
    (0x67, "Numpad =", "numpad", "小键盘 ="),
    (0x68, "F13", "function", "功能键 F13"), (0x69, "F14", "function", "功能键 F14"),
    # The vendor map repurposes HID usage 0x6B: selecting "⊠ 禁用按键" sends
    # pageType 2 / usage 0x6B, which the firmware treats as a no-op key.
    (0x6A, "F15", "function", "功能键 F15"),
    (0x6B, "禁用按键", "control", "屏蔽该按键，不输出任何按键信号"),
    (0x6C, "F17", "function", "功能键 F17"), (0x6D, "F18", "function", "功能键 F18"),
    (0x6E, "F19", "function", "功能键 F19"), (0x6F, "F20", "function", "功能键 F20"),
    (0x70, "F21", "function", "功能键 F21"), (0x71, "F22", "function", "功能键 F22"),
    (0x72, "F23", "function", "功能键 F23"), (0x73, "F24", "function", "功能键 F24"),
    (0xE0, "LeftCtrl", "modifier", "左 Ctrl"),
    (0xE1, "LeftShift", "modifier", "左 Shift"),
    (0xE2, "LeftAlt", "modifier", "左 Alt"),
    (0xE3, "LeftGUI", "modifier", "左 Win / Command"),
    (0xE4, "RightCtrl", "modifier", "右 Ctrl"),
    (0xE5, "RightShift", "modifier", "右 Shift"),
    (0xE6, "RightAlt", "modifier", "右 Alt / AltGr"),
    (0xE7, "RightGUI", "modifier", "右 Win / Command"),
]

LIGHTING_MODES = [
    # mode, id, name (Chinese), supports_color, supports_speed, direction, preview
    (0x00, "off", "关闭", False, False, "none", "off"),
    (0x01, "solid", "常亮", True, False, "none", "solid"),
    (0x02, "press-light", "单点亮", True, True, "none", "press"),
    (0x03, "release-off", "单熄灭", True, True, "none", "release"),
    (0x04, "starry", "繁星点点", True, True, "none", "starry"),
    (0x05, "snow", "漫天飞雪", True, True, "none", "snow"),
    (0x06, "blossom", "百花争艳", False, True, "none", "blossom"),
    (0x07, "breathing", "动态呼吸", True, True, "none", "breathing"),
    (0x08, "spectrum", "光谱循环", False, True, "none", "spectrum"),
    (0x09, "spring", "彩泉涌动", True, True, "none", "spring"),
    (0x0A, "colorful", "多彩纵横", True, True, "2_3", "colorful"),
    (0x0B, "wave", "随波逐流", True, True, "0_1", "wave"),
    (0x0C, "peak-turn", "峰回路转", True, True, "0_1", "peak"),
    (0x0D, "instant", "一触即发", True, True, "none", "instant"),
    (0x0E, "double-hit", "一石二鸟", True, True, "none", "double"),
    (0x0F, "ripple", "涟漪扩散", True, True, "none", "ripple"),
    (0x10, "flow", "川流不息", True, True, "0_1", "flow"),
    (0x11, "mountain", "重峦叠嶂", True, True, "none", "mountain"),
    (0x12, "rain", "雨打芭蕉", True, True, "0_1", "rain"),
    (0x13, "shuttle", "斑斓穿梭", True, True, "none", "shuttle"),
    (0x80, "custom", "自定义", False, False, "none", "custom"),
    (0xFE, "heartbeat", "心动时刻", True, True, "none", "heartbeat"),
]

KEYBOARD_GROUPS = {
    "letters": "字母",
    "digits": "数字",
    "symbols": "符号",
    "control": "控制键",
    "function": "功能键",
    "navigation": "导航键",
    "numpad": "小键盘",
    "modifier": "修饰键",
    "system": "系统键",
}

FUNC_GROUPS = {
    "lighting": "灯效控制",
    "media": "媒体控制",
    "system": "系统操作",
    "browser": "浏览器",
    "wireless": "无线与连接",
    "keyboard": "键盘功能",
    "macro": "组合快捷键",
    "other": "其他功能",
}


def classify_func(name: str, desc: str) -> str:
    text = f"{name}{desc}"
    if any(k in text for k in ("灯光", "灯效", "侧灯", "亮度", "速度", "色")):
        return "lighting"
    if any(k in text for k in ("音量", "播放", "暂停", "媒体", "上一首", "下一首", "停止", "静音")):
        return "media"
    if any(k in text for k in ("蓝牙", "无线", "回连", "2.4", "配对", "通道", "电量")):
        return "wireless"
    if any(k in text for k in ("浏览器", "主页", "刷新", "前进", "后退", "收藏", "搜索")):
        return "browser"
    if any(k in text for k in ("WIN", "MAC", "恢复出厂", "锁定", "系统", "计算器", "我的电脑", "邮箱", "任务", "切换")):
        return "system"
    if "+" in text:
        return "macro"
    if any(k in text for k in ("键", "Fn", "区")):
        return "keyboard"
    return "other"


def load_json(path: Path):
    with path.open(encoding="utf-8") as fh:
        return json.load(fh)


def build_keymap(layout87: list[list[dict | None]]) -> dict:
    """Validate the hand-written geometry against the recovered vendor layout."""
    vendor_slots = {
        cell["keyIndex"]: cell["code"]
        for row in layout87
        for cell in row
        if cell and "keyIndex" in cell
    }
    geometry_slots = {key[0] for key in KEYS}
    if geometry_slots != set(vendor_slots):
        missing = sorted(set(vendor_slots) - geometry_slots)
        extra = sorted(geometry_slots - set(vendor_slots))
        raise SystemExit(f"slot mismatch: missing={missing} extra={extra}")

    keys = []
    for slot, usage, label, sub, x, width, row in KEYS:
        vendor_code = vendor_slots[slot]
        if vendor_code != usage and slot != 85:
            raise SystemExit(
                f"slot {slot}: geometry usage {usage} != vendor keycode {vendor_code}"
            )
        default_param2 = FN_DEFAULT_PARAM2 if slot == 85 else usage
        keys.append(
            {
                "slot": slot,
                "usage": usage,
                "label": label,
                "sub": sub,
                "x": x,
                "w": width,
                "row": row,
                "default": {"page_type": 2, "param1": 0, "param2": default_param2, "param3": 0},
            }
        )

    rows = []
    for row_index in range(6):
        rows.append({"index": row_index, "keys": [k for k in keys if k["row"] == row_index]})

    return {
        "schema": 1,
        "layout": "tkl87",
        "device": {
            "name": "EWEADN X87",
            "keyboard_type": "huafenda87",
            "vendor_id": 0x0C45,
            "product_ids": [0x8006, 0xFEFE],
            "slot_count": SLOT_COUNT,
            "key_count": len(keys),
        },
        "total_width": TOTAL_WIDTH,
        "rows": rows,
        "fixed_slots": FIXED_SLOTS,
    }


def build_actions(tables: dict) -> dict:
    keyboard = [
        {
            "usage": usage,
            "label": label,
            "group": group,
            "desc": desc,
        }
        for usage, label, group, desc in HID_KEYBOARD
    ]

    consumer = []
    for entry in tables["CONSUMER_MAP_HFD"]:
        value = entry["value16"]
        consumer.append(
            {
                "value": value,
                "label": entry["name"],
                "desc": entry.get("desc", ""),
                "param1": value & 0xFF,
                "param2": value >> 8,
            }
        )

    mouse = []
    for entry in tables["MOUSE_MAP_HFD"]:
        mouse.append(
            {
                "param1": entry["valuePar1"],
                "param2": entry["valuePar2"],
                "label": entry["name"],
                "desc": entry.get("desc", ""),
            }
        )

    func = []
    for entry in tables["FUNC_MAP_HFD"]:
        value = entry["value16"]
        name = entry["name"]
        desc = entry.get("desc", "")
        func.append(
            {
                "value": value,
                "label": name,
                "desc": desc,
                "group": classify_func(name, desc),
            }
        )

    socd = [
        {"value": 1, "label": "第 1 键优先", "desc": "同时按下时，配对中的第 1 个按键始终优先"},
        {"value": 2, "label": "第 2 键优先", "desc": "同时按下时，配对中的第 2 个按键始终优先"},
        {"value": 3, "label": "后击优先", "desc": "同时按下时，以后按下的按键为准"},
        {"value": 4, "label": "中立", "desc": "同时按下时全部释放"},
    ]

    lighting = [
        {
            "mode": mode,
            "id": mode_id,
            "name": name,
            "supports_color": color,
            "supports_speed": speed,
            "direction": direction,
            "preview": preview,
        }
        for mode, mode_id, name, color, speed, direction, preview in LIGHTING_MODES
    ]

    return {
        "schema": 1,
        "keyboard_groups": KEYBOARD_GROUPS,
        "func_groups": FUNC_GROUPS,
        "keyboard": keyboard,
        "consumer": consumer,
        "mouse": mouse,
        "func": func,
        "socd": socd,
        "lighting_modes": lighting,
        "polling_rates": [
            {"value": 0, "hz": 125},
            {"value": 1, "hz": 250},
            {"value": 2, "hz": 500},
            {"value": 3, "hz": 1000},
        ],
        "system_modes": [
            {"value": 0, "label": "Windows"},
            {"value": 1, "label": "macOS"},
        ],
        "work_modes": [
            {"value": 0, "label": "USB 有线"},
            {"value": 1, "label": "蓝牙"},
            {"value": 2, "label": "2.4G 无线"},
        ],
        "charge_status": [
            {"value": 0, "label": "未充电"},
            {"value": 1, "label": "充电中"},
            {"value": 2, "label": "已充满"},
        ],
        "sleep_time_range": {"min": 0, "max": 30, "unit": "min"},
        "debounce_range": {"min": 1, "max": 5},
        "brightness_range": {"min": 1, "max": 5},
        "speed_range": {"min": 1, "max": 5},
    }


def write_json(path: Path, value: dict) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    text = json.dumps(value, ensure_ascii=False, separators=(",", ":"), sort_keys=False)
    with path.open("w", encoding="utf-8") as fh:
        fh.write(text)
        fh.write("\n")


def layout_from_existing(path: Path) -> list[list[dict]]:
    existing = load_json(path)
    return [
        [{"keyIndex": k["slot"], "code": k["usage"]} for k in row["keys"]]
        for row in existing["rows"]
    ]


def tables_from_existing(path: Path) -> dict:
    existing = load_json(path)
    return {
        "CONSUMER_MAP_HFD": [
            {"value16": item["value"], "name": item["label"], "desc": item.get("desc", "")}
            for item in existing["consumer"]
        ],
        "MOUSE_MAP_HFD": [
            {
                "valuePar1": item["param1"],
                "valuePar2": item["param2"],
                "name": item["label"],
                "desc": item.get("desc", ""),
            }
            for item in existing["mouse"]
        ],
        "FUNC_MAP_HFD": [
            {"value16": item["value"], "name": item["label"], "desc": item.get("desc", "")}
            for item in existing["func"]
        ],
    }


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--tables", type=Path, help="vendor SDK tables JSON dump (defaults to checked-in actions.json)")
    parser.add_argument("--layout", type=Path, help="resolved huafenda87 layout JSON (defaults to checked-in keymap.json)")
    parser.add_argument("--outdir", default=Path("crates/eweadn-proto/data"), type=Path)
    args = parser.parse_args()

    tables = load_json(args.tables) if args.tables else tables_from_existing(args.outdir / "actions.json")
    layout87 = load_json(args.layout) if args.layout else layout_from_existing(args.outdir / "keymap.json")

    keymap = build_keymap(layout87)
    actions = build_actions(tables)

    write_json(args.outdir / "keymap.json", keymap)
    write_json(args.outdir / "actions.json", actions)
    print(
        f"wrote {args.outdir/'keymap.json'} ({len(KEYS)} keys, {len(keymap['rows'])} rows) and "
        f"{args.outdir/'actions.json'} "
        f"({len(actions['keyboard'])} keyboard/{len(actions['consumer'])} consumer/"
        f"{len(actions['mouse'])} mouse/{len(actions['func'])} func actions)"
    )


if __name__ == "__main__":
    main()
