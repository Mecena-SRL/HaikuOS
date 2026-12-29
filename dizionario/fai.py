#!/usr/bin/env python3
"""Fa il file del Dizionario (formato in src/lib.rs, dati e licenze in docs/dizionario.md).
  fai.py tutto CARTELLA USCITA   da it-dictionary.json, wn-data-ita.tab, wn-data-eng.tab e coppie.txt
  fai.py piccolo coppie.txt USCITA   solo le coppie scritte da noi (dentro il kernel)"""
import collections, json, os, re, struct, sys, zlib

PIEGA = str.maketrans("àáâäãèéêëìíîïòóôöõùúûüçñ’", "aaaaaeeeeiiiiooooouuuucn'")
BLOCCO, MAX_VOCE = 16 << 10, 12 << 10
TIPI = {"sost": "sostantivo", "verb": "verbo", "agg": "aggettivo", "avv": "avverbio", "nome": "nome proprio",
        "loc nom": "locuzione", "acron": "sigla", "espr": "espressione", "pref": "prefisso", "suff": "suffisso",
        "inter": "interiezione", "cong": "congiunzione", "prep": "preposizione", "pronome": "pronome",
        "art": "articolo", "loc avv": "locuzione avverbiale", "loc agg": "locuzione aggettivale",
        "loc verb": "locuzione verbale", "agg num": "numerale", "card": "numerale", "ord": "numerale",
        "verb form": "voce del verbo", "sost form": "forma del sostantivo", "agg form": "forma dell'aggettivo"}
GENERE = {"m": "maschile", "f": "femminile", "m sing": "maschile singolare", "f sing": "femminile singolare",
          "m pl": "maschile plurale", "f pl": "femminile plurale", "m plur": "maschile plurale",
          "f plur": "femminile plurale", "m inv": "maschile invariabile", "f inv": "femminile invariabile",
          "inv": "invariabile"}

# Le fonti e gli avvisi che le licenze vogliono in ogni copia: una voce del dizionario (☰, «Fonti e licenze»).
FONTI = [
    "PDefinizioni",
    "DDal Wikizionario in italiano (it.wiktionary.org), autori del Wikizionario, licenza CC BY-SA 4.0 (creativecommons.org/licenses/by-sa/4.0). Testo ripulito e compattato; questo file di parole è distribuito con la stessa licenza.",
    "PTraduzioni",
    "DMultiWordNet (multiwordnet.fbk.eu), Fondazione Bruno Kessler, licenza CC BY 3.0.",
    "DWordNet 3.0 Copyright 2006 by Princeton University. All rights reserved.",
    "EPermission to use, copy, modify and distribute this software and database and its documentation for any purpose and without fee or royalty is hereby granted, provided that you agree to comply with the following copyright notice and statements, including the disclaimer.",
    "ETHIS SOFTWARE AND DATABASE IS PROVIDED \"AS IS\" AND PRINCETON UNIVERSITY MAKES NO REPRESENTATIONS OR WARRANTIES, EXPRESS OR IMPLIED. BY WAY OF EXAMPLE, BUT NOT LIMITATION, PRINCETON UNIVERSITY MAKES NO REPRESENTATIONS OR WARRANTIES OF MERCHANTABILITY OR FITNESS FOR ANY PARTICULAR PURPOSE OR THAT THE USE OF THE LICENSED SOFTWARE, DATABASE OR DOCUMENTATION WILL NOT INFRINGE ANY THIRD PARTY PATENTS, COPYRIGHTS, TRADEMARKS OR OTHER RIGHTS.",
]


def piega(s):
    return s.lower().translate(PIEGA).encode()

def pulito(s):
    s = re.sub(r"##([^#]+)##\s*", r"(\1) ", s).replace("**", ":").replace("\t", " ")
    return re.sub(r"\s+", " ", s).strip(" ,;")

def italiana(v, forma):
    r, m = [], v["meta"]
    if not forma:
        p = " · ".join(filter(None, ["/" + m["ipa"][0] + "/" if m.get("ipa") else "", "-".join(m.get("sill") or [])]))
        if p:
            r.append("I" + p)
    for k, s in v["meanings"].items():
        t = k.rsplit("_", 1)[0]
        r.append("P" + " ".join(filter(None, [TIPI.get(t, t), GENERE.get(s["morpho"], "")])))
        for riga in s["glossa"].split("\n"):
            esempi = re.findall(r"\[ESEMPIO:\s*([^\]]*)\]", riga)
            d = pulito(re.sub(r"\[ESEMPIO:[^\]]*\]?", "", riga))
            if d:
                r.append("D" + d)
            if not t.endswith("form"):
                r += ["E" + pulito(e) for e in esempi[:2] if pulito(e)]
    if not forma:
        for tag, k in (("S", "sin"), ("A", "ant")):
            r += [tag + pulito(x) for x in (m.get(k) or [])[:8] if pulito(x)]
        e = pulito(str(m.get("etim") or ""))
        if e:
            r.append("O" + e)
    return r

def corpo(righe):
    b = "\n".join(righe).encode()
    if len(b) > MAX_VOCE:
        b = b[:b.rfind(b"\n", 0, MAX_VOCE)]
    return b

