"""Generates ALBW's title backdrop into crates/zakuro/assets.

It comes from Thomas Cole's The Departure (1837), a public domain painting of
the National Gallery of Art's Open Access collection kept in
packaging/brand/sources (see the assets' CREDITS.md): a castle on its hill
above knights setting out, graded towards dusk.

The emblem and the icons are the game's own icon, which ALBW reads from the
player's copy when it runs, so none is made here.
"""

import sys
from pathlib import Path

import numpy as np
from PIL import Image, ImageEnhance

ROOT = Path(__file__).resolve().parents[2]
ASSETS = ROOT / "crates" / "zakuro" / "assets"
SOURCES = Path(__file__).resolve().parent / "sources"


def graded(image, exposure, warmth, saturation):
    image = ImageEnhance.Color(image).enhance(saturation)
    rgb = np.asarray(image.convert("RGB"), dtype=np.float32)
    rgb *= exposure
    rgb[..., 0] *= 1.0 + warmth
    rgb[..., 2] *= 1.0 - warmth * 1.4
    return Image.fromarray(np.clip(rgb, 0, 255).astype(np.uint8), "RGB")


def vignette(image, strength, center=(0.6, 0.45)):
    w, h = image.size
    yy, xx = np.mgrid[0:h, 0:w].astype(np.float32)
    d = np.sqrt(((xx / w - center[0]) * 1.1) ** 2 + ((yy / h - center[1]) * 1.3) ** 2)
    shade = np.clip(1.0 - strength * d ** 1.6, 0.0, 1.0)
    rgb = np.asarray(image, dtype=np.float32) * shade[..., None]
    return Image.fromarray(np.clip(rgb, 0, 255).astype(np.uint8), "RGB")


def backdrop():
    painting = Image.open(SOURCES / "cole_the_departure.jpg").convert("RGB")
    width = 2560
    painting = painting.resize((width, round(painting.height * width / painting.width)), Image.LANCZOS)
    # a 16:9 frame keeping the castle and the riders, a little off the top
    height = round(width * 9 / 16)
    top = round((painting.height - height) * 0.42)
    painting = painting.crop((0, top, width, top + height))
    painting = graded(painting, exposure=0.84, warmth=0.06, saturation=0.92)
    return vignette(painting, 0.55)


def main():
    out = Path(sys.argv[1]) if len(sys.argv) > 1 else ASSETS
    out.mkdir(parents=True, exist_ok=True)
    backdrop().save(out / "fresc_backdrop.jpg", quality=90, subsampling=0, optimize=True)


if __name__ == "__main__":
    main()
