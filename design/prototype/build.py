from base64 import b64encode
from html import escape
from pathlib import Path

from theme import CLASSIC

ICONS = {
    "plug": "M9 2v6M15 2v6M6 8h12v3a6 6 0 0 1-12 0zM12 17v5",
    "unplug": "M4 4l16 16M9 2v4M15 2v6M10 8h8v3c0 1-.2 1.9-.7 2.7M6 9v2a6 6 0 0 0 9 5M12 17v5",
    "check": "M4 12l5 5L20 6",
    "undo": "M9 7H4V2M4 7a9 9 0 1 1-1 7",
    "lock": "M6 11h12v10H6zM8 11V7a4 4 0 0 1 8 0v4",
    "sql": "M5 3h10l4 4v14H5zM14 3v5h5M9 13l-2 2 2 2M15 13l2 2-2 2",
    "db": "M4 6c0-4 16-4 16 0s-16 4-16 0zM4 6v12c0 4 16 4 16 0V6M4 12c0 4 16 4 16 0",
    "schema": "M3 6h7l2 2h9v11H3z",
    "table": "M3 4h18v16H3zM3 10h18M3 15h18M9 10v10",
    "view": "M2 12s4-7 10-7 10 7 10 7-4 7-10 7S2 12 2 12zM12 9a3 3 0 1 0 0 6 3 3 0 0 0 0-6z",
    "right": "M9 6l6 6-6 6",
    "down": "M6 9l6 6 6-6",
    "x": "M6 6l12 12M18 6L6 18",
    "pin": "M9 4h6l-1 6 4 3H6l4-3zM12 13v8",
    "plus": "M12 5v14M5 12h14",
    "minus": "M5 12h14",
    "copy": "M9 9h11v11H9zM5 15H4V4h11v1",
    "refresh": "M20 11a8 8 0 1 0-2 6M20 4v7h-7",
    "save": "M5 3h11l3 3v15H5zM8 3v6h7M8 21v-7h8v7",
    "first": "M18 6l-6 6 6 6M7 6v12",
    "next": "M9 6l6 6-6 6",
    "last": "M6 6l6 6-6 6M17 6v12",
    "export": "M12 3v12M7 8l5-5 5 5M4 15v6h16v-6",
    "filter": "M3 5h18l-7 8v6l-4 2v-8z",
    "sort": "M8 4v16M4 8l4-4 4 4M16 20V4M12 16l4 4 4-4",
    "key": "M8 15a4 4 0 1 1 3-7l10 0v4h-3v3h-3v-3h-4a4 4 0 0 1-3 3z",
    "play": "M7 4l13 8-13 8z",
    "playnew": "M4 4l10 8-10 8zM19 14v6M16 17h6",
    "script": "M6 3h12v18H6zM9 8h6M9 12h6M9 16h4",
    "max": "M5 5h14v14H5z",
}


FILLS = {
    "db": "M4 6c0-4 16-4 16 0v12c0 4-16 4-16 0z",
    "schema": "M3 6h7l2 2h9v11H3z",
    "table": "M3 4h18v6H3z",
    "view": "M2 12s4-7 10-7 10 7 10 7-4 7-10 7S2 12 2 12z",
    "sql": "M5 3h10l4 4v14H5z",
    "script": "M6 3h12v18H6z",
    "save": "M5 3h11l3 3v15H5z",
    "lock": "M6 11h12v10H6z",
    "play": "M7 4l13 8-13 8z",
    "filter": "M3 5h18l-7 8v6l-4 2v-8z",
}


def icon(name, cls=""):
    fill = f'<path class="f" d="{FILLS[name]}"/>' if name in FILLS else ""
    return f'<svg class="i ic-{name} {cls}" viewBox="0 0 24 24">{fill}<path d="{ICONS[name]}"/></svg>'


def button(label="", name="", cls="", title=""):
    body = (icon(name) if name else "") + (f"<span>{label}</span>" if label else "")
    return f'<button class="b {cls}" title="{title or label}">{body}</button>'