def tabella(voci, out):
    """Scrive i blocchi in `out` e torna l'indice."""
    indice, blocco, primo = [], b"", None
    def chiudi():
        z = zlib.compressobj(9, zlib.DEFLATED, -15)
        c = z.compress(blocco) + z.flush()
        indice.append(struct.pack("<IHHB", len(out), len(c), len(blocco), len(primo)) + primo)
        out.extend(c)
    for k in sorted(voci, key=lambda k: (piega(k), k.encode())):
        b, n = corpo(voci[k]), k.encode()
        rec = struct.pack("<BH", len(n), len(b)) + n + b
        if blocco and len(blocco) + len(rec) > BLOCCO:
            chiudi()
            blocco = b""
        if not blocco:
            primo = piega(k)[:63]
        blocco += rec
    if blocco:
        chiudi()
    return b"".join(indice), len(indice)

BIT = 1 << 23  # il filtro delle parole per il correttore: 1 MB, undici bit per parola


def fnv(b, h):
    for c in b:
        h = (h ^ c) * 16777619 & 0xFFFFFFFF
    return h


def filtro(parole):
    """Filtro di Bloom (lo legge haiku-testo, parole.rs)."""
    f = bytearray(BIT // 8)
    for w in parole:
        b = w.encode()
        a, d = fnv(b, 2166136261), fnv(b, 0x9747B28C) | 1
        for i in range(11):
            k = (a + i * d) % BIT
            f[k >> 3] |= 1 << (k & 7)
    return f


def lettere(s):
    return re.findall(r"[^\W\d_]+", s.lower())


def scrivi(tabelle, dest, parole=None):
    out = bytearray(b"HDZ1" + bytes(len(tabelle) * 10 + 8))
    for i, v in enumerate(tabelle):
        ind, n = tabella(v, out)
        struct.pack_into("<IIH", out, 4 + i * 10, len(out), len(ind), n)
        out.extend(ind)
    if parole:
        f = filtro(parole)
        struct.pack_into("<II", out, 4 + len(tabelle) * 10, len(out), len(f))
        out.extend(f)
    open(dest, "wb").write(out)
    print(dest, len(out), "byte,", " + ".join(str(len(t)) for t in tabelle), "voci")

def coppie(path):
    return [r.split("\t") for r in open(path, encoding="utf-8").read().splitlines() if "\t" in r]

def wordnet(path, lingua):
    d = collections.defaultdict(list)
    for r in open(path, encoding="utf-8"):
        p = r.rstrip("\n").split("\t")
        if len(p) == 3 and p[1] in (lingua + ":lemma", "lemma"):
            d[p[0]].append(p[2].replace("_", " "))
    return d

def traduzioni(da, a):
    """parola di `da` -> parole di `a`: prima quelle che condividono più significati."""
    t = collections.defaultdict(collections.Counter)
    for s, parole in da.items():
        for w in parole:
            for i, x in enumerate(a.get(s, [])):
                if len(w.encode()) < 64:
                    t[w][x] += 100 - min(i, 9)
    return {w: [x for x, _ in c.most_common(8)] for w, c in t.items()}

def main():
    if sys.argv[1] == "piccolo":
        it, en = {}, collections.defaultdict(list)
        for i, e in coppie(sys.argv[2]):
            it[i] = ["T" + e]
            en[e].append(i)
        scrivi([it, {e: ["T" + ", ".join(v)] for e, v in en.items()}], sys.argv[3])
        return
    da, dest = sys.argv[2:]
    qui = os.path.dirname(os.path.abspath(__file__))
    wi, we = wordnet(os.path.join(da, "wn-data-ita.tab"), "ita"), wordnet(os.path.join(da, "wn-data-eng.tab"), "eng")
    ie, ei = traduzioni(wi, we), traduzioni(we, wi)
    for i, e in coppie(os.path.join(qui, "dati/coppie.txt")):
        for d, k, v in ((ie, i, e), (ei, e, i)):
            d[k] = [v] + [x for x in d.get(k, []) if x != v]
    it = {}
    for w, v in json.load(open(os.path.join(da, "it-dictionary.json"), encoding="utf-8")).items():
        if 0 < len(w.encode()) < 64:
            r = italiana(v, all(k.rsplit("_", 1)[0].endswith("form") for k in v["meanings"]))
            if r:
                it[w] = r
    for w, t in ie.items():
        r = it.setdefault(w, [])
        # Dopo la pronuncia.
        r.insert(int(bool(r) and r[0].startswith("I")), "T" + ", ".join(t))
    # Le parole buone: le voci, le inglesi e ciò che le definizioni ripetono almeno tre volte (forme che
    # non hanno una voce loro).
    usate = collections.Counter(w for r in it.values() for x in r if x[0] in "DE" for w in lettere(x[1:]))
    buone = {w for k in (*it, *ei) for w in lettere(k)} | {w for w, n in usate.items() if n >= 3}
    it["Fonti e licenze"] = FONTI
    scrivi([it, {w: ["T" + ", ".join(t)] for w, t in ei.items()}], dest, buone)
    print(len(buone), "parole nel filtro")

main()
