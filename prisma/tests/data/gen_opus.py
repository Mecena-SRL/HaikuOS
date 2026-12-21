#!/usr/bin/env python3
"""Vettori di prova Opus (opus_*.webm) codificati con libopus via ffmpeg, e i riferimenti compatti
(opus_*.ref) dalla decodifica di libopus: lunghezza, canali, RMS di ogni blocco di 10 ms per
canale e tre blocchi esatti (a 1/4, 1/2 e 3/4). Rigenerare: python3 tests/data/gen_opus.py
(dalla cartella prisma; servono ffmpeg con libopus e ffprobe)."""
import math, os, struct, subprocess

D = os.path.dirname(os.path.abspath(__file__))
B = 480  # 10 ms a 48 kHz
# mono: due toni, un glissando, un tremolo acuto, clic ogni 100 ms (blocchi corti) e poco rumore
S1 = ("aevalsrc=0.25*sin(2*PI*220*t)+0.15*sin(2*PI*(500+900*t)*t)+0.1*sin(2*PI*3000*t)*sin(2*PI*3*t)"
      "+0.5*lt(mod(t\\,0.1)\\,0.001)+0.02*(random(0)-0.5):s=48000:d=0.5")
# stereo: canali diversi (forza medio/laterale, intensità, predizione stereo di SILK)
S2 = ("aevalsrc=0.25*sin(2*PI*220*t)+0.1*sin(2*PI*(300+500*t)*t)+0.4*lt(mod(t\\,0.125)\\,0.001)"
      "|0.2*sin(2*PI*330*t)+0.08*sin(2*PI*5000*t)+0.02*(random(1)-0.5):s=48000:d=0.5")
# tono e rumore modulato alternati: l'encoder passa da ibrido a CELT con un frame di ridondanza
SW = ("aevalsrc=if(lt(mod(t\\,0.4)\\,0.2)\\, 0.3*sin(2*PI*220*t)+0.2*sin(2*PI*440*t)+0.1*sin(2*PI*1320*t)\\,"
      " (random(0)-0.5)*0.4*sin(2*PI*4*t)*sin(2*PI*700*t)+0.2*sin(2*PI*(150+50*sin(2*PI*5*t))*t)):s=48000:d=1")
V = {
    "celt_st": (S2, "-b:a 128k -application audio"),
    "celt_lo_st": (S2, "-b:a 24k -application lowdelay -frame_duration 10"),
    "celt_nb": (S1, "-b:a 8k -application lowdelay -cutoff 4000"),
    "celt_2p5": (S1, "-b:a 64k -application audio -frame_duration 2.5"),
    "celt_5_st": (S2, "-b:a 64k -application audio -frame_duration 5"),
    "silk_nb": (S1, "-ar 8000 -b:a 10k -application voip"),
    "silk_mb40": (S1, "-ar 12000 -b:a 14k -application voip -frame_duration 40"),
    "silk_wb60_st": (S2, "-ar 16000 -b:a 20k -application voip -frame_duration 60"),
    "silk_fec": (S1, "-ar 16000 -b:a 16k -application voip -packet_loss 20 -fec 1"),
    "hybrid": (S1, "-b:a 24k -application voip"),
    "hybrid_st10": (S2, "-b:a 40k -application voip -frame_duration 10"),
    "switch": (SW, "-b:a 24k -application audio"),
}


def run(*a):
    return subprocess.run(a, check=True, capture_output=True).stdout


for n, (src, opt) in V.items():
    w = os.path.join(D, f"opus_{n}.webm")
    run("ffmpeg", "-y", "-f", "lavfi", "-i", src, *opt.split(), "-c:a", "libopus", "-fflags", "+bitexact", w)
    ch = int(run("ffprobe", "-v", "error", "-show_entries", "stream=channels", "-of", "csv=p=0", w))
    pcm = run("ffmpeg", "-c:a", "libopus", "-i", w, "-f", "s16le", "-")
    s = struct.unpack(f"<{len(pcm) // 2}h", pcm)
    frames = len(s) // ch
    out = struct.pack("<IH", frames, ch)
    for b in range(frames // B):
        for c in range(ch):
            x = s[b * B * ch + c:(b + 1) * B * ch:ch]
            out += struct.pack("<H", round(math.sqrt(sum(v * v for v in x) / B)))
    for k in (1, 2, 3):
        o = frames * k // 4 // B * B * ch
        out += pcm[o * 2:(o + B * ch) * 2]
    open(os.path.join(D, f"opus_{n}.ref"), "wb").write(out)
    print(n, ch, frames, os.path.getsize(w), len(out))