def toolbar(connection, schema, env, manual=False, pending=0):
    tx = "Manual commit" if manual else "Auto-commit"
    off = "" if pending else "off"
    return f"""<div class="top {env}">
 {button("", "plug", "ghost", "New connection  Ctrl+Shift+N")}{button("", "unplug", "ghost", "Disconnect")}<i class="sep"></i>
 <span class="sel wide">{icon("db")}<b>{connection}</b>{icon("down")}</span>
 <span class="sel">{icon("schema")}{schema}{icon("down")}</span><i class="sep"></i>
 {button("SQL", "sql", "ghost", "New SQL script  Ctrl+]")}<i class="sep"></i>
 <span class="sel">{tx}{icon("down")}</span>
 {button("Commit" + (f" ({pending})" if pending else ""), "check", "ghost " + off, "Commit")}{button("Rollback", "undo", "ghost " + off, "Rollback")}
 <i class="sep"></i>{button("", "lock", "ghost", "Read-only")}
 <span class="grow"></span><span class="env {env}">{env.upper()}</span>
 <span class="win">{icon("minus")}{icon("max")}{icon("x")}</span>
</div>"""


def node(depth, name, kind, open_=None, note="", cls=""):
    twist = icon("down" if open_ else "right", "tw") if open_ is not None else '<span class="tw"></span>'
    return f'<div class="n {cls}" style="padding-left:{4 + depth * 14}px">{twist}{icon(kind)}<span>{name}</span><em>{note}</em></div>'


def navigator(selected, menu="", root="shop-dev", host="dev-db:5432", kind=""):
    rows = [
        node(0, root, "db", True, host, kind),
        node(1, "Databases", "schema", True),
        node(2, "shop", "db", True, "4.1G"),
        node(3, "Schemas", "schema", True),
        node(4, "public", "schema", True),
        node(5, "Tables", "schema", True),
        node(6, "auctions", "table", False, "212M"),
        node(6, "orders", "table", False, "96M"),
        node(6, "products", "table", False, "640M"),
        node(6, "users", "table", False, "38M"),
        node(5, "Views", "schema", False),
        node(5, "Materialized Views", "schema", False),
        node(5, "Indexes", "schema", False),
        node(5, "Functions", "schema", False),
        node(5, "Sequences", "schema", False),
        node(4, "user", "schema", False),
        node(0, "shop-staging", "db", False, "", "staging"),
        node(0, "shop-dev" if root == "shop-prod" else "shop-prod", "db", False, "", "" if root == "shop-prod" else "prod"),
        node(0, "local.sqlite", "db", False),
    ]
    html = "".join(r.replace('class="n ', 'class="n on ') if selected and f"<span>{selected}</span>" in r else r for r in rows)
    return f'<div class="nav"><input placeholder="Filter objects"><div class="tree">{html}</div>{menu}</div>'


def tabs(items, active):
    out = ""
    for index, (kind, label, dirty, env) in enumerate(items):
        state = "on" if index == active else ""
        mark = "*" if dirty else ""
        out += f'<div class="tab {state} {env}">{icon(kind)}<span>{mark}{label}</span>{icon("x", "close")}</div>'
    return f'<div class="tabs">{out}</div>'


def grid(columns, rows, selected=None, edited=(), deleted=(), sorted_column="", numbers=True):
    head = "<th class='rn'></th>" if numbers else ""
    for name, kind, pk in columns:
        mark = icon("key", "pk") if pk else ""
        order = icon("sort", "ord") if name == sorted_column else ""
        head += f"<th>{mark}<b>{name}</b><small>{kind}</small>{order}</th>"
    body = ""
    for r, row in enumerate(rows):
        body += f"<tr class='{'del' if r in deleted else ''}'><td class='rn'>{r + 1}</td>"
        for c, value in enumerate(row):
            classes = []
            if value is None:
                classes.append("null")
            if (r, c) == selected:
                classes.append("cur")
            if (r, c) in edited:
                classes.append("mod")
            if columns[c][1] in ("int8", "numeric", "int4"):
                classes.append("num")
            text = "[NULL]" if value is None else escape(str(value))
            body += f"<td class='{' '.join(classes)}'>{text}</td>"
        body += "</tr>"
    return f"<div class='grid'><table><thead><tr>{head}</tr></thead><tbody>{body}</tbody></table></div>"


