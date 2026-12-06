#!/usr/bin/env python3
"""The osada wiki (wiki.example.org): a static site from the Markdown in pages/.

    python3 -I docs/site/build.py [out folder]        # default: docs/site/out

toc.txt orders the pages: "[caption]" lines start a section of the menu, a page's path
(pages/<path>.md, without .md) follows, indented two spaces under its parent. Every page
starts with "# Title". The Markdown is the plain kind: headings, paragraphs, lists (nested by
indentation), ``` code, tables, **bold**, *italic*, `code`, [links](/path/of/page#anchor) and
![pictures](/img/x.png) (a leading / is the site's root, made relative here), and blocks:

    ::: note | tip | warning | important [title]
    …Markdown…
    :::
    ::: toctree        (the pages under this one, with their sections)

No dependencies beyond Python 3.8's standard library.
"""
import html
import json
import os
import re
import shutil
import sys
import time
import unicodedata

HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.abspath(sys.argv[1]) if len(sys.argv) > 1 else os.path.join(HERE, "out")
e = html.escape


def version():
    try:
        with open(os.path.join(HERE, "..", "..", "Cargo.toml")) as f:
            m = re.search(r'^version\s*=\s*"([^"]+)"', f.read(), re.M)
            return m.group(1) if m else ""
    except OSError:
        return ""


VERSION = version()


# ---------------------------------------------------------------- the pages and their order

class Page:
    def __init__(self, path, caption, parent, depth):
        self.path, self.caption, self.parent, self.depth = path, caption, parent, depth
        self.children = []
        with open(os.path.join(HERE, "pages", path + ".md"), encoding="utf-8") as f:
            self.src = f.read()
        m = re.match(r"# (.+)\n", self.src)
        if not m:
            sys.exit(f"pages/{path}.md: the first line must be '# Title'")
        self.title = m.group(1).strip()
        self.body = self.src[m.end():]
        self.sections = []  # (id, text) of its ## headings, filled by render
        self.url = path + ".html"


def read_toc():
    pages, order, captions = {}, [], []
    stack = []
    caption = None
    with open(os.path.join(HERE, "toc.txt"), encoding="utf-8") as f:
        for n, line in enumerate(f, 1):
            if not line.strip() or line.lstrip().startswith("#"):
                continue
            m = re.match(r"\[(.+)\]\s*$", line)
            if m:
                caption = m.group(1)
                captions.append((caption, []))
                stack = []
                continue
            depth = (len(line) - len(line.lstrip(" "))) // 2
            path = line.strip()
            stack = stack[:depth]
            parent = stack[-1] if stack else None
            p = Page(path, caption, parent, depth)
            if path in pages:
                sys.exit(f"toc.txt:{n}: {path} twice")
            pages[path] = p
            order.append(p)
            if parent:
                parent.children.append(p)
            elif caption is not None:
                captions[-1][1].append(p)
            stack.append(p)
    return pages, order, captions


PAGES, ORDER, CAPTIONS = read_toc()


def rel(cur, target):
    """the link from page path cur to the site-root path target"""
    base = os.path.dirname(cur)
    return os.path.relpath(target, base or ".").replace(os.sep, "/")


def fix_url(u, cur):
    if re.match(r"^(https?:|mailto:|#)", u) or not u.startswith("/"):
        return u
    path, _, anchor = u[1:].partition("#")
    if path == "" or path.endswith("/"):
        path += "index"
    if not os.path.splitext(path)[1]:
        if path not in PAGES:
            sys.exit(f"pages/{cur}.md: a link to /{path}, which toc.txt does not have")
        path += ".html"
    return rel(cur, path) + ("#" + anchor if anchor else "")


# ---------------------------------------------------------------- Markdown

def slug(s, used):
    s = unicodedata.normalize("NFKD", re.sub(r"<[^>]+>", "", s))
    s = re.sub(r"[^a-z0-9]+", "-", s.encode("ascii", "ignore").decode().lower()).strip("-") or "s"
    base, i = s, 2
    while s in used:
        s, i = f"{base}-{i}", i + 1
    used.add(s)
    return s


