#!/usr/bin/env python3
"""Prepara gli strumenti registrati di Diapason dalle raccolte libere (CC0; il Rhodes CC BY).

    python3 -I suite/suoni/fai.py CARTELLA_DELLE_RACCOLTE USCITA [strumento...]

Sceglie poche note e pochi strati, mescola i microfoni della batteria, taglia il silenzio e le
code, chiude ad anello gli archi e scrive `USCITA/<strumento>.sfz` coi suoi campioni in Opus.
Le raccolte le scarica raccolte.sh; licenze in docs/diapason.md §4. Vuole numpy e ffmpeg."""
import glob, os, re, subprocess, sys
from concurrent.futures import ThreadPoolExecutor
import numpy as np

FS = 48000
RAC, USC = sys.argv[1:3]
NOTE = {"c": 0, "d": 2, "e": 4, "f": 5, "g": 7, "a": 9, "b": 11}


def nota(s, ottava=1):
    """`F#3`, `eb2` → numero MIDI; `ottava` 1 dove il Do centrale è C4, 2 dove è C3, 0 dove è C5 (il basso)."""
    n, al, o = re.fullmatch(r"([a-gA-G])([#b]?)(-?\d)", s).groups()
    return NOTE[n.lower()] + {"#": 1, "b": -1, "": 0}[al] + (int(o) + ottava) * 12


def leggi(f):
    r = subprocess.run(["ffmpeg", "-v", "error", "-i", f, "-ac", "2", "-ar", str(FS), "-f", "f32le", "-"], capture_output=True, check=True)
    return np.frombuffer(r.stdout, "<f4").reshape(-1, 2).copy()


def forza(x, sec=0.4):
    """Volume dei primi `sec` secondi dal colpo."""
    return np.sqrt(np.mean(x[: int(sec * FS)] ** 2)) + 1e-9


