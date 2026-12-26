#!/usr/bin/env python3
"""Diagnose how the X87 Menu key reaches Linux evdev.

Run this on the desktop (as the user who owns the keyboard), press Menu, and
send the output.  It only reads input events and queries EVIOCGKEYCODE; it does
not modify any key mappings.

Usage:
    /usr/bin/python3 scripts/menu-probe.py
    (press Menu, then Ctrl+C)
"""

import fcntl
import glob
import os
import select
import struct
import sys

EVIOCGKEYCODE = 0x80084504  # _IOR('E', 0x04, unsigned int[2])
EV_SYN = 0
EV_KEY = 1
EV_MSC = 4
MSC_SCAN = 4
KEY_COMPOSE = 127
KEY_MENU = 139
KEY_UNKNOWN = 240

EVENT = struct.Struct("@llHHi")


def read_text(path: str) -> str:
    try:
        with open(path, "r", encoding="utf-8", errors="replace") as fh:
            return fh.read().strip()
    except OSError:
        return ""


def x87_nodes():
    nodes = []
    for event_dir in sorted(glob.glob("/sys/class/input/event*")):
        name = read_text(os.path.join(event_dir, "device", "name"))
        if "x87" not in name.lower():
            continue
        dev = os.path.join(event_dir, "device")
        vendor = read_text(os.path.join(dev, "id", "vendor"))
        product = read_text(os.path.join(dev, "id", "product"))
        nodes.append((event_dir, name, vendor, product))
    return nodes


def get_keycode(fd: int, scancode: int):
    try:
        buf = fcntl.ioctl(fd, EVIOCGKEYCODE, struct.pack("II", scancode, 0), True)
        _sc, keycode = struct.unpack("II", buf)
        return keycode
    except OSError:
        return None


def describe_keycode(code: int) -> str:
    names = {0: "KEY_RESERVED", 127: "KEY_COMPOSE", 139: "KEY_MENU", 240: "KEY_UNKNOWN"}
    return f"{names.get(code, '?')}({code})"


def main() -> int:
    nodes = x87_nodes()
    if not nodes:
        print("未找到名称含 X87 的输入事件节点")
        return 1
    print("X87 evdev 节点:")
    for event_dir, name, vendor, product in nodes:
        print(f"  {os.path.basename(event_dir)}  {name!r}  {vendor}:{product}")

    fds = {}
    print("\n当前 Menu scancode 映射（0x70065 / 0x65）:")
    for event_dir, name, _vendor, _product in nodes:
        path = os.path.join("/dev/input", os.path.basename(event_dir))
        try:
            fd = os.open(path, os.O_RDONLY | os.O_NONBLOCK)
        except OSError as error:
            print(f"  {path}: 打开失败 {error}")
            continue
        fds[fd] = (os.path.basename(event_dir), name)
        values = [get_keycode(fd, sc) for sc in (0x70065, 0x65)]
        print(
            f"  {os.path.basename(event_dir)} {name!r}: "
            f"0x70065 -> {describe_keycode(values[0]) if values[0] is not None else 'n/a'}, "
            f"0x65 -> {describe_keycode(values[1]) if values[1] is not None else 'n/a'}"
        )

    if not fds:
        return 1
    print("\n请按一下 Menu 键（3 秒内），随后会自动退出...")
    sys.stdout.flush()
    try:
        while True:
            ready, _, _ = select.select(list(fds), [], [], 3.0)
            if not ready:
                print("（3 秒内没有收到事件）")
                break
            for fd in ready:
                try:
                    data = os.read(fd, EVENT.size * 16)
                except BlockingIOError:
                    continue
                node, name = fds[fd]
                offset = 0
                while offset + EVENT.size <= len(data):
                    _sec, _usec, etype, code, value = EVENT.unpack_from(data, offset)
                    offset += EVENT.size
                    if etype == EV_MSC and code == MSC_SCAN:
                        print(f"  {node} {name!r} MSC_SCAN=0x{value:x}")
                    elif etype == EV_KEY:
                        print(
                            f"  {node} {name!r} KEY code={code} "
                            f"({describe_keycode(code)}) value={value}"
                        )
                    elif etype == EV_SYN:
                        continue
    except KeyboardInterrupt:
        pass
    finally:
        for fd in fds:
            os.close(fd)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