def inline(s, cur):
    codes = []

    def keep(m):
        codes.append("<code>" + e(m.group(2), quote=False) + "</code>")
        return f"\x00{len(codes) - 1}\x00"

    s = re.sub(r"(`+)(.+?)\1", keep, s)
    s = e(s, quote=False)
    s = re.sub(r"!\[([^\]]*)\]\(([^)\s]+)\)",
               lambda m: f'<img src="{e(fix_url(m.group(2), cur))}" alt="{m.group(1)}" loading="lazy">', s)
    s = re.sub(r"\[([^\]]+)\]\(([^)\s]+)\)", lambda m: link(m.group(1), m.group(2), cur), s)
    s = re.sub(r"&lt;(https?://[^\s&]+)&gt;", lambda m: link(m.group(1), m.group(1), cur), s)
    s = re.sub(r"\*\*(.+?)\*\*", r"<strong>\1</strong>", s)
    s = re.sub(r"(?<![\w*])\*(?![\s*])(.+?)(?<![\s*])\*(?![\w*])", r"<em>\1</em>", s)
    s = s.replace(" -- ", " – ")
    return re.sub(r"\x00(\d+)\x00", lambda m: codes[int(m.group(1))], s)


def link(text, url, cur):
    u = fix_url(html.unescape(url), cur)
    ext = ' class="ext"' if re.match(r"https?:", u) else ""
    return f'<a href="{e(u)}"{ext}>{text}</a>'


LIST = re.compile(r"([-*]|\d+\.) ")
STARTS = re.compile(r"(#{1,4} |```|:::|\||([-*]|\d+\.) |> |---\s*$)")


