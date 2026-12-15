#!/usr/bin/env python3
"""Deterministic Windows 11 Fluent 2 app icon generator for NoteZero.

Generates:
  - assets/notezero.svg  (clean scalable vector master)
  - assets/notezero.ico  (multi-resolution PNG-compressed RGBA ICO:
                          16x16, 24x24, 32x32, 48x48, 256x256)

Design language:
  Native Windows 11 Fluent 2 document sheet with soft neutral gradient surface,
  crisp Fluent Blue (#0067C0 / #005FB8) folded corner, bold Fluent Blue heading
  accent bar, structured Markdown outline lines, and a geometric "0" badge mark
  representing NoteZero's zero-bloat philosophy.
"""

from __future__ import annotations

import io
import pathlib
import struct
from typing import Iterable

from PIL import Image, ImageDraw

ROOT = pathlib.Path(__file__).resolve().parent.parent
ASSETS_DIR = ROOT / "assets"
ICO_PATH = ASSETS_DIR / "notezero.ico"
SVG_PATH = ASSETS_DIR / "notezero.svg"
ICON_SIZES = (16, 24, 32, 48, 256)

# Windows 11 Fluent 2 palette
FLUENT_BLUE = (0, 103, 192, 255)  # #0067C0
FLUENT_BLUE_DARK = (0, 95, 184, 255)  # #005FB8
FLUENT_BLUE_LIGHT = (43, 136, 216, 255)  # #2B88D8
SHEET_TOP = (252, 253, 255, 255)  # #FCFDFF
SHEET_BOTTOM = (236, 242, 249, 255)  # #ECF2F9
SHEET_BORDER = (182, 198, 217, 255)  # #B6C6D9
SHADOW_COLOR = (15, 23, 42, 42)  # subtle ambient drop shadow
LINE_DARK = (71, 85, 105, 255)  # #475569
LINE_MUTED = (124, 142, 166, 255)  # #7C8EA6
FOLD_SHADOW = (0, 74, 148, 46)


def _lerp_color(
    c1: tuple[int, int, int, int],
    c2: tuple[int, int, int, int],
    t: float,
) -> tuple[int, int, int, int]:
    return (
        int(round(c1[0] + (c2[0] - c1[0]) * t)),
        int(round(c1[1] + (c2[1] - c1[1]) * t)),
        int(round(c1[2] + (c2[2] - c1[2]) * t)),
        int(round(c1[3] + (c2[3] - c1[3]) * t)),
    )


def _sheet_polygon_mask(
    size: int,
    left: float,
    top: float,
    right: float,
    bottom: float,
    radius: float,
    fold: float,
) -> Image.Image:
    """Builds an anti-aliased mask for a rounded document sheet with top-right fold."""
    mask = Image.new("L", (size, size), 0)
    draw = ImageDraw.Draw(mask)
    draw.rounded_rectangle(
        (left, top, right, bottom),
        radius=radius,
        fill=255,
    )
    # Cut off the top-right triangle for the dog-ear fold.
    cut_poly = [
        (right - fold, top - 2),
        (right + 2, top - 2),
        (right + 2, top + fold),
    ]
    draw.polygon(cut_poly, fill=0)
    return mask


