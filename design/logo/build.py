import subprocess
from pathlib import Path

FOLDER = Path(__file__).parent
CANVAS = 1024
INK = "#F7F8FA"
OTTER = (
    "M330 790 V346 C300 318 296 262 340 250 C368 244 392 256 402 276 "
    "C450 236 622 236 670 276 C680 256 704 244 732 250 C776 262 772 318 744 344 "
    "C756 366 762 390 760 416 C754 514 660 566 546 566 C470 566 424 542 428 512 "
    "C434 478 492 480 532 526 C586 588 624 700 692 758 C746 802 812 770 794 706"
)
EYES = ((466, 374, 25, 29), (626, 374, 25, 29))
NOSE = (546, 446, 48, 31)


def line(path, width):
    return f'<path d="{path}" fill="none" stroke="{INK}" stroke-width="{width}" stroke-linecap="round" stroke-linejoin="round"/>'


def dot(x, y, rx, ry):
    return f'<ellipse cx="{x}" cy="{y}" rx="{rx}" ry="{ry}" fill="{INK}"/>'


def logo(view_box):
    face = "".join(dot(*shape) for shape in (*EYES, NOSE))
    return (
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="{view_box}">'
        '<defs><linearGradient id="bg" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#202023"/><stop offset="1" stop-color="#0D0D0F"/></linearGradient></defs>'
        '<rect x="100" y="100" width="824" height="824" rx="186" fill="url(#bg)"/>'
        f'<g transform="translate(-40 -6)">{line(OTTER, 44)}{face}</g></svg>'
    )


def build():
    (FOLDER / "raica.svg").write_text(logo("100 100 824 824") + "\n", encoding="utf-8")
    icon = FOLDER / "raica-icon.svg"
    icon.write_text(logo(f"0 0 {CANVAS} {CANVAS}"), encoding="utf-8")
    subprocess.run(["google-chrome", "--headless=new", "--disable-gpu", "--default-background-color=00000000", f"--window-size={CANVAS},{CANVAS}", f"--screenshot={FOLDER / 'raica.png'}", icon.resolve().as_uri()], check=True, capture_output=True)
    icon.unlink()


if __name__ == "__main__":
    build()