class Doc:
    def __init__(self, page):
        self.page, self.used, self.sections = page, set(), []

    def render(self, text):
        return self.blocks(text.split("\n"))

    def blocks(self, lines):
        out, i, n = [], 0, len(lines)
        while i < n:
            l = lines[i]
            if not l.strip():
                i += 1
                continue
            if l.startswith("```"):
                lang = l[3:].strip()
                j = i + 1
                while j < n and not lines[j].startswith("```"):
                    j += 1
                code = "\n".join(lines[i + 1:j])
                cls = f' class="lang-{e(lang)}"' if lang else ""
                out.append(f'<div class="code"><pre><code{cls}>{e(code, quote=False)}</code></pre></div>')
                i = j + 1
                continue
            m = re.match(r"(#{2,4}) (.+)", l)
            if m:
                lvl, text = len(m.group(1)), m.group(2).strip()
                h = inline(text, self.page.path)
                hid = slug(h, self.used)
                if lvl == 2:
                    self.sections.append((hid, re.sub(r"<[^>]+>", "", h)))
                out.append(f'<h{lvl} id="{hid}">{h}<a class="headerlink" href="#{hid}" title="link to this section">¶</a></h{lvl}>')
                i += 1
                continue
            if l.startswith(":::"):
                kind, _, title = l[3:].strip().partition(" ")
                j, depth = i + 1, 0
                while j < n:
                    s = lines[j].strip()
                    if s.startswith(":::") and s != ":::":
                        depth += 1
                    elif s == ":::":
                        if depth == 0:
                            break
                        depth -= 1
                    j += 1
                inner = lines[i + 1:j]
                if kind == "toctree":
                    out.append(self.toctree())
                else:
                    t = inline(title, self.page.path) if title else kind
                    out.append(f'<div class="admonition {e(kind)}"><p class="admonition-title"><span class="grip">::</span> {t}</p>'
                               f'<div class="adm-body">{self.blocks(inner)}</div></div>')
                i = j + 1
                continue
            if l.startswith("|"):
                j = i
                while j < n and lines[j].startswith("|"):
                    j += 1
                out.append(self.table(lines[i:j]))
                i = j
                continue
            if l.startswith("> "):
                j = i
                while j < n and lines[j].startswith(">"):
                    j += 1
                out.append("<blockquote>" + self.blocks([x[2:] for x in lines[i:j]]) + "</blockquote>")
                i = j
                continue
            if re.match(r"---\s*$", l):
                out.append("<hr>")
                i += 1
                continue
            if LIST.match(l):
                j = i + 1
                while j < n:
                    s = lines[j]
                    if not s.strip():
                        k = j
                        while k < n and not lines[k].strip():
                            k += 1
                        if k < n and (lines[k].startswith(" ") or LIST.match(lines[k])) and \
                                bool(re.match(r"\d", lines[k])) == bool(re.match(r"\d", l)):
                            j = k
                            continue
                        break
                    if not s.startswith(" ") and not LIST.match(s):
                        break
                    if not s.startswith(" ") and bool(re.match(r"\d", s)) != bool(re.match(r"\d", l)):
                        break
                    j += 1
                out.append(self.list(lines[i:j]))
                i = j
                continue
            j = i + 1
            while j < n and lines[j].strip() and not STARTS.match(lines[j]):
                j += 1
            out.append("<p>" + inline(" ".join(x.strip() for x in lines[i:j]), self.page.path) + "</p>")
            i = j
        return "\n".join(out)

    def list(self, lines):
        ordered = bool(re.match(r"\d", lines[0]))
        items = []
        for l in lines:
            m = LIST.match(l)
            if m and not l.startswith(" "):
                items.append([l[m.end():]])
            else:
                items[-1].append(re.sub(r"^ {1,3}", "", l))
        parts = []
        for it in items:
            loose = any(not x.strip() for x in it[:-1]) and any(x.strip() and not x.startswith(" ") and not LIST.match(x) for x in it[1:])
            body = self.blocks(it)
            if not loose and body.startswith("<p>"):
                end = body.find("</p>")
                body = body[3:end] + body[end + 4:]
            parts.append(f"<li>{body}</li>")
        tag = "ol" if ordered else "ul"
        return f"<{tag}>" + "".join(parts) + f"</{tag}>"

    def table(self, rows):
        def cells(r):
            r = r.strip()
            r = r[1:] if r.startswith("|") else r
            r = r[:-1] if r.endswith("|") else r
            return [c.strip() for c in re.split(r"(?<!\\)\|", r)]
        head = cells(rows[0])
        body = [cells(r) for r in rows[2:]] if len(rows) > 1 and re.match(r"^\|?[\s:|-]+\|?$", rows[1]) else [cells(r) for r in rows[1:]]
        ins = lambda c: inline(c.replace("\\|", "|"), self.page.path)
        th = "".join(f"<th>{ins(c)}</th>" for c in head)
        tb = "".join("<tr>" + "".join(f"<td>{ins(c)}</td>" for c in r) + "</tr>" for r in body)
        return f'<div class="tablewrap"><table class="x11"><thead><tr>{th}</tr></thead><tbody>{tb}</tbody></table></div>'

    def toctree(self):
        p = self.page
        if not p.children and p.path == "index":
            out = []
            for cap, tops in CAPTIONS:
                sub = "".join(f'<li><a href="{e(rel(p.path, c.url))}">{e(c.title)}</a>' +
                              (" <span class=\"dim\">· " + e(", ".join(k.title for k in c.children)) + "</span>" if c.children else "") +
                              "</li>" for c in tops)
                out.append(f'<li><span class="cap">{e(cap)}</span><ul class="tops">{sub}</ul></li>')
            return '<div class="toctree-wrapper home"><ul>' + "".join(out) + "</ul></div>"
        items = []
        for c in p.children:
            sub = "".join(f'<li><a href="{e(rel(p.path, c.url))}#{hid}">{e(t)}</a></li>' for hid, t in c.sections)
            items.append(f'<li><a href="{e(rel(p.path, c.url))}">{e(c.title)}</a>' + (f"<ul>{sub}</ul>" if sub else "") + "</li>")
        return '<div class="toctree-wrapper"><ul>' + "".join(items) + "</ul></div>"


# ---------------------------------------------------------------- the frame

def ancestors(p):
    a = []
    while p.parent:
        p = p.parent
        a.insert(0, p)
    return a


def nav(cur):
    open_ = set(id(x) for x in ancestors(cur)) | {id(cur)}

    def item(p, lvl):
        here = p is cur
        cls = [f"l{lvl}"] + (["current"] if id(p) in open_ else [])
        a = f'<a class="{"current" if here else ""}" href="{e(rel(cur.path, p.url))}">{e(p.title)}</a>'
        sub = ""
        if id(p) in open_:
            kids = [item(c, lvl + 1) for c in p.children]
            if here:
                kids = [f'<li class="l{lvl + 1} sec"><a href="#{hid}">{e(t)}</a></li>' for hid, t in p.sections] + kids
            if kids:
                sub = "<ul>" + "".join(kids) + "</ul>"
        return f'<li class="{" ".join(cls)}">{a}{sub}</li>'

    out = []
    for cap, tops in CAPTIONS:
        out.append(f'<p class="caption">{e(cap)}</p><ul>' + "".join(item(p, 1) for p in tops) + "</ul>")
    return "\n".join(out)