def footer(rows, time, pending=0):
    save = button("Save", "save", "primary" if pending else "off", "Ctrl+S")
    cancel = button("Cancel", "undo", "" if pending else "off", "Ctrl+R")
    script = button("Script", "script", "" if pending else "off", "Generate script")
    return f"""<div class="foot">
 {button("", "refresh", "ghost", "Refresh  F5")}<i class="sep"></i>{save}{cancel}{script}<i class="sep"></i>
 {button("", "plus", "ghost", "Add row  Alt+Insert")}{button("", "copy", "ghost", "Duplicate row")}{button("", "minus", "ghost", "Delete row  Alt+Delete")}<i class="sep"></i>
 {button("", "first", "ghost", "First row")}{button("", "next", "ghost", "Fetch next page")}{button("", "last", "ghost", "Fetch all")}<i class="sep"></i>
 {button("Export", "export", "ghost")}<span class="fetch">200</span>{button("Row count", "", "ghost")}
 <span class="grow"></span><span>{rows} row(s) fetched · {time}</span>
</div>"""


def filter_bar(value=""):
    text = f'<span class="mono">{value}</span>' if value else '<span class="hint">SQL condition, Ctrl+Space</span>'
    return f'<div class="filter">{icon("filter")}<div class="box">{text}</div>{button("", "x", "ghost", "Remove filters")}{button("", "down", "ghost", "Filter history")}</div>'


def status(left, right="Connected"):
    return f'<div class="status"><span>{left}</span><span class="grow"></span><span>{right}</span></div>'


def object_header(path, sub):
    crumbs = f' {icon("right", "tw")} '.join(f"<a>{p}</a>" for p in path)
    subs = "".join(f'<span class="{"on" if s == sub else ""}">{s}</span>' for s in ("Properties", "Data", "ER Diagram"))
    return f'<div class="sub"><div class="seg">{subs}</div><div class="crumbs">{crumbs}</div></div>'


USERS = [("id", "int8", True), ("email", "text", False), ("full_name", "text", False), ("phone", "text", False), ("status", "text", False), ("balance", "numeric", False), ("note", "text", False), ("created_at", "timestamptz", False)]
NAMES = ["Trần Thị Bình", "Lê Minh Chi", "Phạm Ngọc Dũng", "Hoàng Văn Hà", "Vũ Thị Khoa", "Nguyễn Minh Linh", "Trần Ngọc An", "Lê Văn Bình"]
ROWS = []
for n in range(1, 201):
    ROWS.append([10240 + n, f"user{n}@example.com", NAMES[n % 8], None if n % 9 == 0 else f"0900{n * 7919 % 1000000:06d}", "blocked" if n % 11 == 0 else "active", f"{(n * 37410) % 900000}.00", "khách quen" if n % 5 == 0 else None, f"2026-12-{1 + n % 22:02d} 09:{n % 60:02d}:11+07"])


def menu(items, x, y, cls=""):
    body = ""
    for item in items:
        if item is None:
            body += "<hr>"
            continue
        label, key, state = (item + ("", ""))[:3]
        tail = icon("right", "tw") if state == "sub" else f"<kbd>{key}</kbd>"
        body += f'<div class="mi {"on" if state in ("on", "sub") else ""}">{label}<span class="grow"></span>{tail}</div>'
    return f'<div class="menu {cls}" style="left:{x}px;top:{y}px">{body}</div>'


