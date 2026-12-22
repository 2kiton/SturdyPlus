#!/usr/bin/env python3
"""Draws the app icon and saves it as assets/AppIcon.icns (for the Mac) and
assets/AppIcon.ico (for Windows).

Only needed if the default pet picture (assets/pet.png) or the icon's look
changes. Run on a Mac:

    python3 scripts/make_icon.py

The icon is the default pet on a tomato-red rounded square ("pomodoro" is
Italian for tomato). It is drawn once at 1024 pixels, then shrunk for the
smaller sizes each system uses. macOS's own `iconutil` tool packs the Mac's
sizes into one .icns file; the .ico file is put together here. Only Python's
built-in libraries are used.
"""

import struct
import subprocess
import tempfile
import zlib
from pathlib import Path

ASSETS = Path(__file__).parent.parent / "assets"

SIZE = 1024
# Apple's icon layout: the rounded square is 824 of the 1024 pixels, which
# leaves room for the shadow macOS adds around it.
SQUARE = 824
# Windows adds no shadow, so its icons fill more of their space. A small
# gap stays, so the square doesn't touch whatever is next to it.
WINDOWS_SQUARE = 928
# How round the corners are. Higher is squarer; 5 is close to Apple's shape.
ROUNDNESS = 5.0
# How wide the pet is drawn, as a share of the rounded square.
PET_WIDTH = 0.78
# How far below the middle the pet sits, in pixels, leaving room for its
# shadow without looking top-heavy.
PET_DROP = 20

TOP_COLOUR = (240, 84, 66)  # Tomato red, lighter at the top...
BOTTOM_COLOUR = (196, 44, 40)  # ...and darker at the bottom.
# The soft oval shadow under the pet: its colour and darkest opacity.
SHADOW_COLOUR = (110, 20, 20)
SHADOW_STRENGTH = 0.35

# The file names `iconutil` expects, and their sizes in pixels.
ICONSET = {
    "icon_16x16.png": 16,
    "icon_16x16@2x.png": 32,
    "icon_32x32.png": 32,
    "icon_32x32@2x.png": 64,
    "icon_128x128.png": 128,
    "icon_128x128@2x.png": 256,
    "icon_256x256.png": 256,
    "icon_256x256@2x.png": 512,
    "icon_512x512.png": 512,
    "icon_512x512@2x.png": 1024,
}

# The sizes in pixels Windows picks from: small ones for lists and the title
# bar, 256 for large icons in File Explorer.
ICO_SIZES = [16, 24, 32, 48, 64, 256]


# ----- Reading and writing PNG files -----


def read_png(path):
    """Reads an 8-bit RGBA PNG (as saved by most apps) into rows of
    (red, green, blue, alpha) pixels."""
    data = path.read_bytes()
    assert data[:8] == b"\x89PNG\r\n\x1a\n", f"{path} is not a PNG"
    width = height = None
    compressed = b""
    position = 8
    while position < len(data):
        (length,) = struct.unpack(">I", data[position : position + 4])
        kind = data[position + 4 : position + 8]
        body = data[position + 8 : position + 8 + length]
        if kind == b"IHDR":
            width, height, depth, colour, _, _, interlace = struct.unpack(">IIBBBBB", body)
            assert (depth, colour, interlace) == (8, 6, 0), "the PNG must be 8-bit RGBA"
        elif kind == b"IDAT":
            compressed += body
        position += 12 + length

    # Each row starts with a "filter" byte saying how it was squeezed:
    # relative to the pixel to the left, the one above, or a mix.
    raw = zlib.decompress(compressed)
    stride = width * 4
    rows = []
    previous = bytearray(stride)
    for y in range(height):
        start = y * (stride + 1)
        kind = raw[start]
        line = bytearray(raw[start + 1 : start + 1 + stride])
        for i in range(stride):
            left = line[i - 4] if i >= 4 else 0
            up = previous[i]
            up_left = previous[i - 4] if i >= 4 else 0
            if kind == 1:
                line[i] = (line[i] + left) & 255
            elif kind == 2:
                line[i] = (line[i] + up) & 255
            elif kind == 3:
                line[i] = (line[i] + (left + up) // 2) & 255
            elif kind == 4:
                guess = left + up - up_left
                # "Paeth": whichever neighbour is closest to the guess.
                nearest = min(
                    (abs(guess - left), left),
                    (abs(guess - up), up),
                    (abs(guess - up_left), up_left),
                    key=lambda pair: pair[0],
                )[1]
                line[i] = (line[i] + nearest) & 255
        rows.append([tuple(line[x * 4 : x * 4 + 4]) for x in range(width)])
        previous = line
    return rows


def png_bytes(image):
    """Rows of (red, green, blue, alpha) pixels, as the bytes of a PNG file."""

    def chunk(name, data):
        body = name + data
        return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body))

    # Each row starts with its filter type: 0, none.
    lines = b"".join(b"\0" + bytes(v for pixel in row for v in pixel) for row in image)
    header = struct.pack(">IIBBBBB", len(image[0]), len(image), 8, 6, 0, 0, 0)
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", header)
        + chunk(b"IDAT", zlib.compress(lines, 9))
        + chunk(b"IEND", b"")
    )


