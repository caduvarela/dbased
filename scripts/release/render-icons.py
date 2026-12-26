#!/usr/bin/env python3
"""Rasterizes assets/icon/*.svg into the PNG sizes and the .ico. Needs chromium and Pillow.

The outputs are committed, so this runs only when the drawing changes.
"""

import base64
import io
import pathlib
import re
import shutil
import subprocess
import tempfile

from PIL import Image

ICONS = pathlib.Path(__file__).resolve().parents[2] / "assets" / "icon"
PNG_SIZES = [16, 20, 24, 32, 40, 48, 64, 128, 256, 512]
ICO_SIZES = [16, 20, 24, 32, 40, 48, 64, 128, 256]
# Below this size the drawing made for the pixel grid replaces the detailed one.
SMALL_LIMIT = 24


def render(svg, size):
    browser = shutil.which("chromium") or shutil.which("google-chrome")
    if browser is None:
        raise SystemExit("chromium or google-chrome is needed")
    data = base64.b64encode(svg.read_bytes()).decode()
    page = f"""<body><script>
const image = new Image();
image.onload = () => {{
  const canvas = document.createElement('canvas');
  canvas.width = canvas.height = {size};
  canvas.getContext('2d').drawImage(image, 0, 0, {size}, {size});
  document.body.textContent = 'PNG:' + canvas.toDataURL() + ':END';
}};
image.src = 'data:image/svg+xml;base64,{data}';
</script>"""
    with tempfile.TemporaryDirectory() as directory:
        path = pathlib.Path(directory, "page.html")
        path.write_text(page)
        command = [
            browser,
            "--headless=new",
            "--disable-gpu",
            f"--user-data-dir={directory}/profile",
            "--virtual-time-budget=3000",
            "--dump-dom",
            path.as_uri(),
        ]
        output = subprocess.run(command, capture_output=True, text=True, timeout=90, check=True)
    encoded = re.search(r"PNG:data:image/png;base64,([^:]+):END", output.stdout).group(1)
    return Image.open(io.BytesIO(base64.b64decode(encoded))).convert("RGBA")


def main():
    images = {}
    for size in PNG_SIZES:
        name = "dbased-small.svg" if size <= SMALL_LIMIT else "dbased.svg"
        images[size] = render(ICONS / name, size)
        images[size].save(ICONS / "png" / f"dbased-{size}.png", optimize=True)
    images[ICO_SIZES[-1]].save(
        ICONS / "dbased.ico",
        sizes=[(size, size) for size in ICO_SIZES],
        append_images=[images[size] for size in ICO_SIZES[:-1]],
    )


if __name__ == "__main__":
    main()