def screen_data():
    context = menu([("Copy", "Ctrl+C"), ("Advanced Copy", "", "x"), ("Paste", "Ctrl+V"), None, ("Filter", "F11", "sub"), ("Order", "Ctrl+2"), ("Edit", ""), None, ("Panels", "F7"), ("Export data", ""), ("Generate SQL", ""), ("Refresh", "F5")], 470, 250)
    child = menu([("status = 'active'", "", "on"), ("status &lt;&gt; 'active'", ""), ("status IS NULL", ""), ("status IS NOT NULL", ""), None, ("Custom…", "")], 672, 328)
    main = object_header(["shop-dev", "shop", "public", "Tables", "users"], "Data") + filter_bar("created_at &gt; '2026-12-01'") + grid(USERS, ROWS, selected=(3, 4), sorted_column="id") + footer(200, "0.042s")
    return ("Data", toolbar("shop-dev", "shop · public", "dev"), navigator("users"), tabs([("table", "users", False, ""), ("sql", "&lt;shop-dev&gt; Script", False, ""), ("table", "orders", False, "")], 0), main, context + child, status("PostgreSQL 16 · app@dev-db:5432/shop"))


def screen_sql():
    code = [
        "<k>select</k> u.id, u.full_name, <k>count</k>(o.id) <k>as</k> orders, <k>sum</k>(o.total) <k>as</k> total",
        "<k>from</k> users u",
        "<k>join</k> orders o <k>on</k> o.buyer_id = u.id",
        "<k>where</k> o.status = <s>'paid'</s> <k>and</k> o.created_at &gt;= <s>'2026-12-01'</s>",
        "<k>group by</k> u.id, u.full_name",
        "<k>order by</k> total <k>desc</k>",
        "<k>limit</k> <d>200</d>;",
        "",
        "<c>-- đơn đang chờ</c>",
        "<k>select</k> * <k>from</k> orders <k>where</k> status = <s>'pending'</s>;",
    ]
    lines = "".join(f"<div class='ln {'cur' if i < 7 else ''}'><span>{i + 1}</span><code>{line}</code></div>" for i, line in enumerate(code))
    rail = f"<div class='rail'>{button('', 'play', 'ghost', 'Execute statement  Ctrl+Enter')}{button('', 'playnew', 'ghost', 'Execute in new tab  Ctrl+Backslash')}{button('', 'script', 'ghost', 'Execute script  Alt+X')}</div>"
    result_tabs = f"<div class='tabs small'><div class='tab'>{icon('pin')}<span>orders(+)</span></div><div class='tab on'>{icon('table')}<span>users(+)</span>{icon('x', 'close')}</div><div class='tab'>{icon('script')}<span>Output</span></div></div>"
    columns = [("id", "int8", False), ("full_name", "text", False), ("orders", "int8", False), ("total", "numeric", False)]
    rows = [[10240 + n, NAMES[n % 8], 31 - n, f"{(31 - n) * 418000}.00"] for n in range(1, 14)]
    main = f"<div class='editor'>{rail}<div class='code'>{lines}</div></div><div class='split'></div>{result_tabs}{filter_bar()}{grid(columns, rows, selected=(0, 1))}{footer(13, '0.118s')}"
    return ("SQL", toolbar("shop-dev", "shop · public", "dev"), navigator(""), tabs([("table", "users", False, ""), ("sql", "&lt;shop-dev&gt; Script", False, ""), ("table", "orders", False, "")], 1), main, "", status("Ln 7, Col 11 · statement 1 of 2"))


