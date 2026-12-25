import html
import os
import re
import shutil
import struct
import sys
from dataclasses import dataclass
from pathlib import Path
from urllib.parse import unquote

import markdown
from fontTools import subset

ROOT = Path(__file__).resolve().parent.parent
SITE = ROOT / "site"
DIST = SITE / "dist"
GUIDE = ROOT / "docs" / "guide"
FONTS = ROOT / "crates" / "raica-ui" / "assets" / "fonts"
REPO = "https://github.com/vuongpa/raica"
LOGO = ROOT / "design" / "logo" / "raica.svg"
GUIDE_PAGES = ["README", "install", "connect", "safe-run", "daily-work", "ai-tools", "pro", "shortcuts", "privacy", "troubleshooting"]
TEXT = {
    "en": {
        "home": "Home",
        "download": "Download",
        "docs": "Documentation",
        "contents": "Contents",
        "previous": "Previous",
        "next": "Next",
        "reference": "Reference (English)",
        "switch": "Language",
        "security": "Security",
        "license": "Apache 2.0 license",
        "license_pro": "Pro: Elastic License 2.0",
        "affiliation": "Not affiliated with DBeaver",
        "description": "A native database client for PostgreSQL, CockroachDB, MySQL, MariaDB, TiDB and SQLite on Linux and macOS that makes it hard to wreck production.",
    },
    "vi": {
        "home": "Trang chủ",
        "download": "Tải về",
        "docs": "Tài liệu",
        "contents": "Mục lục",
        "previous": "Trang trước",
        "next": "Trang sau",
        "reference": "Tra cứu (tiếng Anh)",
        "switch": "Ngôn ngữ",
        "security": "Bảo mật",
        "license": "Giấy phép Apache 2.0",
        "license_pro": "Pro: Elastic License 2.0",
        "affiliation": "Không liên quan tới DBeaver",
        "description": "Chương trình database native cho PostgreSQL, CockroachDB, MySQL, MariaDB, TiDB và SQLite trên Linux và macOS, khiến bạn khó lỡ tay phá production.",
    },
}


@dataclass
class Page:
    lang: str
    key: str
    source: Path
    out: str
    title: str = ""
    body: str = ""
    sections: tuple = ()


def slugify(value, separator):
    return re.sub(r"[^\w\- ]", "", value.strip().lower()).replace(" ", separator)


def collect_pages():
    pages = []
    for lang in TEXT:
        prefix = "" if lang == "en" else f"{lang}/"
        folder = GUIDE if lang == "en" else GUIDE / lang
        pages.append(Page(lang, "home", SITE / "pages" / lang / "home.html", f"{prefix}index.html"))
        pages.append(Page(lang, "download", SITE / "pages" / lang / "download.html", f"{prefix}download.html"))
        for name in GUIDE_PAGES:
            out = "index" if name == "README" else name
            pages.append(Page(lang, name, folder / f"{name}.md", f"{prefix}docs/{out}.html"))
    pages.append(Page("en", "safety", ROOT / "docs" / "safety.md", "docs/safety.html"))
    pages.append(Page("en", "develop", ROOT / "docs" / "develop.md", "docs/develop.html"))
    return pages


def relative(target, from_page):
    return os.path.relpath(target, os.path.dirname(from_page.out) or ".").replace(os.sep, "/")


def image_size(path):
    data = path.read_bytes()[:24]
    if data.startswith(b"\x89PNG"):
        return struct.unpack(">II", data[16:24])
    if data.startswith(b"GIF8"):
        return struct.unpack("<HH", data[6:10])
    return None


class Links:
    def __init__(self, pages):
        self.by_source = {page.source: page for page in pages}
        self.assets = {}
        self.errors = []

    def resolve(self, page, url):
        if url.startswith(("http:", "https:", "mailto:", "#")):
            return url
        path, mark, anchor = url.partition("#")
        target = ROOT / path[1:] if path.startswith("@") else (page.source.parent / path).resolve()
        if target in self.by_source:
            return relative(self.by_source[target].out, page) + mark + anchor
        if not target.exists():
            self.errors.append(f"{page.source.relative_to(ROOT)}: missing {url}")
            return url
        if target.parent == ROOT / "docs" / "images":
            out = f"assets/img/{target.name}"
            self.assets[out] = target
            return relative(out, page)
        kind = "tree" if target.is_dir() else "blob"
        return f"{REPO}/{kind}/main/{target.relative_to(ROOT).as_posix()}{mark}{anchor}"

    def rewrite(self, page, body):
        def replace(match):
            return f'{match[1]}="{self.resolve(page, match[2])}"'

        return re.sub(r'\b(href|src|srcset)="([^"]*)"', replace, body)