def attacco(x, db):
    """Da dove comincia il suono: 2 ms prima di superare `db` sotto la punta."""
    m = np.abs(x).max(1)
    return max(0, int(np.argmax(m > m.max() * 10 ** (db / 20))) - FS // 500)


def coda(x, sec, sfuma=0.25):
    x = x[: int(sec * FS)].copy()
    n = min(len(x), int(sfuma * sec * FS))
    x[-n:] *= np.cos(np.linspace(0, np.pi / 2, n))[:, None] ** 2
    return x


def anello(x, da, fino, misto=0.8):
    """Chiude `da..fino` (secondi) ad anello: la fine sfuma in quel che precede l'inizio, dove le due onde
    vanno più d'accordo."""
    a, b, n, largo = int(da * FS), int(min(fino, len(x) / FS) * FS), int(misto * FS), FS // 20
    prima = x[a - n : a]
    b -= largo - int(np.argmax(np.correlate(x[b - n - largo : b].mean(1), prima.mean(1), "valid")))
    dopo, u = x[b - n : b], np.linspace(0, 1, n)[:, None]
    c, s = np.cos(u * np.pi / 2), np.sin(u * np.pi / 2)
    uguali = np.clip((prima * dopo).mean() / np.sqrt((prima**2).mean() * (dopo**2).mean()), 0, 1)
    misti = (dopo * c + prima * s * (forza(dopo, misto) / forza(prima, misto)) ** (1 - u)) / np.sqrt(1 + 2 * uguali * c * s)
    # Un pezzetto dell'inizio dopo la fine: l'Opus ha bisogno di sapere cosa viene.
    return np.concatenate([x[: b - n], misti, x[a : a + FS // 20]]), (a, b - 1)


def scarto(x, r):
    """Di quanti centesimi la registrazione è fuori dalla nota `r`."""
    y = x[FS // 4 :].mean(1)[: 1 << 16]
    s, hz = np.abs(np.fft.rfft(y * np.hanning(len(y)), 1 << 20)), FS / (1 << 20)
    v = []
    for h in (1, 2, 3):
        f = 440 * 2 ** ((r - 69) / 12) * h
        a, b = int(f * 0.97 / hz), int(f * 1.03 / hz)
        i = a + int(np.argmax(s[a:b]))
        v.append((s[i], 1200 * np.log2(i * hz / f)))
    return max(v)[1]


def pulisci(x, hz):
    """Toglie quel che sta sotto `hz`: il rombo della stanza e il ronzio, che un amplificatore tirerebbe su."""
    s, f = np.fft.rfft(x, axis=0), np.fft.rfftfreq(len(x), 1 / FS)
    return np.fft.irfft(s * (0.5 - 0.5 * np.cos(np.pi * np.clip(2 * f / hz - 1, 0, 1)))[:, None], len(x), axis=0).astype("f4")


def tasti(note):
    """Ogni nota registrata copre fin quasi a metà strada verso le vicine."""
    v = sorted(set(note))
    return {n: (0 if i == 0 else (v[i - 1] + n) // 2 + 1, 127 if i + 1 == len(v) else (n + v[i + 1]) // 2) for i, n in enumerate(v)}


class Strumento:
    # Il colpo sul legno e il martello stanno sotto la nota e restano; dove non ci sono, `fondo` si alza.
    fondo = 40

    def __init__(s, nome, kbps=96, **globali):
        s.nome, s.kbps, s.righe, s.lavori = nome, kbps, [], []
        s.globali = globali
        os.makedirs(f"{USC}/{nome}", exist_ok=True)

    def zona(s, file, x, **op):
        if "pitch_keycenter" in op:
            op["tune"] = round(-scarto(x, op["pitch_keycenter"]))
            x = pulisci(x, min(s.fondo, 0.8 * 440 * 2 ** ((op["pitch_keycenter"] - 69) / 12)))
        s.lavori.append((file, x))
        s.righe.append("<region> sample=%s/%s.opus %s" % (s.nome, file, " ".join(f"{k}={v}" for k, v in op.items())))

    def chiudi(s):
        punta = max(np.abs(x).max() for _, x in s.lavori)

        def scrivi(l):
            pcm = (l[1] * 0.89 / punta).astype("<f4").tobytes()
            subprocess.run(["ffmpeg", "-v", "error", "-y", "-f", "f32le", "-ar", str(FS), "-ac", "2", "-i", "-", "-c:a", "libopus", "-b:a", f"{s.kbps}k", f"{USC}/{s.nome}/{l[0]}.opus"], input=pcm, check=True)

        with ThreadPoolExecutor(4) as p:
            list(p.map(scrivi, s.lavori))
        with open(f"{USC}/{s.nome}.sfz", "w") as f:
            print("<global>", *(f"{k}={v}" for k, v in s.globali.items()), file=f)
            print(*s.righe, sep="\n", file=f)
        peso = sum(os.path.getsize(p) for p in glob.glob(f"{glob.escape(USC)}/{s.nome}/*.opus"))
        print(f"{s.nome}: {len(s.lavori)} campioni, {peso / 1e6:.1f} MB, {sum(len(x) for _, x in s.lavori) / FS:.0f} s")


def strati(n):
    """Limiti di forza per `n` strati."""
    v = [round(127 * (i / n) ** 0.8) for i in range(n + 1)]
    return [(v[i] + 1, v[i + 1]) for i in range(n)]


def pianoforte():
    s = Strumento("pianoforte", 128, ampeg_release=0.28)
    dove = f"{RAC}/VCSL/Chordophones/Zithers/Grand Piano, Steinway B/Sus/JHPiano_Sus_Close_"
    nomi = [f"{n}{o}" for o in range(1, 8) for n in ("C", "E", "G#")]
    k = tasti([nota(n) for n in nomi])
    for n in nomi:
        r = nota(n)
        for st, (lo, hi) in zip((2, 3, 4), strati(3)):
            x = leggi(f"{dove}{n}_vl{st}_rr1.wav")
            x = coda(x[attacco(x, -40) :], max(2.5, 13 - (r - 24) / 8), 0.5)
            s.zona(f"{r}-{st}", x, pitch_keycenter=r, lokey=k[r][0], hikey=k[r][1], lovel=lo, hivel=hi)
    s.chiudi()


def corde(nome, cartella, forma, st, giri, sec, fine, passo=1, ottava=1, fondo=40, **g):
    """Chitarra e basso: strati di forza portati alla stessa altezza, colpi che si alternano."""
    s = Strumento(nome, 96, seq_length=giri, ampeg_release=fine, **g)
    s.fondo = fondo
    note = {}
    for f in glob.glob(f"{RAC}/{cartella}/*_{st[0]}_*"):
        m = re.match(forma, os.path.basename(f))
        if m:
            note[nota(m[1], ottava)] = m[1]
    note = dict(sorted(note.items())[::passo])
    k = tasti(note)
    for r, n in note.items():
        for lv, (lo, hi) in zip(st, strati(len(st))):
            for g in range(1, giri + 1):
                f = glob.glob(f"{RAC}/{cartella}/{n}_{lv}_rr{g}*.wav" if "vl" in lv else f"{RAC}/{cartella}/*_{n}_{lv}_rr{g}.wav")[0]
                x = leggi(f)
                x = coda(x[attacco(x, -34) :], sec * 2 ** (-(r - 40) / 36), 0.5)
                s.zona(f"{r}-{lv}-{g}", x * 0.1 / forza(x), pitch_keycenter=r, lokey=k[r][0], hikey=k[r][1], lovel=lo, hivel=hi, seq_position=g)
    s.chiudi()


def archi():
    s = Strumento("archi", 112, loop_mode="loop_continuous", ampeg_attack=0.06, ampeg_release=0.45)
    # Violoncelli sotto, viole in mezzo, violini sopra; l'ottava dei nomi è quella del C3 centrale.
    parti = [("Cello Section/susvib/susvib_{}_v{}_1", "C1 E1 G1 B1 D2 F2 A2", "13", -0.3), ("Viola Section/susvib/ViolaEns_susvib_{}_v{}_1", "D2 G2 B2 D3 F3", "12", 0.15), ("Violin Section/susVib/VlnEns_susVib_{}_v{}", "A3 C4 E4 G4 B4 D5", "12", -0.1)]
    parti[2] = (parti[2][0], "D3 F#3 " + parti[2][1], *parti[2][2:])
    scelte = [(nota(n, 2), p, n) for p in parti for n in p[1].split()]
    # Dove due sezioni hanno la stessa nota vince la più acuta.
    scelte = list({r: (r, p, n) for r, p, n in scelte}.values())
    k = tasti([r for r, _, _ in scelte])
    for r, (forma, _, st, _), n in scelte:
        for lv, (lo, hi) in zip(st, strati(2)):
            x = leggi(f"{RAC}/VSCO-2-CE/Strings/{forma.format(n, lv)}.wav")
            # Gli archi entrano piano: si comincia poco prima che siano a metà della forza. La parte
            # tenuta finisce dove il suono cala.
            q = np.sqrt(np.convolve((x**2).mean(1), np.ones(FS // 20) / (FS // 20), "same"))
            da = max(0, int(np.argmax(q > np.median(q) * 0.5)) - FS // 10)
            x, q = x[da:], q[da:]
            fine = np.nonzero(q > np.median(q) * 0.6)[0][-1] / FS - 0.3
            y, (a, b) = anello(x, 1.6, fine)
            s.zona(f"{r}-{lv}", y * 0.1 / forza(x[FS // 2 :], 2), pitch_keycenter=r, lokey=k[r][0], hikey=k[r][1], lovel=lo, hivel=hi, loop_start=a, loop_end=b)
    s.chiudi()


def fiato(nome, cartella, forma, st, storte={}, **g):
    """Un fiato: note tenute chiuse ad anello, `st` strati di forza portati alla stessa altezza; `storte`: le
    registrazioni che hanno nel nome la nota sbagliata."""
    s = Strumento(nome, 96, **{"loop_mode": "loop_continuous", "ampeg_attack": 0.01, "ampeg_release": 0.16, **g})
    cerca = re.compile(forma.format("(.+?)", st[0]))
    note = {storte.get(m[1]) or nota(m[1], 2): m[1] for f in os.listdir(f"{RAC}/{cartella}") if (m := cerca.fullmatch(f))}
    s.fondo = 1000
    k = tasti(note)
    for r, n in sorted(note.items()):
        for lv, (lo, hi) in zip(st, strati(len(st))):
            f = [f for f in os.listdir(f"{RAC}/{cartella}") if re.fullmatch(forma.format(re.escape(n), lv), f)]
            if not f:
                # Dove manca lo strato più forte, l'ultimo che c'è arriva fino in cima.
                s.righe[-1] = re.sub(r"hivel=\d+", f"hivel={hi}", s.righe[-1])
                continue
            x = leggi(f"{RAC}/{cartella}/{f[0]}")
            x = x[attacco(x, -24) :]
            q = np.sqrt(np.convolve((x**2).mean(1), np.ones(FS // 5) / (FS // 5), "same"))
            # Quattro secondi bastano: poi gira.
            y, (a, b) = anello(x, 1.0, min(4.5, np.nonzero(q > np.median(q) * 0.7)[0][-1] / FS - 0.2), 0.5)
            s.zona(f"{r}-{lv}", y * 0.1 / forza(x[FS // 3 :], 2), pitch_keycenter=r, lokey=k[r][0], hikey=k[r][1], lovel=lo, hivel=hi, loop_start=a, loop_end=b)
    s.chiudi()


def rhodes():
    """Gli strati del Rhodes vanno al contrario: il 5 è il più piano."""
    s = Strumento("rhodes", 80, ampeg_release=0.2, volume=2)
    note = {int(f[2:5]) for f in os.listdir(f"{RAC}/jlearman.jRhodes3d/jRhodes3d-mono") if f.startswith("A_")}
    k = tasti(note)
    for r in sorted(note):
        for lv, (lo, hi) in zip(("5", "[34]", "2"), strati(3)):
            x = leggi(min(glob.glob(f"{RAC}/jlearman.jRhodes3d/jRhodes3d-mono/A_{r:03}__*_{lv}.flac")))
            x = coda(x[attacco(x, -34) :], 11 * 2 ** (-(r - 29) / 30), 0.5)
            s.zona(f"{r}-{lo}", x * 0.1 / forza(x), pitch_keycenter=r, lokey=k[r][0], hikey=k[r][1], lovel=lo, hivel=hi)
    s.chiudi()


def pizzicato():
    """Violoncelli sotto, viole in mezzo, violini sopra; due forze, due colpi."""
    s = Strumento("pizzicato", 96, seq_length=2, ampeg_release=0.3, volume=3)
    s.fondo = 100
    file = {}
    for cart, da, a in (("Cello Section/pizzT", 0, 57), ("Viola Section/pizz", 57, 68), ("Violin Section/Pizz", 68, 128)):
        for f in sorted(glob.glob(f"{RAC}/VSCO-2-CE/Strings/{cart}/*.wav")):
            m = re.search(r"_([A-G]#?\d)_v([12])_rr([12])\.wav$", f, re.I)
            if m and da <= nota(m[1], 2) < a:
                file.setdefault(nota(m[1], 2), {})[int(m[2]), int(m[3])] = f
    file = {r: v for r, v in file.items() if len(v) == 4}
    k = tasti(file)
    for r, v in sorted(file.items()):
        for (st, g), f in sorted(v.items()):
            x = leggi(f)
            x = coda(x[attacco(x, -26) :], 2.2, 0.5)
            lo, hi = strati(2)[st - 1]
            s.zona(f"{r}-{st}-{g}", x * 0.1 / forza(x, 0.25), pitch_keycenter=r, lokey=k[r][0], hikey=k[r][1], lovel=lo, hivel=hi, seq_position=g)
    s.chiudi()


def arpa():
    s = Strumento("arpa", 96, ampeg_release=0.9, volume=4)
    file = {}
    for f in sorted(glob.glob(f"{RAC}/VCSL/Chordophones/Composite Chordophones/Concert Harp/*.wav")):
        n, lv = re.search(r"KSHarp_(.+)_(p|mp|mf|f)\d\.wav", f).groups()
        file.setdefault(nota(n), {})[lv == "f"] = f
    k = tasti(file)
    for r, v in sorted(file.items()):
        for st, (lo, hi) in enumerate(strati(2)):
            if st in v:
                x = leggi(v[st])
                x = coda(x[attacco(x, -34) :], 6 * 2 ** (-(r - 28) / 36), 0.5)
                s.zona(f"{r}-{st}", x * 0.1 / forza(x), pitch_keycenter=r, lokey=k[r][0], hikey=k[r][1], lovel=lo if len(v) > 1 else 1, hivel=hi)
    s.chiudi()


def fiati():
    """La sezione: sassofono in mezzo, trombone sotto, tromba sopra, coi campioni che hanno già."""
    with open(f"{USC}/fiati.sfz", "w") as f:
        for nome, da, a, pan, vol in (("tromba", 58, 127, 35, -3), ("trombone", 0, 67, -35, -3), ("sassofono", 0, 127, 0, -4)):
            g, *righe = open(f"{USC}/{nome}.sfz").read().splitlines()
            print("<group>", re.sub(r" volume=\S+", "", g.removeprefix("<global> ")), f"pan={pan} volume={vol}", file=f)
            for r in righe:
                lo, hi = (int(re.search(rf"{q}=(\d+)", r)[1]) for q in ("lokey", "hikey"))
                if max(lo, da) <= min(hi, a):
                    print(re.sub(r"lokey=\d+ hikey=\d+", f"lokey={max(lo, da)} hikey={min(hi, a)}", r), file=f)
    print("fiati: gli stessi campioni")


# Tasti, cartella, colpo, strati, giri, secondi, quanto entra ogni microfono (alto, cassa, rullante, stanza), volume.
BATTERIA = [
    ("35 36", "kick", "kick_snoff", 4, 3, 1.2, (0.5, 1.0, 0, 0.25), 0.8),
    ("37", "snare", "snare_crossstick", 4, 1, 0.8, (0.8, 0, 0.6, 0.2), 0.55),
    ("38 40", "snare", "snare_center", 9, 1, 1.2, (0.7, 0, 0.8, 0.35), 0.95),
    ("42", "hh", "hh_closed", 4, 4, 0.7, (1.0, 0, 0, 0.15), 0.42),
    ("44", "hh", "hh_pedal", 3, 4, 0.7, (1.0, 0, 0, 0.15), 0.25),
    ("46", "hh", "hh_open", 4, 3, 2.5, (1.0, 0, 0, 0.15), 0.36),
    ("41 43 45", "ltom", "ltom_center", 4, 2, 2.2, (0.8, 0.4, 0, 0.3), 0.8),
    ("47 48 50", "htom", "htom_center", 4, 2, 2.0, (0.8, 0.4, 0, 0.3), 0.75),
    ("49 57", "crash", "crash_crash", 3, 2, 5.0, (1.0, 0, 0, 0.15), 0.5),
    ("51 59", "ride", "ride_ride", 3, 4, 3.5, (1.0, 0, 0, 0.15), 0.4),
]


# Tasto, registrazioni (una per giro), volume, secondi.
PERCUSSIONI = [("39", "Claps/Clap_*", 0.7, 0.8), ("54", "Tambourine 1/*", 0.5, 0.9), ("56", "Cowbells/Cowbell2_Muted_*", 0.3, 0.6), ("70", "Shaker, Small/*Faster*", 0.35, 0.5)]


def batteria():
    s = Strumento("batteria", 128, loop_mode="one_shot", volume=-3)
    for tasti_, cart, colpo, nst, giri, sec, mic, vol in BATTERIA:
        for i, (lo, hi) in enumerate(strati(nst)):
            for g in range(1, giri + 1):
                x = 0
                for m, q in zip(("oh", "kickmic", "snaremic", "room"), mic):
                    if not q:
                        continue
                    base = f"{RAC}/virtuosity_drums/Samples/{m}/{cart}/{m}_{colpo}_vl"
                    tutti = len(glob.glob(f"{base}*.flac"))
                    # Il rullante ha 36 forze e nessun giro: se ne prende una ogni quattro.
                    f = f"{base}{i + 1}_rr{g}.flac" if os.path.exists(f"{base}1_rr1.flac") else f"{base}{round((i + 0.7) * tutti / nst) or 1}.flac"
                    y = leggi(f)
                    y *= q / np.abs(y).max()
                    n = max(len(y), len(x) if isinstance(x, np.ndarray) else 0)
                    x = np.pad(y, ((0, n - len(y)), (0, 0))) + (np.pad(x, ((0, n - len(x)), (0, 0))) if isinstance(x, np.ndarray) else 0)
                x = coda(x[attacco(x, -30) :], sec, 0.6)
                x *= vol / np.abs(x).max()
                for j, key in enumerate(tasti_.split()):
                    # I tasti in più della stessa voce riusano lo stesso campione.
                    (s.zona if j == 0 else lambda f, _, **o: s.righe.append(f"<region> sample=batteria/{f}.opus " + " ".join(f"{a}={b}" for a, b in o.items())))(
                        f"{colpo}-{i}-{g}", x, key=key, lovel=lo, hivel=hi, **({"seq_length": giri, "seq_position": g} if giri > 1 else {}))
    for key, cerca, vol, sec in PERCUSSIONI:
        file = sorted(f for f in glob.glob(f"{RAC}/VCSL/Idiophones/Struck Idiophones/{cerca}") if "Roll" not in f)
        for i, f in enumerate(file):
            x = leggi(f)
            x = coda(x[attacco(x, -26) :], sec, 0.5)
            s.zona(f"{key}-{i}", x * vol / np.abs(x).max(), key=key, volume=5.7, seq_length=len(file), seq_position=i + 1)
    s.chiudi()


TUTTI = {
    "pianoforte": pianoforte,
    "chitarra": lambda: corde("chitarra", "karoryfer.shinyguitar/Samples/acoustic", r"([a-g]b?\d)_vl", ["vl1", "vl2", "vl3", "vl4"], 2, 5.0, 0.25, volume=2),
    "basso": lambda: corde("basso", "karoryfer.black-and-blue-basses/Samples/darkblack/reg", r"darkblack_([a-g]b?\d)_", ["mf", "f"], 2, 5.0, 0.09, 2, 0, volume=2),
    "archi": archi,
    "flauto": lambda: fiato("flauto", "VSCO-2-CE/Woodwinds/Flute/susvib", r"LDFlute_susvib_{}_v{}_1\.wav", "1", volume=-5),
    "clarinetto": lambda: fiato("clarinetto", "VSCO-2-CE/Woodwinds/Clarinet/susLong", r"DCClar_susLong_{}_v{}_rr1_sum\.wav", "13", {"F#5": 89}, volume=1),
    "corno": lambda: fiato("corno", "VSCO-2-CE/Brass/F Horn/sus", r"MOHorn_sus_{}_v{}_1\.wav", "13", volume=3, ampeg_attack=0.03, ampeg_release=0.25),
    "trombone": lambda: fiato("trombone", "VSCO-2-CE/Brass/Tenor Trombone/sus", r"tenortbn_sus_{}_v{}_1\.wav", "13", volume=2),
    "tromba": lambda: fiato("tromba", "VSCO-2-CE/Brass/Trumpet/sus", r"Sum_SHTrumpet_sus_{}_v{}_rr1\.wav", "13"),
    "sassofono": lambda: fiato("sassofono", "VCSL/Aerophones/Reed Aerophones/Tenor Saxophone/Non-Vibrato", r"BrettTenor_NV_Main_{}_vl{}_rr1\.wav", "23", volume=2.5),
    "fiati": fiati,
    "elettrica": lambda: corde("elettrica", "karoryfer.black-and-green-guitars/Samples/green/ord", r"twang_([a-g]b?\d)_", ["p", "mf", "f"], 2, 5.0, 0.12, 1, 0, 1000, volume=2),
    "rhodes": rhodes,
    "pizzicato": pizzicato,
    "arpa": arpa,
    "batteria": batteria,
}
for n in sys.argv[3:] or TUTTI:
    TUTTI[n]()