TEMPLATE = """<!doctype html>
<html lang="en" class="theme-night"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title} — osada wiki</title>
<meta name="description" content="{desc}">
<link rel="icon" href="{root}_static/favicon.svg" type="image/svg+xml">
<link rel="stylesheet" href="{root}_static/wiki.css?v={v}">
<script>try{{var s=JSON.parse(localStorage.getItem('x11.theme'))||{{}};var r=document.documentElement;if(s.theme==='day'){{r.classList.remove('theme-night');r.classList.add('theme-day')}}if(/^#[0-9a-f]{{6}}$/i.test(s.accent||''))r.style.setProperty('--accent',s.accent)}}catch(e){{}}</script>
<script defer src="{root}_static/wiki.js?v={v}"></script>
</head><body data-root="{root}">
<div id="mtop"><button type="button" id="navbtn" aria-label="menu">☰</button><a class="brand" href="{root}index.html">osada <small>// wiki</small></a></div>
<aside id="side">
<div class="side-head">
<a class="brand" href="{root}index.html">osada <small>// wiki</small></a>
<div class="ver">{version}</div>
<form class="search" action="{root}search.html" method="get" role="search"><input type="search" name="q" placeholder="search the wiki" aria-label="search the wiki"></form>
</div>
<nav class="side-nav" aria-label="contents">
{nav}
</nav>
<div class="side-foot" data-x11-controls><button type="button" class="x11-mode">night</button><span class="lbl">accent</span><input type="color" class="x11-accent" value="#3b8a3e" aria-label="accent colour"></div>
</aside>
<div id="shade"></div>
<main id="main">
<div class="win page">
<div class="titlebar crumbs"><span class="grip">::</span><nav aria-label="breadcrumbs">{crumbs}</nav><span class="spacer"></span>{source}</div>
<article class="doc body">
{body}
</article>
</div>
{prevnext}
<footer><p>© 2026 th3rumbl3m4t0r. osada is free software under the <a href="{root}project/license.html">GNU AGPL-3.0</a>.
Packages: <a class="ext" href="https://repo.th3rumbl3.com/">repo.th3rumbl3.com</a>. This wiki is built from <code>docs/site</code> in osada's sources ({built}).</p></footer>
</main>
</body></html>
"""


def page_html(p, body, i):
    root = rel(p.path, "x")[:-1]
    crumbs = [f'<a href="{e(root)}index.html">wiki</a>']
    if p.caption and p.path != "index":
        crumbs.append(f"<span>{e(p.caption)}</span>")
    for a in ancestors(p):
        crumbs.append(f'<a href="{e(rel(p.path, a.url))}">{e(a.title)}</a>')
    if p.path != "index":
        crumbs.append(f'<span class="here">{e(p.title)}</span>')
    pn = []
    if i > 0:
        q = ORDER[i - 1]
        pn.append(f'<a class="btn prev" href="{e(rel(p.path, q.url))}" rel="prev">« {e(q.title)}</a>')
    pn.append('<span class="spacer"></span>')
    if i + 1 < len(ORDER):
        q = ORDER[i + 1]
        pn.append(f'<a class="btn next" href="{e(rel(p.path, q.url))}" rel="next">{e(q.title)} »</a>')
    desc = re.sub(r"\s+", " ", re.sub(r"<[^>]+>", "", body.split("</p>")[0]))[:160]
    return TEMPLATE.format(
        title=e(p.title), desc=e(html.unescape(desc)), root=e(root), v=STAMP, version=e("osada " + VERSION),
        nav=nav(p), crumbs=" » ".join(crumbs),
        source=f'<a class="src" href="{e(root)}_sources/{e(p.path)}.md.txt">view source</a>' if p.path in PAGES else "",
        body=f"<h1>{inline(p.title, p.path)}</h1>\n{body}", prevnext=f'<div class="prevnext">{"".join(pn)}</div>',
        built=time.strftime("%Y-%m-%d", time.gmtime()))