def screen_prod():
    orders = [("id", "int8", True), ("buyer_id", "int8", False), ("status", "text", False), ("total", "numeric", False), ("cancel_reason", "text", False), ("updated_at", "timestamptz", False)]
    states = ["paid", "pending", "shipping", "cancelled", "paid"]
    rows = [[88100 + n, 10240 + n, states[n % 5], f"{n * 215000}.00", "Khách đổi ý, đã xác nhận qua điện thoại lúc 09:12" if n % 5 == 3 else None, f"2026-12-23 {8 + n % 10:02d}:{n * 3 % 60:02d}:00+07"] for n in range(1, 26)]
    value = "Khách đổi ý, đã xác nhận qua điện thoại lúc 09:12"
    panel = f"<div class='panel'><div class='ph'><div class='seg'><span class='on'>Value</span><span>Grouping</span><span>Calc</span></div>{icon('x')}</div><div class='pt'>cancel_reason · text</div><textarea>{value}</textarea><div class='pa'>{button('Apply', '', 'primary')}{button('Set NULL', '')}</div></div>"
    body = grid(orders, rows, selected=(2, 4), edited={(1, 2), (2, 4)}, deleted={6})
    main = object_header(["shop-prod", "shop", "public", "Tables", "orders"], "Data") + filter_bar("updated_at &gt;= '2026-12-23'") + f"<div class='withpanel'>{body}{panel}</div>" + footer(200, "0.210s", pending=3)
    return ("Prod", toolbar("shop-prod", "shop · public", "prod", manual=True), navigator("orders", root="shop-prod", host="prod-db:5432", kind="prod"), tabs([("table", "orders", True, "prod"), ("sql", "&lt;shop-dev&gt; Script", False, "")], 0), main, "", status("PostgreSQL 16 · app@prod-db:5432/shop · 3 unsaved changes"))


def screen_connection():
    base = screen_data()
    dialog = f"""<div class="shade"></div><div class="dialog"><div class="dh"><b>New connection · PostgreSQL</b><span class="grow"></span>{icon("x")}</div>
<div class="dtabs"><span class="on">Main</span><span>Driver properties</span><span>General</span></div>
<div class="form">
<label>Host</label><div class="row"><input value="localhost"><label class="s">Port</label><input class="port" value="5432"></div>
<label>Database</label><input value="shop">
<label>Username</label><input value="app">
<label>Password</label><input value="••••••••">
<label>Name</label><input value="shop-local">
<label>Connection type</label><span class="sel wide">Development{icon("down")}</span>
<label></label><span class="ck"><i class="c on">{icon("check")}</i>Show all databases</span>
<label></label><span class="ck"><i class="c"></i>Read-only</span>
</div>
<div class="da">{button("Test Connection", "")}<span class="grow"></span>{button("Cancel", "")}{button("Finish", "", "primary")}</div></div>"""
    return ("Connect", base[1], base[2], base[3], base[4], dialog, base[6])


ICON_COLORS = """
.i .f{stroke:none}
.ic-db{color:#2563a8}.ic-db .f{fill:#a9d1f7}
.ic-schema{color:#b7791f}.ic-schema .f{fill:#fbd786}
.ic-table{color:#2f7d4f}.ic-table .f{fill:#9ddcb4}
.ic-view{color:#7b51b8}.ic-view .f{fill:#dccbf5}
.ic-sql,.ic-script{color:#2b6cb0}.ic-sql .f,.ic-script .f{fill:#d5e8fb}
.ic-save{color:#2b5fa8}.ic-save .f{fill:#b9d4f5}
.ic-lock{color:#a0660b}.ic-lock .f{fill:#f8d27a}
.ic-play{color:#1f8a4c}.ic-play .f{fill:#7fd6a2}
.ic-filter{color:#2b6cb0}.ic-filter .f{fill:#c4ddf8}
.ic-plug,.ic-plus,.ic-check{color:#1f8a4c}.ic-unplug,.ic-minus{color:#c2413b}
.ic-undo{color:#c46a12}.ic-refresh,.ic-first,.ic-next,.ic-last,.ic-export,.ic-copy,.ic-sort{color:#2b6cb0}
.ic-key{color:#c8900a}.ic-x,.ic-down,.ic-right,.ic-minus.win,.ic-max{color:inherit}
.n.prod .ic-db{color:#b83a34}.n.prod .ic-db .f{fill:#f6b7b2}
.n.staging .ic-db{color:#a8770d}.n.staging .ic-db .f{fill:#fbdf94}
.win .i{color:#5a6577!important}.off .i{color:#a9b2bf!important}.off .i .f{fill:#e3e8ee!important}
.primary .i{color:#fff!important}.primary .i .f{fill:transparent!important}
"""

