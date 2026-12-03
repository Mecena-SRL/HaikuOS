# Musica — lettore audio e video

- Libreria: Brani, Album, Artisti, Video; coda, casuale, ripeti, avanzamento trascinabile,
  volume (anche dal Centro di controllo), fotogrammi dei video d'esempio.
- **Spazio**: play/pausa. **Cmd+→ / Cmd+←**: brano successivo/precedente.
  **Cmd+↑ / Cmd+↓**: volume.
- **File veri** (WAV, AIFF, FLAC; esempio `Musica/La 440.flac`): prisma li decodifica e
  suonano sull'uscita audio comune, convertiti a 48 kHz stereo e al volume scelto. I brani
  d'esempio senza byte avanzano solo con l'orologio.
- Se Diapason comincia a suonare prende l'uscita; Musica resta in riproduzione, muta.

## Cosa manca
MP3, Ogg/Opus e AAC non si decodificano ancora; i video veri non si decodificano.
Provato con test sull'host; il suono reale nel kernel (AC'97) non è ancora verificato in QEMU.