def render_icon_frame(target_size: int) -> Image.Image:
    """Renders a single anti-aliased RGBA icon frame tuned for `target_size`."""
    scale = 4 if target_size >= 48 else 8
    s = target_size * scale
    img = Image.new("RGBA", (s, s), (0, 0, 0, 0))

    # Geometry normalized to canvas size `s`
    left = s * 0.125
    right = s * 0.875
    top = s * 0.0625
    bottom = s * 0.9375
    radius = s * 0.095
    fold = s * 0.245

    # 1. Soft drop shadow (skip overly faint shadow at 16px so silhouette stays crisp)
    if target_size >= 24:
        shadow_offset_y = s * 0.028
        shadow_mask = _sheet_polygon_mask(
            s,
            left,
            top + shadow_offset_y,
            right,
            bottom + shadow_offset_y,
            radius,
            fold,
        )
        shadow_layer = Image.new("RGBA", (s, s), SHADOW_COLOR)
        img.paste(shadow_layer, (0, 0), shadow_mask)

    # 2. Document sheet with subtle vertical Fluent gradient
    sheet_mask = _sheet_polygon_mask(s, left, top, right, bottom, radius, fold)
    gradient = Image.new("RGBA", (s, s), (0, 0, 0, 0))
    gdraw = ImageDraw.Draw(gradient)
    y_start = int(top)
    y_end = max(y_start + 1, int(bottom))
    for y in range(y_start, y_end + 1):
        t = (y - y_start) / (y_end - y_start)
        color = _lerp_color(SHEET_TOP, SHEET_BOTTOM, t)
        gdraw.line([(int(left), y), (int(right), y)], fill=color)
    img.paste(gradient, (0, 0), sheet_mask)

    # 3. Crisp outer border around the sheet silhouette
    draw = ImageDraw.Draw(img)
    border_w = max(scale, int(round(s * (0.032 if target_size <= 24 else 0.022))))
    border_layer = Image.new("RGBA", (s, s), (0, 0, 0, 0))
    bdraw = ImageDraw.Draw(border_layer)
    bdraw.rounded_rectangle(
        (left, top, right, bottom),
        radius=radius,
        outline=SHEET_BORDER,
        width=border_w,
    )
    # Mask border inside the folded silhouette so top-right corner stays clean
    img = Image.alpha_composite(img, Image.composite(border_layer, Image.new("RGBA", (s, s), (0, 0, 0, 0)), sheet_mask))
    draw = ImageDraw.Draw(img)

    # 4. Subtle cast shadow under the folded corner
    if target_size >= 24:
        fold_shadow_layer = Image.new("RGBA", (s, s), (0, 0, 0, 0))
        fsdraw = ImageDraw.Draw(fold_shadow_layer)
        fsdraw.polygon(
            [
                (right - fold, top + fold),
                (right, top + fold),
                (right, top + fold + s * 0.045),
                (right - fold + s * 0.025, top + fold + s * 0.045),
            ],
            fill=FOLD_SHADOW,
        )
        img = Image.alpha_composite(img, fold_shadow_layer)
        draw = ImageDraw.Draw(img)

    # 5. Fluent Blue folded corner flap
    fold_r = s * 0.045
    fold_x0 = right - fold
    fold_y0 = top
    fold_x1 = right
    fold_y1 = top + fold

    # Main blue triangle
    draw.polygon(
        [(fold_x0, fold_y0), (fold_x1, fold_y1), (fold_x0, fold_y1)],
        fill=FLUENT_BLUE,
    )
    # Inner rounded corner polish on the bottom-left of the fold
    draw.rounded_rectangle(
        (fold_x0, fold_y1 - fold_r * 2.0, fold_x0 + fold_r * 2.0, fold_y1),
        radius=fold_r,
        fill=FLUENT_BLUE_DARK,
    )
    # Re-paint diagonal highlight triangle so the diagonal fold seam stays razor sharp
    draw.polygon(
        [
            (fold_x0, fold_y0),
            (fold_x1, fold_y1),
            (fold_x0 + fold * 0.14, fold_y1 - fold * 0.14),
        ],
        fill=FLUENT_BLUE_LIGHT,
    )

    # 6. Left Fluent accent rail + Markdown heading & outline bars
    content_left = left + s * 0.115
    bar_h = s * (0.088 if target_size <= 24 else 0.068)
    bar_r = bar_h * 0.5

    # Heading bar (Fluent Blue — reads as Markdown H1 / NoteZero header)
    h1_y = top + s * 0.22
    h1_right = right - fold - s * 0.055
    draw.rounded_rectangle(
        (content_left, h1_y, h1_right, h1_y + bar_h),
        radius=bar_r,
        fill=FLUENT_BLUE,
    )

    # Body / outline bars
    line_h = s * (0.072 if target_size <= 24 else 0.052)
    line_r = line_h * 0.5
    l1_y = top + s * 0.405
    l2_y = top + s * 0.555
    l3_y = top + s * 0.705

    draw.rounded_rectangle(
        (content_left, l1_y, right - s * 0.12, l1_y + line_h),
        radius=line_r,
        fill=LINE_DARK,
    )
    draw.rounded_rectangle(
        (content_left, l2_y, right - s * 0.28, l2_y + line_h),
        radius=line_r,
        fill=LINE_MUTED,
    )
    draw.rounded_rectangle(
        (content_left, l3_y, right - s * 0.36, l3_y + line_h),
        radius=line_r,
        fill=LINE_MUTED,
    )

    # 7. Crisp geometric "0" (Zero) Fluent accent ring at bottom-right
    ring_cx = right - s * 0.185
    ring_cy = bottom - s * 0.195
    ring_rx = s * (0.105 if target_size <= 24 else 0.092)
    ring_ry = s * (0.125 if target_size <= 24 else 0.112)
    ring_w = max(scale, int(round(s * (0.048 if target_size <= 24 else 0.036))))
    draw.ellipse(
        (ring_cx - ring_rx, ring_cy - ring_ry, ring_cx + ring_rx, ring_cy + ring_ry),
        outline=FLUENT_BLUE_DARK,
        width=ring_w,
    )

    return img.resize((target_size, target_size), Image.Resampling.LANCZOS)