CSS = """
*{box-sizing:border-box;margin:0;padding:0}
body{font:12px/15px 'Ubuntu Sans',system-ui,sans-serif;color:#1d2327;background:#777;overflow:hidden}
.screen{position:absolute;inset:30px 0 0;display:none;flex-direction:column;background:#fff}
.i{width:14px;height:14px;fill:none;stroke:currentColor;stroke-width:1.7;stroke-linecap:round;stroke-linejoin:round;flex:none}
.mono,code{font-family:Meslo,monospace}
td,.n em,.fetch{font-variant-numeric:tabular-nums}
textarea{font-family:inherit}
.grow{flex:1}
.top,.foot,.sub,.filter,.status,.tabs,.ph,.pa,.da,.dh{display:flex;align-items:center;gap:4px}
.top{height:32px;padding:0 6px;background:#f0f0f1;border-bottom:1px solid #c3c4c7}
.top.prod{background:#f7dede;border-bottom-color:#b32d2e}
.sep{width:1px;height:16px;background:#c3c4c7;margin:0 3px}
.b{height:22px;display:inline-flex;align-items:center;justify-content:center;gap:4px;padding:0 7px;font:inherit;color:#1d2327;background:#f6f7f7;border:1px solid #8c8f94;border-radius:3px}
.b.ghost{background:none;border-color:transparent;padding:0 4px}
.b.primary{background:#2f4cd6;border-color:#2f4cd6;color:#fff}
.b.off{color:#a7aaad;border-color:#dcdcde;background:none}.b.ghost.off{border-color:transparent}
.sel{height:22px;display:inline-flex;align-items:center;gap:5px;padding:0 6px;background:#fff;border:1px solid #8c8f94;border-radius:3px}
.sel.wide{min-width:150px}.sel.wide .i:last-child{margin-left:auto}
.env{font-weight:600;font-size:11px;padding:0 6px;border-radius:3px;border:1px solid #c3c4c7}
.env.prod{background:#b32d2e;border-color:#b32d2e;color:#fff}
.win{display:flex;gap:14px;padding:0 6px 0 14px}
.mid{flex:1;display:flex;min-height:0}
.nav{width:264px;background:#fff;color:#1d2327;border-right:1px solid #c3c4c7;display:flex;flex-direction:column;position:relative}
.nav input{margin:5px;height:22px;background:#fff;border:1px solid #8c8f94;border-radius:3px;color:#1d2327;padding:0 6px;font:inherit}
.n{height:18px;display:flex;align-items:center;gap:5px;white-space:nowrap;padding-right:6px}
.n em{margin-left:auto;font-style:normal;font-size:11px;color:#787c82}
.n.on{background:#dfe5fa}
.n.prod>.i:not(.tw){color:#b32d2e}.n.staging>.i:not(.tw){color:#8a6100}
.tw{width:11px;height:11px;color:#8c8f94}.n .tw{flex:none}
.work{flex:1;display:flex;flex-direction:column;min-width:0}
.tabs{height:26px;gap:0;background:#f0f0f1;border-bottom:1px solid #c3c4c7;align-items:flex-end;padding-left:4px}
.tab{height:23px;display:flex;align-items:center;gap:5px;padding:0 8px;border:1px solid transparent;border-bottom:0;color:#50575e}
.tab.on{background:#fff;border-color:#c3c4c7;border-radius:3px 3px 0 0;color:#1d2327;font-weight:600;height:24px;margin-bottom:-1px}
.tab.prod.on{border-top:2px solid #b32d2e;background:#fdf0f0}
.close{width:11px;height:11px;color:#8c8f94}
.sub{height:28px;padding:0 6px;gap:14px;border-bottom:1px solid #c3c4c7}
.seg{display:flex;border:1px solid #8c8f94;border-radius:3px;overflow:hidden;height:20px}
.seg span{padding:0 9px;line-height:18px;border-right:1px solid #8c8f94}.seg span:last-child{border:0}
.seg span.on{background:#2f4cd6;color:#fff;font-weight:600}
.crumbs{display:flex;align-items:center;gap:3px}.crumbs a{color:#2f4cd6}
.filter{height:28px;padding:0 6px;border-bottom:1px solid #c3c4c7;color:#50575e}
.filter .box{flex:1;height:22px;border:1px solid #8c8f94;border-radius:3px;line-height:20px;padding:0 6px;color:#1d2327;white-space:nowrap}
.hint{color:#787c82}
.grid{flex:1;overflow:auto;min-height:0;min-width:0}
table{border-collapse:collapse;white-space:nowrap}
th{height:19px;background:#f0f0f1;border:1px solid #c3c4c7;border-top:0;padding:0 8px;text-align:left;font-weight:400}
th b{font-weight:600}th small{color:#646970;margin-left:6px;font-size:11px}
th .i{width:12px;height:12px;vertical-align:-2px}.pk{color:#8a6100;margin-right:4px}.ord{margin-left:6px;color:#2f4cd6}
td{height:18px;line-height:17px;padding:0 6px;border:1px solid #dcdcde;font-size:12px}
tbody tr:nth-child(even) td{background:#f6f7f7}
td.rn,th.rn{background:#f0f0f1!important;color:#646970;text-align:right;min-width:34px}
td.num{text-align:right}td.null{color:#787c82}
td.mod{background:#fcefc0!important}
td.cur{outline:2px solid #2f4cd6;outline-offset:-2px;background:#e4e9fb!important}
tr.del td{background:#f7dede!important;text-decoration:line-through;color:#8a2424}
.foot{height:28px;padding:0 6px;border-top:1px solid #c3c4c7;background:#f0f0f1;white-space:nowrap;overflow:hidden}
.fetch{height:22px;line-height:20px;border:1px solid #8c8f94;border-radius:3px;background:#fff;padding:0 6px;width:48px;text-align:right}
.status{height:20px;padding:0 8px;background:#f0f0f1;color:#50575e;border-top:1px solid #c3c4c7;font-size:11px}
.editor{height:172px;display:flex}
.rail{width:28px;background:#f0f0f1;border-right:1px solid #c3c4c7;display:flex;flex-direction:column;align-items:center;gap:4px;padding-top:4px;color:#2f4cd6}
.rail .b{color:#2f4cd6}
.code{flex:1;padding-top:4px;overflow:auto}
.tree{flex:1;min-height:0;overflow:auto}
.ln{display:flex;height:15px;line-height:15px}.ln>span{width:30px;text-align:right;padding-right:10px;color:#8c8f94;font-size:11px}
.ln.cur code{background:#eef1fd;flex:1}
code k{color:#2f4cd6;font-weight:600}code s{color:#1c6b32;text-decoration:none}code d{color:#8a4b00}code c{color:#646970}
.split{height:5px;background:#f0f0f1;border-block:1px solid #c3c4c7}
.withpanel{flex:1;display:flex;min-height:0}
.panel{width:272px;border-left:1px solid #c3c4c7;background:#f0f0f1;display:flex;flex-direction:column;gap:6px;padding:6px}
.ph{justify-content:space-between}.pt{font-weight:600}
textarea{height:150px;border:1px solid #8c8f94;border-radius:3px;padding:3px 5px;font-size:12px;line-height:15px;resize:none}
.menu{position:absolute;width:204px;background:#fff;border:1px solid #8c8f94;border-radius:3px;padding:3px 0;z-index:5}
.mi{height:19px;display:flex;align-items:center;padding:0 10px}.mi.on{background:#2f4cd6;color:#fff}.mi.on kbd,.mi.on .tw{color:#fff}
kbd{font:11px system-ui,sans-serif;color:#646970}
.menu hr{border:0;border-top:1px solid #dcdcde;margin:3px 0}
.shade{position:absolute;inset:0;background:rgba(0,0,0,.35);z-index:6}
.dialog{position:absolute;left:calc(50% - 250px);top:150px;width:500px;background:#fff;border:1px solid #50575e;border-radius:3px;z-index:7}
.dh{height:28px;padding:0 8px;background:#f0f0f1;border-bottom:1px solid #c3c4c7}
.dtabs{display:flex;gap:16px;padding:0 12px;height:28px;align-items:center;border-bottom:1px solid #dcdcde;color:#50575e}
.dtabs .on{color:#1d2327;font-weight:600;border-bottom:2px solid #2f4cd6;line-height:26px}
.form{display:grid;grid-template-columns:110px 1fr;gap:6px 10px;padding:12px;align-items:center}
.form label{text-align:right;color:#50575e}
.form input{height:24px;border:1px solid #8c8f94;border-radius:3px;padding:0 6px;font:inherit;width:100%}
.row{display:flex;gap:8px;align-items:center}.row .port{width:70px}
.ck{display:flex;align-items:center;gap:6px}
.c{width:13px;height:13px;border:1px solid #8c8f94;border-radius:2px;display:inline-flex}.c.on{background:#2f4cd6;border-color:#2f4cd6;color:#fff}.c .i{width:11px;height:11px;stroke-width:3}
.da{padding:8px 12px;border-top:1px solid #c3c4c7;background:#f0f0f1}
.bar{position:absolute;inset:0 0 auto;height:30px;display:flex;align-items:center;gap:4px;padding:0 8px;background:#1d2327;color:#a7aaad}
.bar b{font-weight:600;margin:0 4px 0 12px}
.bar label{color:#fff;padding:2px 10px;border-radius:3px;cursor:pointer}
.bar label:has(input:checked){background:#f5a623;color:#1d2327}
.bar input{position:absolute;opacity:0;pointer-events:none}
"""


