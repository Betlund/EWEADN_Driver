#!/usr/bin/env python3
"""Generate the application icon set (requires Pillow)."""
from pathlib import Path
from PIL import Image, ImageDraw, ImageFilter

OUT = Path(__file__).resolve().parent.parent / "apps" / "gui" / "src-tauri" / "icons"
SIZE = 512


def lerp(a, b, t):
    return tuple(round(x + (y - x) * t) for x, y in zip(a, b))


def make_background():
    img = Image.new("RGBA", (SIZE, SIZE), (0, 0, 0, 0))
    draw = ImageDraw.Draw(img)
    # Rounded square with a vertical gradient from deep navy to near-black.
    radius = 112
    mask = Image.new("L", (SIZE, SIZE), 0)
    ImageDraw.Draw(mask).rounded_rectangle((0, 0, SIZE, SIZE), radius=radius, fill=255)
    gradient = Image.new("RGB", (SIZE, SIZE))
    top = (24, 28, 44)
    bottom = (10, 12, 20)
    pixels = gradient.load()
    for y in range(SIZE):
        color = lerp(top, bottom, y / (SIZE - 1))
        for x in range(SIZE):
            pixels[x, y] = color
    img.paste(gradient, (0, 0), mask)

    # Accent glow in the top left corner.
    glow = Image.new("RGBA", (SIZE, SIZE), (0, 0, 0, 0))
    gdraw = ImageDraw.Draw(glow)
    gdraw.ellipse((-160, -220, 420, 260), fill=(124, 140, 255, 90))
    glow = glow.filter(ImageFilter.GaussianBlur(90))
    img = Image.alpha_composite(img, glow)
    img.putalpha(mask)
    return img


def draw_keyboard(img):
    draw = ImageDraw.Draw(img)
    # Keyboard body.
    body = (96, 246, 470, 416)
    draw.rounded_rectangle(body, radius=34, fill=(28, 33, 50, 255), outline=(80, 92, 130, 255), width=3)
    # Three rows of keycaps.
    rows = [
        ((118, 272, 448, 306), 9),
        ((118, 316, 448, 350), 9),
        ((118, 360, 448, 394), 9),
    ]
    accent = lerp((124, 140, 255), (86, 208, 255), 0.35)
    for row_index, (box, count) in enumerate(rows):
        x0, y0, x1, y1 = box
        gap = 7
        key_w = (x1 - x0 - gap * (count - 1)) / count
        for index in range(count):
            kx0 = x0 + index * (key_w + gap)
            kx1 = kx0 + key_w
            color = (44, 51, 74, 255)
            outline = (64, 74, 104, 255)
            if (row_index, index) in {(1, 4), (2, 7)}:
                color = (*accent, 255)
                outline = (*lerp(accent, (255, 255, 255), 0.25), 255)
            draw.rounded_rectangle((kx0, y0, kx1, y1), radius=6, fill=color, outline=outline, width=1)
    # Space bar.
    draw.rounded_rectangle((200, 398, 366, 404), radius=3, fill=(60, 70, 98, 255))
    # Small LED dot accent.
    draw.ellipse((440, 120, 464, 144), fill=(*accent, 255))


def main():
    img = make_background()
    draw_keyboard(img)
    OUT.mkdir(parents=True, exist_ok=True)
    sizes = {
        "32x32.png": 32,
        "128x128.png": 128,
        "128x128@2x.png": 256,
        "icon.png": 512,
    }
    for name, size in sizes.items():
        img.resize((size, size), Image.LANCZOS).save(OUT / name)
        print("wrote", OUT / name)
    # Windows .ico is not needed on Linux but Tauri bundles it for Windows builds.
    img.resize((256, 256), Image.LANCZOS).save(OUT / "icon.ico", sizes=[(16, 16), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)])
    print("wrote", OUT / "icon.ico")


if __name__ == "__main__":
    main()