def write_png(path, image):
    """Saves rows of (red, green, blue, alpha) pixels as a PNG file."""
    path.write_bytes(png_bytes(image))


def write_ico(path, images):
    """Saves square images of different sizes as one Windows .ico file.

    Each size is stored as a PNG, which Windows has understood since Vista.
    The file starts with a short header and one 16-byte entry per size,
    saying where its PNG is.
    """
    pngs = [png_bytes(image) for image in images]
    # Header: two reserved bytes, type 1 (an icon), then how many sizes.
    data = struct.pack("<HHH", 0, 1, len(pngs))
    offset = 6 + 16 * len(pngs)
    for image, png in zip(images, pngs):
        size = len(image)
        # Width and height take one byte each, so 256 is written as 0.
        side = 0 if size == 256 else size
        # Width, height, colour count (0: not a palette), reserved, colour
        # planes, bits per pixel, then the PNG's length and position.
        data += struct.pack("<BBBBHHII", side, side, 0, 0, 1, 32, len(png), offset)
        offset += len(png)
    path.write_bytes(data + b"".join(pngs))


# ----- Drawing -----


def square_coverage(x, y, square):
    """How much of pixel (x, y) is inside the rounded square, `square`
    pixels wide, from 0 to 1.

    Checks 4 points inside the pixel, which smooths the edge.
    """
    half = square / 2
    inside = 0
    for dx, dy in ((0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)):
        u = abs(x + dx - SIZE / 2) / half
        v = abs(y + dy - SIZE / 2) / half
        if u**ROUNDNESS + v**ROUNDNESS <= 1:
            inside += 1
    return inside / 4


def sample(picture, x, y):
    """The picture's colour at a point between pixels, blended from the four
    nearest ones ("bilinear"), so enlarging it looks smooth.

    Returns red, green and blue already multiplied by alpha, so see-through
    pixels don't leave dark fringes.
    """
    height, width = len(picture), len(picture[0])
    x = min(max(x - 0.5, 0), width - 1)
    y = min(max(y - 0.5, 0), height - 1)
    x0, y0 = int(x), int(y)
    x1, y1 = min(x0 + 1, width - 1), min(y0 + 1, height - 1)
    fx, fy = x - x0, y - y0
    total = [0.0, 0.0, 0.0, 0.0]
    for px, py, weight in (
        (x0, y0, (1 - fx) * (1 - fy)),
        (x1, y0, fx * (1 - fy)),
        (x0, y1, (1 - fx) * fy),
        (x1, y1, fx * fy),
    ):
        r, g, b, a = picture[py][px]
        alpha = a / 255 * weight
        total[0] += r * alpha
        total[1] += g * alpha
        total[2] += b * alpha
        total[3] += alpha
    return total