def font_face(file, weight):
    data = b64encode(Path(__file__).parents[2].joinpath("crates/raica-ui/assets/fonts", file).read_bytes()).decode()
    return f"@font-face{{font-family:Meslo;font-weight:{weight};src:url(data:font/ttf;base64,{data})}}"


def choices(group, items):
    return "".join(f'<label><input type="radio" name="{group}" id="{group}-{key}" {"checked" if i == 0 else ""}>{label}</label>' for i, (key, label) in enumerate(items))


def build():
    screens = [screen_data(), screen_sql(), screen_prod(), screen_connection()]
    body = ""
    for name, top, nav, tab_bar, main, overlay, bottom in screens:
        body += f'<section class="screen" id="{name.lower()}">{top}<div class="mid">{nav}<div class="work">{tab_bar}{main}</div></div>{bottom}{overlay}</section>'
    bar = "<b>Màn hình</b>" + choices("s", [(s[0].lower(), s[0]) for s in screens])
    css = font_face("MesloWide105-Regular.ttf", 400) + font_face("MesloWide105-Bold.ttf", 600) + CSS + ICON_COLORS + CLASSIC
    css += "".join(f":root:has(#s-{s[0].lower()}:checked) #{s[0].lower()}{{display:flex}}\n" for s in screens)
    page = f"<!doctype html><meta charset='utf-8'><title>Raica prototype</title><style>{css}</style><div class='bar'>{bar}</div>{body}"
    Path(__file__).with_name("index.html").write_text(page, encoding="utf-8")


if __name__ == "__main__":
    build()