def encode_png(image: Image.Image) -> bytes:
    buf = io.BytesIO()
    image.save(buf, format="PNG", optimize=True)
    return buf.getvalue()


def write_ico(path: pathlib.Path, sizes: Iterable[int]) -> list[tuple[int, int]]:
    """Writes a PNG-compressed multi-resolution Windows ICO file."""
    frames: list[tuple[int, bytes]] = []
    for sz in sizes:
        frame = render_icon_frame(sz)
        frames.append((sz, encode_png(frame)))

    count = len(frames)
    header = struct.pack("<HHH", 0, 1, count)
    offset = 6 + 16 * count
    entries = bytearray()
    payloads = bytearray()

    for sz, png_bytes in frames:
        w = 0 if sz >= 256 else sz
        h = 0 if sz >= 256 else sz
        entries.extend(
            struct.pack(
                "<BBBBHHII",
                w,
                h,
                0,  # color count (0 for 32-bit RGBA)
                0,  # reserved
                1,  # color planes
                32,  # bits per pixel
                len(png_bytes),
                offset,
            )
        )
        payloads.extend(png_bytes)
        offset += len(png_bytes)

    path.write_bytes(header + bytes(entries) + bytes(payloads))
    return [(sz, len(data)) for sz, data in frames]


def write_svg(path: pathlib.Path) -> None:
    """Writes the matching Windows 11 Fluent 2 SVG vector master."""
    svg = """<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 256 256" width="256" height="256" role="img" aria-label="NoteZero App Icon">
  <defs>
    <linearGradient id="nz-sheet" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0%" stop-color="#FCFDFF"/>
      <stop offset="100%" stop-color="#ECF2F9"/>
    </linearGradient>
    <linearGradient id="nz-fold" x1="0" y1="0" x2="1" y2="1">
      <stop offset="0%" stop-color="#2B88D8"/>
      <stop offset="55%" stop-color="#0067C0"/>
      <stop offset="100%" stop-color="#005FB8"/>
    </linearGradient>
    <filter id="nz-shadow" x="-10%" y="-8%" width="120%" height="122%">
      <feDropShadow dx="0" dy="6" stdDeviation="5" flood-color="#0F172A" flood-opacity="0.16"/>
    </filter>
  </defs>

  <!-- Document sheet with top-right folded corner -->
  <path
    d="M56 16 H161.28 L224 78.72 V216 A24 24 0 0 1 200 240 H56 A24 24 0 0 1 32 216 V40 A24 24 0 0 1 56 16 Z"
    fill="url(#nz-sheet)"
    stroke="#B6C6D9"
    stroke-width="5.5"
    filter="url(#nz-shadow)"
  />

  <!-- Soft fold cast shadow -->
  <path d="M161.28 78.72 H224 V90 H168 Z" fill="#004A94" fill-opacity="0.16"/>

  <!-- Fluent Blue dog-ear fold -->
  <path
    d="M161.28 16 L224 78.72 H173.28 A12 12 0 0 1 161.28 66.72 Z"
    fill="url(#nz-fold)"
  />

  <!-- Markdown heading accent bar -->
  <rect x="61.5" y="72.3" width="85.8" height="17.4" rx="8.7" fill="#0067C0"/>

  <!-- Document outline lines -->
  <rect x="61.5" y="119.7" width="131.8" height="13.3" rx="6.65" fill="#475569"/>
  <rect x="61.5" y="158.1" width="90.9" height="13.3" rx="6.65" fill="#7C8EA6"/>
  <rect x="61.5" y="196.5" width="70.4" height="13.3" rx="6.65" fill="#7C8EA6"/>

  <!-- Geometric Zero mark -->
  <ellipse
    cx="176.6"
    cy="190.1"
    rx="23.5"
    ry="28.7"
    fill="none"
    stroke="#005FB8"
    stroke-width="9.2"
  />
</svg>
"""
    path.write_text(svg, encoding="utf-8")


def main() -> int:
    ASSETS_DIR.mkdir(parents=True, exist_ok=True)
    write_svg(SVG_PATH)
    frame_stats = write_ico(ICO_PATH, ICON_SIZES)
    total_bytes = ICO_PATH.stat().st_size
    summary = ", ".join(f"{sz}x{sz}={n}B" for sz, n in frame_stats)
    print(f"Generated {SVG_PATH.relative_to(ROOT)} and {ICO_PATH.relative_to(ROOT)} ({total_bytes} bytes: {summary})")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