def plain(h):
    t = re.sub(r'<a class="headerlink"[^>]*>¶</a>', "", h)
    t = re.sub(r"<(pre|code)[^>]*>", " ", t)
    t = re.sub(r"<[^>]+>", " ", t)
    return re.sub(r"\s+", " ", html.unescape(t)).strip()


STAMP = ""


def main():
    global STAMP
    with open(os.path.join(HERE, "theme", "wiki.css"), "rb") as f:
        css = f.read()
    with open(os.path.join(HERE, "theme", "wiki.js"), "rb") as f:
        js = f.read()
    import hashlib
    STAMP = hashlib.sha256(css + js).hexdigest()[:10]
    if os.path.isdir(OUT):
        shutil.rmtree(OUT)
    os.makedirs(OUT)
    # sections first: the toctrees and the menu need every page's
    docs = {}
    for p in ORDER:
        d = Doc(p)
        docs[p.path] = (d, None)
        d.render(p.body)
        p.sections = d.sections
    index = []
    for i, p in enumerate(ORDER):
        d = Doc(p)
        body = d.render(p.body)
        dst = os.path.join(OUT, p.url)
        os.makedirs(os.path.dirname(dst), exist_ok=True)
        with open(dst, "w", encoding="utf-8") as f:
            f.write(page_html(p, body, i))
        src = os.path.join(OUT, "_sources", p.path + ".md.txt")
        os.makedirs(os.path.dirname(src), exist_ok=True)
        with open(src, "w", encoding="utf-8") as f:
            f.write(p.src)
        index.append({"t": p.title, "u": p.url, "c": p.caption or "",
                      "h": [[hid, t] for hid, t in d.sections], "x": plain(body)})
    # the search page: a page like the others, its list made in the browser from search.json
    sp = Page.__new__(Page)
    sp.path, sp.caption, sp.parent, sp.depth, sp.children = "search", None, None, 0, []
    sp.title, sp.url, sp.sections = "Search", "search.html", []
    body = ('<form class="bigsearch" action="search.html" method="get"><input type="search" name="q" id="q" autofocus '
            'placeholder="words to look for"> <button type="submit">search</button></form>'
            '<p id="search-state" class="dim">Type a few words: every page with all of them is listed, the best first.</p>'
            '<ol id="search-results" class="search-results"></ol>')
    out = page_html(sp, body, -1).replace('<div class="prevnext"><span class="spacer"></span><a class="btn next"', '<div class="prevnext" hidden><a class="btn next"')
    with open(os.path.join(OUT, "search.html"), "w", encoding="utf-8") as f:
        f.write(out)
    np = Page.__new__(Page)
    np.path, np.caption, np.parent, np.depth, np.children = "404", None, None, 0, []
    np.title, np.url, np.sections = "Not here", "404.html", []
    out = page_html(np, '<p>There is no such page in the wiki (any more). The menu on the left has them all, or '
                        '<a href="search.html">search</a>.</p>', -1)
    with open(os.path.join(OUT, "404.html"), "w", encoding="utf-8") as f:
        f.write(out.replace('href="', 'href="/').replace('href="/http', 'href="http').replace('href="/#', 'href="#')
                .replace('src="', 'src="/').replace('data-root=""', 'data-root="/"'))
    with open(os.path.join(OUT, "search.json"), "w", encoding="utf-8") as f:
        json.dump(index, f, ensure_ascii=False, separators=(",", ":"))
    st = os.path.join(OUT, "_static")
    os.makedirs(st)
    for name in os.listdir(os.path.join(HERE, "theme")):
        shutil.copy(os.path.join(HERE, "theme", name), st)
    if os.path.isdir(os.path.join(HERE, "img")):
        shutil.copytree(os.path.join(HERE, "img"), os.path.join(OUT, "img"))
    with open(os.path.join(OUT, "robots.txt"), "w") as f:
        f.write("User-agent: *\nAllow: /\n")
    words = sum(len(x["x"].split()) for x in index)
    print(f"{len(ORDER)} pages, {words} words, in {OUT}")


if __name__ == "__main__":
    main()