def blend(under, over, alpha):
    """`over` laid on top of `under` at the given opacity."""
    return tuple(u + (o - u) * alpha for u, o in zip(under, over))


def draw_icon(pet, square):
    """The full-size icon, as rows of (red, green, blue, alpha) pixels, with
    a rounded square `square` pixels wide. The pet grows with the square."""
    pet_height, pet_width = len(pet), len(pet[0])
    width = square * PET_WIDTH
    scale = width / pet_width
    height = pet_height * scale
    left = (SIZE - width) / 2
    top = (SIZE - height) / 2 + PET_DROP
    # The shadow: a flat oval under the pet's feet.
    shadow_x, shadow_y = SIZE / 2, top + height * 0.97
    shadow_rx, shadow_ry = width * 0.38, height * 0.07

    image = []
    for y in range(SIZE):
        # Blend from the top colour to the bottom one.
        background = blend(TOP_COLOUR, BOTTOM_COLOUR, y / (SIZE - 1))
        row = []
        for x in range(SIZE):
            coverage = square_coverage(x, y, square)
            if coverage == 0:
                row.append((0, 0, 0, 0))
                continue
            colour = background

            # Darkest in the middle of the oval, fading out at its edge.
            distance = ((x - shadow_x) / shadow_rx) ** 2 + ((y - shadow_y) / shadow_ry) ** 2
            if distance < 1:
                colour = blend(colour, SHADOW_COLOUR, SHADOW_STRENGTH * (1 - distance))

            if left <= x < left + width and top <= y < top + height:
                r, g, b, a = sample(pet, (x + 0.5 - left) / scale, (y + 0.5 - top) / scale)
                if a > 0:
                    # Undo the alpha multiplication from `sample`, then lay
                    # the pet over what is already there.
                    colour = blend(colour, (r / a, g / a, b / a), a)

            row.append((*(round(c) for c in colour), round(255 * coverage)))
        image.append(row)
    return image


def shrink(image, size):
    """Shrinks the icon by averaging blocks of pixels, so edges stay smooth.

    Colours are weighted by how opaque they are, so the see-through corners
    don't darken the edge. Sizes that don't divide 1024 evenly, such as 48,
    use blocks of slightly different sizes (21 or 22 pixels for 48).
    """
    block = len(image) / size

    def edges(i):
        """The first and last-plus-one source pixel of block `i`."""
        return round(i * block), round((i + 1) * block)

    result = []
    for y in range(size):
        top, bottom = edges(y)
        row = []
        for x in range(size):
            left, right = edges(x)
            totals = [0, 0, 0, 0]
            for py in range(top, bottom):
                for r, g, b, a in image[py][left:right]:
                    totals[0] += r * a
                    totals[1] += g * a
                    totals[2] += b * a
                    totals[3] += a
            alpha = totals[3]
            if alpha == 0:
                row.append((0, 0, 0, 0))
            else:
                colour = (round(totals[i] / alpha) for i in range(3))
                pixels = (bottom - top) * (right - left)
                row.append((*colour, round(alpha / pixels)))
        result.append(row)
    return result


if __name__ == "__main__":
    pet = read_png(ASSETS / "pet.png")

    # The Mac's icon. The separate sizes go in a temporary folder, which is
    # deleted afterwards even if something fails. Only the .icns file is kept.
    target = ASSETS / "AppIcon.icns"
    full = draw_icon(pet, SQUARE)
    with tempfile.TemporaryDirectory() as temporary:
        iconset = Path(temporary) / "AppIcon.iconset"
        iconset.mkdir()
        for name, size in ICONSET.items():
            write_png(iconset / name, full if size == SIZE else shrink(full, size))
        subprocess.run(["iconutil", "-c", "icns", str(iconset), "-o", str(target)], check=True)
    print(f"Saved {target}")

    # The Windows icon, built into Sturdy+.exe by build.rs.
    target = ASSETS / "AppIcon.ico"
    full = draw_icon(pet, WINDOWS_SQUARE)
    write_ico(target, [shrink(full, size) for size in ICO_SIZES])
    print(f"Saved {target}")
