import subprocess
from base64 import b64encode
from pathlib import Path

FOLDER = Path(__file__).parent
WAVE = '<path d="M0 182 q32 -16 64 0 t64 0 t64 0 t64 0 V256 H0Z" fill="#fff" opacity=".28"/>'
DATABASE = (
    '<g transform="translate(160 164)">'
    '<path d="M0 14 v48 c0 19 80 19 80 0 V14" fill="#ffc93c" stroke="#fff" stroke-width="6" stroke-linejoin="round"/>'
    '<path d="M0 30 c0 19 80 19 80 0 M0 47 c0 19 80 19 80 0" fill="none" stroke="#d98e04" stroke-width="5"/>'
    '<ellipse cx="40" cy="14" rx="40" ry="14" fill="#ffe08a" stroke="#fff" stroke-width="6"/></g>'
)


def picture(file, mime, x, y, size):
    data = b64encode(FOLDER.joinpath("sources", file).read_bytes()).decode()
    return f'<image x="{x}" y="{y}" width="{size}" height="{size}" href="data:{mime};base64,{data}"/>'


def square(name, start, end, body):
    return (
        '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 256 256">'
        f'<defs><linearGradient id="{name}" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="{start}"/><stop offset="1" stop-color="{end}"/></linearGradient>'
        f'<clipPath id="{name}-clip"><rect width="256" height="256" rx="56"/></clipPath></defs>'
        f'<g clip-path="url(#{name}-clip)"><rect width="256" height="256" fill="url(#{name})"/>{body}</g></svg>'
    )


def build():
    body = WAVE + picture("noto-otter.svg", "image/svg+xml", 4, 2, 232) + DATABASE
    svg = FOLDER / "raica.svg"
    svg.write_text(square("water", "#a9dcff", "#3d7fd0", body) + "\n", encoding="utf-8")
    subprocess.run(["google-chrome", "--headless=new", "--disable-gpu", "--default-background-color=00000000", "--window-size=1024,1024", f"--screenshot={FOLDER / 'raica.png'}", svg.as_uri()], check=True, capture_output=True)


if __name__ == "__main__":
    build()
