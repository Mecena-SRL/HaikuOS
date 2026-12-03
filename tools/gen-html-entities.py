#!/usr/bin/env python3
"""Genera web/src/html/entities.rs dalla tabella HTML5 di Python (html.entities.html5),
che coincide con https://html.spec.whatwg.org/entities.json."""
import html.entities, sys

items = sorted(html.entities.html5.items())
out = ["//! Riferimenti a carattere con nome dello standard HTML (generato da tools/gen-html-entities.py).",
       "//! Nomi senza `&`; quelli senza `;` sono le forme storiche ammesse senza punto e virgola.",
       "",
       f"pub const ENTITIES: [(&str, &str); {len(items)}] = ["]
def lit(s):
    return '"' + ''.join(c if c.isascii() and c.isprintable() and c not in '"\\' else '\\u{%x}' % ord(c) for c in s) + '"'
for k, v in items:
    out.append(f"    ({lit(k)}, {lit(v)}),")
out.append("];")
open(sys.argv[1], "w").write("\n".join(out) + "\n")
print(len(items))
