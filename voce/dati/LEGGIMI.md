# Pezzi di voce

`voce.bin` è la voce del lettore di schermo: 494 difoni dell'italiano (dalla metà di un suono alla
metà del seguente), 16 kHz, mu-law 8 bit, con i segni dei periodi per il PSOLA.

Li ha letti una volta sola **Kokoro-82M** (hexgrad, licenza Apache 2.0, voce `if_sara`), modello
`kokoro-v1.0.int8.onnx` e `voices-v1.0.bin` dalle release GitHub di `thewh1teagle/kokoro-onnx`.
Per rifarli: `voce/strumenti/fai_voce.py if_sara voce/dati/voce.bin` (istruzioni nel file).

Formato: `HVOC`, versione 2, frequenza, tono medio, suoni; tavola di decodifica mu-law (256 × i16);
difoni da 20 byte (suoni, posizione, lunghezza, inizio, confine, fine, segni); segni u16 (bit alto
= periodo di voce); campioni.