def figure_images(page, body):
    def replace(match):
        alt, source = html.unescape(match[1]), match[2]
        size = image_size((page.source.parent / source).resolve())
        dimensions = f' width="{size[0]}" height="{size[1]}"' if size else ""
        image = f'<img src="{source}" alt="{html.escape(alt)}"{dimensions}>'
        return f'<a class="picture" href="{source}">{image}</a>'

    return re.sub(r'<img alt="([^"]*)" src="([^"]*)" />', replace, body)


def render(page, links):
    text = page.source.read_text(encoding="utf-8")
    if page.source.suffix == ".md":
        engine = markdown.Markdown(
            extensions=["tables", "fenced_code", "toc"],
            extension_configs={"toc": {"slugify": slugify}},
        )
        body = figure_images(page, engine.convert(text))
        page.title = engine.toc_tokens[0]["name"]
        page.sections = tuple((item["id"], item["name"]) for item in engine.toc_tokens[0]["children"])
    else:
        body = text
        heading = re.search(r"<h1>(.*?)</h1>", body, re.S)
        page.title = "Raica" if page.key == "home" else html.escape(heading[1])
    body = links.rewrite(page, body)
    page.body = body.replace("<table>", '<table class="grid">') if page.source.suffix == ".md" else body
    if page.source.suffix == ".md":
        page.body = re.sub(r"(<table class=\"grid\">.*?</table>)", r'<div class="table">\1</div>', page.body, flags=re.S)


def side_list(page, pages):
    words = TEXT[page.lang]
    lookup = {(other.lang, other.key): other for other in pages}

    def entry(target, label):
        current = target is page
        mark = ' aria-current="page"' if current else ""
        sections = ""
        if current and page.sections:
            items = "".join(f'<li><a href="#{anchor}">{name}</a></li>' for anchor, name in page.sections)
            sections = f"<ul>{items}</ul>"
        return f'<li><a href="{relative(target.out, page)}"{mark}>{label}</a>{sections}</li>'

    guide = "".join(
        entry(lookup[page.lang, name], words["docs"] if name == "README" else lookup[page.lang, name].title)
        for name in GUIDE_PAGES
    )
    reference = "".join(entry(lookup["en", key], lookup["en", key].title) for key in ("safety", "develop"))
    return f'<ul>{guide}</ul><p>{words["reference"]}</p><ul>{reference}</ul>'


def pager(page, pages):
    words = TEXT[page.lang]
    ordered = [other for other in pages if other.lang == page.lang and other.key in GUIDE_PAGES]
    if page not in ordered:
        return ""
    at = ordered.index(page)
    links = []
    if at > 0:
        before = ordered[at - 1]
        links.append(f'<a class="button" href="{relative(before.out, page)}">&#8249; {words["previous"]}: {before.title}</a>')
    if at + 1 < len(ordered):
        after = ordered[at + 1]
        links.append(f'<a class="button after" href="{relative(after.out, page)}">{words["next"]}: {after.title} &#8250;</a>')
    return f'<div class="pager">{"".join(links)}</div>'


def layout(page, pages):
    words = TEXT[page.lang]
    lookup = {(other.lang, other.key): other for other in pages}
    is_doc = page.key not in ("home", "download")
    section = "docs" if is_doc else page.key

    def to(key, lang=page.lang):
        return relative(lookup[lang, key].out, page)

    def menu(key, target, label):
        mark = ' aria-current="page"' if key == section else ""
        return f'<a href="{target}"{mark}>{label}</a>'

    def language(lang, label):
        if lang == page.lang:
            return f"<b>{label}</b>"
        twin = page.key if (lang, page.key) in lookup else "README"
        return f'<a href="{to(twin, lang)}" lang="{lang}" hreflang="{lang}">{label}</a>'

    menubar = (
        menu("home", to("home"), words["home"])
        + menu("download", to("download"), words["download"])
        + menu("docs", to("README"), words["docs"])
        + f'<a href="{REPO}">GitHub</a>'
    )
    main = page.body
    if is_doc:
        entries = side_list(page, pages)
        main = (
            f'<div class="reader"><nav class="side">{entries}</nav>'
            f'<details class="contents"><summary>{words["contents"]}</summary>{entries}</details>'
            f"<article>{page.body}{pager(page, pages)}</article></div>"
        )
    title = "Raica" if page.key == "home" else f"{page.title} - Raica"
    return f"""<!doctype html>
<html lang="{page.lang}">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title}</title>
<meta name="description" content="{html.escape(words["description"])}">
<link rel="icon" type="image/svg+xml" href="{relative("assets/img/raica.svg", page)}">
<link rel="stylesheet" href="{relative("assets/style.css", page)}">
</head>
<body class="page-{page.key}">
<div class="window">
<header>
<a class="brand" href="{to("home")}"><img src="{relative("assets/img/raica.svg", page)}" width="24" height="24" alt="">Raica</a>
<span class="languages" aria-label="{words["switch"]}">{language("en", "English")}{language("vi", "Tiếng Việt")}</span>
</header>
<nav class="menu">{menubar}</nav>
<main>
{main}
</main>
<footer>
<a href="{REPO}/blob/main/LICENSE">{words["license"]}</a>
<a href="{REPO}/blob/main/crates/raica-app/src/pro/LICENSE">{words["license_pro"]}</a>
<a href="{REPO}/blob/main/SECURITY.md">{words["security"]}</a>
<a href="{REPO}/issues">Issues</a>
<span>{words["affiliation"]}</span>
</footer>
</div>
</body>
</html>
"""


def write_font():
    folder = DIST / "assets" / "fonts"
    folder.mkdir(parents=True)
    options = subset.Options()
    options.flavor = "woff2"
    font = subset.load_font(FONTS / "MesloWide105-Regular.ttf", options)
    subsetter = subset.Subsetter(options)
    ranges = [(0x20, 0x7E), (0xA0, 0x24F), (0x300, 0x36F), (0x1E00, 0x1EFF), (0x2000, 0x206F), (0x20AB, 0x20AC), (0x2190, 0x2193)]
    subsetter.populate(unicodes=[point for start, end in ranges for point in range(start, end + 1)])
    subsetter.subset(font)
    subset.save_font(font, folder / "meslo.woff2", options)
    for name in ("LICENSE", "NOTICE", "meslo-LICENSE.txt"):
        shutil.copyfile(FONTS / name, folder / name)


def broken_links():
    problems = []
    ids = {path: set(re.findall(r'\bid="([^"]*)"', path.read_text(encoding="utf-8"))) for path in DIST.rglob("*.html")}
    for path in ids:
        for url in re.findall(r'\b(?:href|src|srcset)="([^"]*)"', path.read_text(encoding="utf-8")):
            if url.startswith(("http:", "https:", "mailto:")):
                continue
            target_text, _, anchor = url.partition("#")
            target = (path.parent / target_text).resolve() if target_text else path
            if url.startswith("/") or not target.is_file() or (anchor and unquote(anchor) not in ids.get(target, set())):
                problems.append(f"{path.relative_to(DIST)}: broken {url}")
    return problems


def main():
    shutil.rmtree(DIST, ignore_errors=True)
    pages = collect_pages()
    links = Links(pages)
    for page in pages:
        render(page, links)
    write_font()
    (DIST / "assets" / "img").mkdir()
    shutil.copyfile(SITE / "style.css", DIST / "assets" / "style.css")
    shutil.copyfile(LOGO, DIST / "assets" / "img" / "raica.svg")
    for out, source in links.assets.items():
        shutil.copyfile(source, DIST / out)
    for page in pages:
        target = DIST / page.out
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_text(layout(page, pages), encoding="utf-8")
    (DIST / ".nojekyll").touch()
    problems = links.errors + broken_links()
    if problems:
        sys.exit("\n".join(problems))
    print(f"{len(pages)} pages in {DIST.relative_to(ROOT)}")


main()
