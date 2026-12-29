// Icone di HaikuOS (Carta e luce). Una fonte sola per i segni, le tessere delle app e i fogli dei file.
// Segni: griglia 16×16, tratto 1 d'inchiostro (currentColor), estremi e giunti tondi; solo segmenti,
// archi e curve semplici, così il disegnatore della scrivania (desk/src/icons.rs) li rifà uguali.
// class="p" = pieno; class="pf" = pieno col tratto; class="v" = tratto 2 (i versi del logo).
// Regole e prove: docs/manuale-design.md §7.
const GRUPPI = ['Muoversi', 'Verbi', 'Vedere', 'Media', 'Parlare', 'Tempo e luce', 'Stato', 'Sistema', 'Luoghi e file', 'Dispositivi', 'Musica'];
const RUOTA = 'M6.78 3.46L7.03 1.88 8.97 1.88 9.22 3.46A4.7 4.7 0 0 1 10.35 3.93L11.64 2.98 13.02 4.36 12.07 5.65A4.7 4.7 0 0 1 12.54 6.78L14.12 7.03 14.12 8.97 12.54 9.22A4.7 4.7 0 0 1 12.07 10.35L13.02 11.64 11.64 13.02 10.35 12.07A4.7 4.7 0 0 1 9.22 12.54L8.97 14.12 7.03 14.12 6.78 12.54A4.7 4.7 0 0 1 5.65 12.07L4.36 13.02 2.98 11.64 3.93 10.35A4.7 4.7 0 0 1 3.46 9.22L1.88 8.97 1.88 7.03 3.46 6.78A4.7 4.7 0 0 1 3.93 5.65L2.98 4.36 4.36 2.98 5.65 3.93A4.7 4.7 0 0 1 6.78 3.46z';
const CORNETTA = 'M4.6 2.5 6.6 5.6 5.4 6.9a6.3 6.3 0 0 0 3.7 3.7l1.3-1.2 3.1 2v1.3a1.3 1.3 0 0 1-1.4 1.3A11.7 11.7 0 0 1 1.9 3.9 1.3 1.3 0 0 1 3.2 2.5z';
const FOGLIO = 'M9 1.5H4.5a1 1 0 0 0-1 1v11a1 1 0 0 0 1 1h7a1 1 0 0 0 1-1V5z';
const CARTELLA = 'M1.5 4a1 1 0 0 1 1-1h3.6l1.4 1.5h6a1 1 0 0 1 1 1V12a1 1 0 0 1-1 1h-11a1 1 0 0 1-1-1z';
const BOLLA = 'M4 11a1.5 1.5 0 0 1-1.5-1.5V4A1.5 1.5 0 0 1 4 2.5h8A1.5 1.5 0 0 1 13.5 4v5.5A1.5 1.5 0 0 1 12 11H7.5l-3.5 2.5z';
const CAMPANA = '<path d="M4 11.5V7a4 4 0 0 1 8 0v4.5l1.5 1h-11z"/><path d="M6.5 13.5a1.5 1.5 0 0 0 3 0"/>';
const ALTOPARLANTE = '<path d="M2.5 6h2l3.5-3v10L4.5 10h-2a.5.5 0 0 1-.5-.5v-3A.5.5 0 0 1 2.5 6z"/>';
const OCCHIO = '<path d="M1.5 8S4 3.5 8 3.5 14.5 8 14.5 8 12 12.5 8 12.5 1.5 8 1.5 8z"/><circle cx="8" cy="8" r="2"/>';
const LENTE = '<circle cx="7" cy="7" r="4.5"/><path d="m10.5 10.5 3 3"/>';
const VASSOIO = '<path d="M2.5 9.5v3a1 1 0 0 0 1 1h9a1 1 0 0 0 1-1v-3"/>';
const MICRO = '<rect x="5.5" y="1.5" width="5" height="8" rx="2.5"/><path d="M3 7.5a5 5 0 0 0 10 0M8 12.5v2"/>';
const BARRA = '<path d="m2.5 2.5 11 11"/>';
const WIFI = '<path d="M1.5 6.3a9.2 9.2 0 0 1 13 0M3.8 8.7a6 6 0 0 1 8.4 0M6.1 11.1a2.7 2.7 0 0 1 3.8 0"/><circle class="p" cx="8" cy="13.2" r=".9"/>';
const TONDO = '<circle cx="8" cy="8" r="6"/>';
const PILA = '<rect x="1.5" y="4.5" width="12" height="7" rx="1.5"/><path d="M15 7v2"/>';
const SCHERMO = '<rect x="1.5" y="2.5" width="13" height="9" rx="1"/>';
const RIQUADRO = '<rect x="1.5" y="2.5" width="13" height="11" rx="1"/>';

const SEGNI = [
  // Muoversi
  ['indietro', 'Indietro', 0, '<path d="M10 3.5 5.5 8l4.5 4.5"/>'],
  ['avanti', 'Avanti', 0, '<path d="M6 3.5 10.5 8 6 12.5"/>'],
  ['su', 'Su', 0, '<path d="M3.5 10 8 5.5l4.5 4.5"/>'],
  ['giu', 'Giù, apri sotto', 0, '<path d="M3.5 6 8 10.5 12.5 6"/>'],
  ['freccia-sinistra', 'Freccia a sinistra', 0, '<path d="M13.5 8h-11M6.5 4l-4 4 4 4"/>'],
  ['freccia-destra', 'Freccia a destra', 0, '<path d="M2.5 8h11M9.5 4l4 4-4 4"/>'],
  ['freccia-su', 'Freccia su', 0, '<path d="M8 13.5v-11M4 6.5l4-4 4 4"/>'],
  ['freccia-giu', 'Freccia giù', 0, '<path d="M8 2.5v11M4 9.5l4 4 4-4"/>'],
  ['chiudi', 'Chiudi', 0, '<path d="m4 4 8 8m0-8-8 8"/>'],
  ['menu', 'Menu dell\'app (☰, tre versi 5-7-5)', 0, '<path d="M2.5 3.5h8m-8 4h11m-11 4h8"/>'],
  ['cerca', 'Cerca', 0, LENTE],
  ['schermo-intero', 'Schermo intero', 0, '<path d="M2.5 6V2.5H6m4 0h3.5V6m0 4v3.5H10m-4 0H2.5V10"/>'],
  ['esci-schermo-intero', 'Esci da schermo intero', 0, '<path d="M6 2.5V6H2.5m11 0H10V2.5m0 11V10h3.5m-11 0H6v3.5"/>'],
  ['angolo', 'Posa il foglio (angolo piegato)', 0, '<path d="M6.5 2.5h6a1 1 0 0 1 1 1v9a1 1 0 0 1-1 1h-9a1 1 0 0 1-1-1v-6z"/><path d="M2.5 6.5h3a1 1 0 0 0 1-1v-3"/>'],
  ['sigillo', 'Sigillo (a riposo)', 0, '<circle cx="8" cy="8" r="5.5"/>'],
  ['sigillo-chiudi', 'Sigillo (chiude e sigilla)', 0, '<circle cx="8" cy="8" r="5.5"/><path d="m6 6 4 4m0-4-4 4"/>'],
  // Verbi
  ['apri', 'Apri', 1, '<path d="M1.5 12.5V4a1 1 0 0 1 1-1h3l1.5 1.5h4.5a1 1 0 0 1 1 1v1.5"/><path d="m1.5 12.5 2.1-4.8a1 1 0 0 1 .9-.7h9.6a.5.5 0 0 1 .5.7l-2 4.8a1 1 0 0 1-.9.6h-11z"/>'],
  ['apri-con', 'Apri con… (l\'app del file, dall\'anteprima)', 1, '<path d="M7 2.5H3.5a1 1 0 0 0-1 1v9a1 1 0 0 0 1 1h9a1 1 0 0 0 1-1V9"/><path d="M9.5 2.5h4v4M13.5 2.5 7.5 8.5"/>'],
  ['nuovo', 'Nuovo foglio', 1, '<path d="' + FOGLIO + '"/><path d="M9 1.5V5h3.5M8 7.5v4m-2-2h4"/>'],
  ['aggiungi', 'Aggiungi', 1, '<path d="M7.5 2.5v10m-5-5h10"/>'],
  ['togli', 'Togli', 1, '<path d="M2.5 7.5h10"/>'],
  ['taglia', 'Taglia', 1, '<circle cx="4.5" cy="11.5" r="2"/><circle cx="11.5" cy="11.5" r="2"/><path d="M6 10 11.5 2.5M10 10 4.5 2.5"/>'],
  ['copia', 'Copia', 1, '<rect x="5.5" y="5.5" width="8" height="8" rx="1"/><path d="M10.5 5.5v-2a1 1 0 0 0-1-1h-6a1 1 0 0 0-1 1v6a1 1 0 0 0 1 1h2"/>'],
  ['incolla', 'Incolla', 1, '<path d="M5.5 3.5h-1a1 1 0 0 0-1 1v9a1 1 0 0 0 1 1h7a1 1 0 0 0 1-1v-9a1 1 0 0 0-1-1h-1"/><rect x="5.5" y="2.5" width="5" height="2.5" rx=".5"/>'],
  ['rinomina', 'Rinomina', 1, '<path d="M7 4.5H3.5a1 1 0 0 0-1 1v5a1 1 0 0 0 1 1H7m5-7h.5a1 1 0 0 1 1 1v5a1 1 0 0 1-1 1H12"/><path d="M9.5 2.5v11M8 2.5h3M8 13.5h3"/>'],
  ['invia-a', 'Invia a…, condividi', 1, '<path d="M2.5 8.5v4a1 1 0 0 0 1 1h9a1 1 0 0 0 1-1v-1"/><path d="M5 10.5C5 6.5 7 4.5 10.5 4.5h3"/><path d="m11 2 2.5 2.5L11 7"/>'],
  ['cestino', 'Sposta nel Cestino', 1, '<path d="M2.5 4.5h11M6 4.5v-1a1 1 0 0 1 1-1h2a1 1 0 0 1 1 1v1M3.8 4.5l.7 8.1a1 1 0 0 0 1 .9h5a1 1 0 0 0 1-.9l.7-8.1M6.5 7v4m3-4v4"/>'],
  ['info', 'Proprietà, Informazioni', 1, TONDO + '<path d="M8 7.5v4"/><circle class="p" cx="8" cy="5" r=".8"/>'],
  ['annulla', 'Annulla', 1, '<path d="M5.5 2.5 2.5 5.5l3 3"/><path d="M2.5 5.5h7a4 4 0 0 1 0 8h-3"/>'],
  ['ripeti', 'Ripeti', 1, '<path d="m10.5 2.5 3 3-3 3"/><path d="M13.5 5.5h-7a4 4 0 0 0 0 8h3"/>'],
  ['modifica', 'Modifica', 1, '<path d="M10.5 2.5a1.4 1.4 0 0 1 2 0l1 1a1.4 1.4 0 0 1 0 2L6 13l-3.5 1 1-3.5z"/><path d="m9.5 3.5 3 3"/>'],
  ['sigilla', 'Sigilla una versione', 1, '<circle cx="8" cy="4" r="2"/><path d="M7 6v2.5m2-2.5v2.5"/><rect x="3.5" y="8.5" width="9" height="3" rx=".5"/><path d="M3.5 13.5h9"/>'],
  ['stampa', 'Stampa', 1, '<path d="M4.5 5.5v-3h7v3"/><path d="M4.5 11.5h-1a1 1 0 0 1-1-1v-4a1 1 0 0 1 1-1h9a1 1 0 0 1 1 1v4a1 1 0 0 1-1 1h-1"/><rect x="4.5" y="9.5" width="7" height="4"/>'],
  ['aggiorna', 'Aggiorna, ruota a destra', 1, '<path d="M13.5 8a5.5 5.5 0 1 1-1.6-3.9l1.6 1.4"/><path d="M13.5 2.5v3h-3"/>'],
  ['ruota-sinistra', 'Ruota a sinistra', 1, '<path d="M2.5 8a5.5 5.5 0 1 0 1.6-3.9L2.5 5.5"/><path d="M2.5 2.5v3h3"/>'],
  ['scarica', 'Scarica', 1, VASSOIO + '<path d="M8 2.5V10M5 7l3 3 3-3"/>'],
  ['carica', 'Carica', 1, VASSOIO + '<path d="M8 10V2.5M5 5.5l3-3 3 3"/>'],
  ['allega', 'Allega', 1, '<path d="m13 7.5-5.3 5.3a3 3 0 0 1-4.3-4.2l5.7-5.7a2 2 0 0 1 2.8 2.8L6.3 11.3a1 1 0 0 1-1.4-1.4L10 4.8"/>'],
  ['cattura', 'Cattura (Stamp)', 1, '<path d="M2.5 5.5v-2a1 1 0 0 1 1-1h2m5 0h2a1 1 0 0 1 1 1v2m0 5v2a1 1 0 0 1-1 1h-2m-5 0h-2a1 1 0 0 1-1-1v-2"/><circle cx="8" cy="8" r="2"/>'],
  ['ordina', 'Ordina', 1, '<path d="M4.5 2.5v11m-2.5-2.5 2.5 2.5 2.5-2.5M9 3.5h5m-5 4h3.5m-3.5 4h2"/>'],
  ['filtra', 'Filtra', 1, '<path d="M2.5 3.5h11l-4.5 5.2v4.3l-2 1V8.7z"/>'],
  ['preferito', 'Preferito', 1, '<path d="M8 2.1 9.65 6.13 13.99 6.45 10.66 9.27 11.7 13.5 8 11.2 4.3 13.5 5.34 9.27 2.01 6.45 6.35 6.13z"/>'],
  ['zoom-avanti', 'Zoom avanti', 1, LENTE + '<path d="M7 5v4M5 7h4"/>'],
  ['zoom-indietro', 'Zoom indietro', 1, LENTE + '<path d="M5 7h4"/>'],
  ['ritaglia', 'Ritaglia', 1, '<path d="M4.5 1.5v9a1 1 0 0 0 1 1h9M1.5 4.5h9a1 1 0 0 1 1 1v9"/>'],
  ['regola', 'Regola', 1, '<path d="M2.5 4.5H4m3 0h6.5m-11 7H9m3 0h1.5"/><circle cx="5.5" cy="4.5" r="1.5"/><circle cx="10.5" cy="11.5" r="1.5"/>'],
  ['mostra', 'Mostra', 1, OCCHIO],
  ['nascondi', 'Nascondi', 1, OCCHIO + BARRA],
  ['blocca', 'Blocca', 1, '<rect x="3.5" y="7.5" width="9" height="6.5" rx="1"/><path d="M5.5 7.5v-2a2.5 2.5 0 0 1 5 0v2"/>'],
  ['sblocca', 'Sblocca', 1, '<rect x="3.5" y="7.5" width="9" height="6.5" rx="1"/><path d="M5.5 7.5v-2a2.5 2.5 0 0 1 4.8-1"/>'],
  ['collegamento', 'Collegamento', 1, '<path d="m6.5 9.5 3-3"/><path d="m7.5 4.5 1-1a2.8 2.8 0 0 1 4 4l-1 1m-3 3-1 1a2.8 2.8 0 0 1-4-4l1-1"/>'],
  ['posizione', 'Posizione', 1, '<path d="M8 14.5s4.5-4.2 4.5-8a4.5 4.5 0 0 0-9 0c0 3.8 4.5 8 4.5 8z"/><circle cx="8" cy="6.5" r="1.5"/>'],
  ['etichetta', 'Etichetta', 1, '<path d="M2.5 3.5v4.1a1 1 0 0 0 .3.7l5.4 5.4a1 1 0 0 0 1.4 0l3.6-3.6a1 1 0 0 0 0-1.4L7.8 3.3a1 1 0 0 0-.7-.3H3a.5.5 0 0 0-.5.5z"/><circle class="p" cx="5.3" cy="5.8" r="1"/>'],
  ['nuova-cartella', 'Nuova cartella', 1, '<path d="M8 13H2.5a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1h3.6l1.4 1.5h6a1 1 0 0 1 1 1V8"/><path d="M12 9.5v4m-2-2h4"/>'],
  ['contagocce', 'Prendi un colore dallo schermo', 1, '<path d="M9.8 4.800l1.700-1.800a1.500 1.500 0 0 1 2.200 2.200L12 6.900M8.500 3.500l4.200 4.200M10.200 5.200L4 11.400l-1.500 2.600 2.600-1.500 6.200-6.200"/>'],
  ['tinta', 'Colore del testo', 1, '<path d="M4.5 9.500L8 2l3.500 7.500M5.700 7h4.600"/><path class="p" d="M3 12h10v2H3z"/>'],
  ['penna', 'Penna (assistente o script al lavoro)', 1, '<path d="M8 14 4 7.5l2-5h4l2 5z"/><path d="M8 14V9.5"/><circle cx="8" cy="8.3" r="1.2"/>'],
  // Vedere
  ['vista-griglia', 'Vista a icone', 2, '<rect x="2.5" y="2.5" width="4" height="4" rx=".5"/><rect x="9.5" y="2.5" width="4" height="4" rx=".5"/><rect x="2.5" y="9.5" width="4" height="4" rx=".5"/><rect x="9.5" y="9.5" width="4" height="4" rx=".5"/>'],
  ['vista-elenco', 'Vista a elenco', 2, '<path d="M5.5 3.5h8m-8 4h8m-8 4h8"/><circle class="p" cx="2.8" cy="3.5" r=".9"/><circle class="p" cx="2.8" cy="7.5" r=".9"/><circle class="p" cx="2.8" cy="11.5" r=".9"/>'],
  ['vista-colonne', 'Vista a colonne', 2, RIQUADRO + '<path d="M5.5 2.5v11m4-11v11"/>'],
  ['vista-dettagli', 'Vista a dettagli', 2, RIQUADRO + '<path d="M1.5 5.5h13M6.5 5.5v8"/>'],
  ['dividi', 'Dividi la vista', 2, RIQUADRO + '<path d="M7.5 2.5v11"/>'],
  ['pannello', 'Barra laterale (F9)', 2, RIQUADRO + '<path d="M5.5 2.5v11"/>'],
  ['ispettore', 'Ispettore (Ctrl+Alt+I)', 2, RIQUADRO + '<path d="M10.5 2.5v11"/>'],
  ['pannello-sotto', 'Pannello sotto (tempo, risultato)', 2, RIQUADRO + '<path d="M1.5 10h13"/>'],
  ['schede', 'Schede', 2, '<path d="M1.5 6.5h13v6a1 1 0 0 1-1 1h-11a1 1 0 0 1-1-1z"/><path d="M1.5 6.5v-3a1 1 0 0 1 1-1h4a1 1 0 0 1 1 1v3m1-2h3a1 1 0 0 1 1 1v1"/>'],
  ['presenta', 'Presenta (F5)', 2, SCHERMO + '<path d="M8 11.5v3m-2.5 0h5"/><path class="pf" d="M6.5 5v4l3.5-2z"/>'],
  // Media
  ['riproduci', 'Riproduci', 3, '<path class="pf" d="M5 3.3v9.4a.5.5 0 0 0 .8.4l7-4.7a.5.5 0 0 0 0-.8l-7-4.7a.5.5 0 0 0-.8.4z"/>'],
  ['pausa', 'Pausa', 3, '<rect class="p" x="4" y="3" width="2.5" height="10" rx=".6"/><rect class="p" x="9.5" y="3" width="2.5" height="10" rx=".6"/>'],
  ['ferma', 'Ferma', 3, '<rect class="p" x="3.5" y="3.5" width="9" height="9" rx="1"/>'],
  // Un programma fermo a un punto di sosta: il puntino è la riga, la freccia dove si va.
  ['scavalca', 'La prossima riga (F10)', 3, '<path d="M2.5 9.5a5.5 5.5 0 0 1 10.7-1.7"/><path d="M13.5 4.5v3.5H10"/><circle class="p" cx="8" cy="12" r="1.5"/>'],
  ['entra', 'Dentro la funzione (F11)', 3, '<path d="M8 2v6.8m-3-3 3 3 3-3"/><circle class="p" cx="8" cy="12.5" r="1.5"/>'],
  ['esci', 'Fuori dalla funzione (Maiusc F11)', 3, '<path d="M8 9.2v-7m-3 3 3-3 3 3"/><circle class="p" cx="8" cy="12.5" r="1.5"/>'],
  ['precedente', 'Precedente', 3, '<path d="M3.5 3v10"/><path class="pf" d="M12.5 3.6v8.8a.5.5 0 0 1-.8.4L5.6 8.4a.5.5 0 0 1 0-.8l6.1-4.4a.5.5 0 0 1 .8.4z"/>'],
  ['successivo', 'Successivo', 3, '<path d="M12.5 3v10"/><path class="pf" d="M3.5 3.6v8.8a.5.5 0 0 0 .8.4l6.1-4.4a.5.5 0 0 0 0-.8L4.3 3.2a.5.5 0 0 0-.8.4z"/>'],
  // Il passo uno (Ivan 21/12/2026, «I>»): stanghetta piena e triangolino; in Precedente e Successivo il triangolo grande batte sul filo.
  ['passo-indietro', 'Un fotogramma indietro', 3, '<path class="pf" d="M8.25 5.2v5.6a.4.4 0 0 1-.65.3L4.15 8.3a.4.4 0 0 1 0-.6l3.45-2.8a.4.4 0 0 1 .65.3z"/><rect class="p" x="10.25" y="3" width="2" height="10" rx=".5"/>'],
  ['passo-avanti', 'Un fotogramma avanti', 3, '<rect class="p" x="3.75" y="3" width="2" height="10" rx=".5"/><path class="pf" d="M7.75 5.2v5.6a.4.4 0 0 0 .65.3l3.45-2.8a.4.4 0 0 0 0-.6L8.4 4.9a.4.4 0 0 0-.65.3z"/>'],
  // Entrata e Uscita (Ivan 21/12/2026: «semplicemente [ ]»): le parentesi dei montatori, ai due lati dei comandi.
  ['entrata', 'Entrata, inizio della parte scelta (I)', 3, '<path d="M9.5 2.5h-3v11h3"/>'],
  ['uscita', 'Uscita, fine della parte scelta (O)', 3, '<path d="M6.5 2.5h3v11h-3"/>'],
  ['casuale', 'Ordine casuale', 3, '<path d="M1.5 4.5h2c4 0 5 7 9 7h2m-2-2 2 2-2 2M1.5 11.5h2c1.4 0 2.4-.9 3.1-2m2.8-3c.7-1.1 1.7-2 3.1-2h2m-2-2 2 2-2 2"/>'],
  ['ripeti-brani', 'Ripeti i brani', 3, '<path d="M2.5 7.5v-1a2 2 0 0 1 2-2h9m-2-2 2 2-2 2M13.5 8.5v1a2 2 0 0 1-2 2h-9m2 2-2-2 2-2"/>'],
  ['volume', 'Volume', 3, ALTOPARLANTE + '<path d="M10.5 5.5a3.5 3.5 0 0 1 0 5m2-7a6.3 6.3 0 0 1 0 9"/>'],
  ['volume-basso', 'Volume basso', 3, ALTOPARLANTE + '<path d="M10.5 5.5a3.5 3.5 0 0 1 0 5"/>'],
  ['muto', 'Muto', 3, ALTOPARLANTE + '<path d="m10.5 6 4 4m0-4-4 4"/>'],
  ['microfono', 'Microfono', 3, MICRO],
  ['microfono-spento', 'Microfono spento', 3, MICRO + BARRA],
  ['fotocamera', 'Fotocamera', 3, '<path d="M1.5 5.5a1 1 0 0 1 1-1h2.2l1.1-1.6a1 1 0 0 1 .8-.4h2.8a1 1 0 0 1 .8.4l1.1 1.6h2.2a1 1 0 0 1 1 1v7a1 1 0 0 1-1 1h-11a1 1 0 0 1-1-1z"/><circle cx="8" cy="8.5" r="2.5"/>'],
  ['videocamera', 'Videocamera', 3, '<rect x="1.5" y="4" width="9" height="8" rx="1"/><path d="m10.5 7 4-2.5v7l-4-2.5"/>'],
  ['registra', 'Registra', 3, '<circle class="p" cx="8" cy="8" r="4.5"/>'],
  ['radio', 'Radio', 3, '<rect x="1.5" y="5.5" width="13" height="8" rx="1"/><path d="M3.5 5.5 12 2M4 8.5h2.5M4 10.5h2.5"/><circle cx="10.5" cy="9.5" r="2"/>'],
  // Parlare
  ['chiama', 'Chiama', 4, '<path d="' + CORNETTA + '"/>'],
  ['riaggancia', 'Riaggancia', 4, '<path transform="rotate(135 8 8)" d="' + CORNETTA + '"/>'],
  ['messaggio', 'Messaggio', 4, '<path d="' + BOLLA + '"/>'],
  ['posta', 'Posta', 4, '<rect x="1.5" y="3.5" width="13" height="9" rx="1"/><path d="m2 4 6 5 6-5"/>'],
  ['invia', 'Invia', 4, '<path d="M14 2 7 9m7-7-4.5 12L7 9 2 6.5z"/>'],
  ['rispondi', 'Rispondi', 4, '<path d="M6.5 3.5 2.5 7.5l4 4"/><path d="M2.5 7.5H9a4.5 4.5 0 0 1 4.5 4.5v1"/>'],
  ['inoltra', 'Inoltra', 4, '<path d="m9.5 3.5 4 4-4 4"/><path d="M13.5 7.5H7A4.5 4.5 0 0 0 2.5 12v1"/>'],
  ['persona', 'Persona', 4, '<circle cx="8" cy="5.5" r="3"/><path d="M2.5 14a5.5 5.5 0 0 1 11 0"/>'],
  ['persone', 'Persone', 4, '<circle cx="6" cy="5.5" r="2.5"/><path d="M1.5 13.5a4.5 4.5 0 0 1 9 0M10 3.2a2.3 2.3 0 0 1 0 4.6m1.5 1.5a4.5 4.5 0 0 1 3 4.2"/>'],
  ['aggiungi-persona', 'Aggiungi una persona', 4, '<circle cx="6.5" cy="5.5" r="2.8"/><path d="M1.5 14a5 5 0 0 1 10 0M13 4v4m-2-2h4"/>'],
  ['contatti', 'Contatti', 4, '<path d="M4.5 1.5h8a1 1 0 0 1 1 1v11a1 1 0 0 1-1 1h-8a1 1 0 0 1-1-1v-11a1 1 0 0 1 1-1z"/><path d="M2.5 4.5h2m-2 3.5h2m-2 3.5h2"/><circle cx="8.5" cy="6.5" r="1.8"/><path d="M5.8 11.5a2.7 2.7 0 0 1 5.4 0"/>'],
  // Tempo e luce
  ['orologio', 'Orologio, recenti', 5, TONDO + '<path d="M8 4.5V8l2.5 1.5"/>'],
  ['sveglia', 'Sveglia', 5, '<circle cx="8" cy="8.5" r="5"/><path d="M8 6v2.5l1.8 1.2M2.5 3.5 4 2m9.5 1.5L12 2M4.5 13l-1 1.5m8-1.5 1 1.5"/>'],
  ['cronometro', 'Cronometro', 5, '<circle cx="8" cy="9" r="5"/><path d="M8 9V6.5m-1.5-5h3M8 1.5V4m4 .5 1-1"/>'],
  ['timer', 'Timer', 5, '<path d="M4 1.5h8m-8 13h8M5 1.5v1.8a3 3 0 0 0 1.2 2.4L8 7.2l1.8-1.5A3 3 0 0 0 11 3.3V1.5m-6 13v-1.8a3 3 0 0 1 1.2-2.4L8 8.8l1.8 1.5a3 3 0 0 1 1.2 2.4v1.8"/>'],
  ['calendario', 'Calendario', 5, '<rect x="2.5" y="3.5" width="11" height="10" rx="1"/><path d="M2.5 6.5h11M5.5 2v3m5-3v3"/><rect class="p" x="5" y="8.5" width="2" height="2" rx=".4"/>'],
  ['sole', 'Giorno, luminosità', 5, '<circle cx="8" cy="8" r="2.8"/><path d="M8 1.5V3m0 10v1.5M1.5 8H3m10 0h1.5M3.4 3.4l1.1 1.1m7 7 1.1 1.1M3.4 12.6l1.1-1.1m7-7 1.1-1.1"/>'],
  ['luna', 'Sera, notte, sospendi', 5, '<path d="M13 9.6A5.5 5.5 0 1 1 6.4 3a4.5 4.5 0 0 0 6.6 6.6z"/>'],
  ['alba', 'Alba', 5, '<path d="M1.5 12.5h13m-10 0a3.5 3.5 0 0 1 7 0M8 2.5v4m-2-2 2-2 2 2M2.5 8.5l1.2.8m9.8-.8-1.2.8"/>'],
  ['tramonto', 'Tramonto', 5, '<path d="M1.5 12.5h13m-10 0a3.5 3.5 0 0 1 7 0M8 6.5v-4m-2 2 2 2 2-2M2.5 8.5l1.2.8m9.8-.8-1.2.8"/>'],
  // Stato
  ['batteria', 'Batteria', 6, PILA + '<rect class="p" x="3" y="6" width="7" height="4" rx=".5"/>'],
  ['batteria-scarica', 'Batteria scarica', 6, PILA + '<rect class="p" x="3" y="6" width="1.8" height="4" rx=".5"/>'],
  ['batteria-carica', 'In carica', 6, PILA + '<path d="M8.2 5.5 6.2 8.3h3.2l-2 2.5"/>'],
  ['segnale', 'Segnale', 6, '<rect class="p" x="1.5" y="10.5" width="2" height="3" rx=".5"/><rect class="p" x="5" y="8" width="2" height="5.5" rx=".5"/><rect class="p" x="8.5" y="5.5" width="2" height="8" rx=".5"/><rect class="p" x="12" y="3" width="2" height="10.5" rx=".5"/>'],
  ['segnale-debole', 'Segnale debole', 6, '<rect class="p" x="1.5" y="10.5" width="2" height="3" rx=".5"/><rect class="p" x="5" y="8" width="2" height="5.5" rx=".5"/><rect x="9" y="6" width="1" height="7" rx=".5"/><rect x="12.5" y="3.5" width="1" height="9.5" rx=".5"/>'],
  ['wifi', 'Wi-Fi', 6, WIFI],
  ['wifi-assente', 'Wi-Fi assente', 6, WIFI + BARRA],
  ['bluetooth', 'Bluetooth', 6, '<path d="m4.5 5 7 6L8 14V2l3.5 3-7 6"/>'],
  ['aereo', 'Uso in aereo', 6, '<path d="M8 1.5c.7 0 1.2.7 1.2 1.6v3.1l5.3 3v1.6L9.2 9.3V12l1.8 1.3v1.2L8 13.7l-3 .8v-1.2L6.8 12V9.3L1.5 10.8V9.2l5.3-3V3.1c0-.9.5-1.6 1.2-1.6z"/>'],
  ['campana', 'Avvisi', 6, CAMPANA],
  ['silenzio', 'Silenzio', 6, CAMPANA + BARRA],
  ['sincronizza', 'Sincronizza', 6, '<path d="M2.5 8a5.5 5.5 0 0 1 9.5-3.8M13.5 8A5.5 5.5 0 0 1 4 11.8"/><path d="M12.5 1.5v3h-3m-6 10v-3h3"/>'],
  ['aggiornamento', 'Aggiornamento del sistema', 6, TONDO + '<path d="M8 4.5v6M5.5 8l2.5 2.5L10.5 8"/>'],
  ['scudo', 'Permessi, sicurezza', 6, '<path d="M8 1.5 13.5 3.5v4c0 3.2-2.3 5.8-5.5 7-3.2-1.2-5.5-3.8-5.5-7v-4z"/>'],
  ['chiave', 'Password, chiave', 6, '<circle cx="5" cy="11" r="3"/><path d="m7.2 8.8 6.3-6.3m-2 2L13 6M9.5 6.5 11 8"/>'],
  ['spegni', 'Spegni', 6, '<path d="M8 1.5v6M4.5 3.8a5.5 5.5 0 1 0 7 0"/>'],
  ['fatto', 'Fatto', 6, '<path d="m2.5 8.5 3.5 3.5 7.5-7.5"/>'],
  ['riuscito', 'Riuscito', 6, TONDO + '<path d="m5.3 8.2 1.9 1.9 3.6-3.8"/>'],
  ['avviso', 'Avvertenza', 6, '<path d="M7.1 2.6a1 1 0 0 1 1.8 0l5.3 9.6a1 1 0 0 1-.9 1.5H2.7a1 1 0 0 1-.9-1.5z"/><path d="M8 6.5v3"/><circle class="p" cx="8" cy="11.5" r=".8"/>'],
  ['errore', 'Errore', 6, TONDO + '<path d="M8 4.8v3.7"/><circle class="p" cx="8" cy="11" r=".8"/>'],
  ['che-cose', 'Che cos\'è? Aiuto', 6, TONDO + '<path d="M6.2 6.3a1.9 1.9 0 1 1 2.6 1.8c-.5.2-.8.6-.8 1.1v.4"/><circle class="p" cx="8" cy="11.4" r=".8"/>'],
  // Sistema
  ['indice', 'Indice (Super)', 7, '<path class="v" d="M3 4h4.5M3 8h9M3 12h4.5"/><circle class="p" cx="12" cy="3.8" r="2"/>'],
  ['orizzonte', 'Orizzonte', 7, '<path d="M1.5 12.5h13"/><path d="M2.5 12.5v-5a1 1 0 0 1 1-1H7a1 1 0 0 1 1 1v5m2 0V9a1 1 0 0 1 1-1h2.5a1 1 0 0 1 1 1v3.5"/>'],
  ['tavoli', 'Tavoli', 7, '<rect x="4.5" y="4.5" width="7" height="7" rx="1"/><path d="M2 5.5v5m12-5v5"/>'],
  ['finestra', 'Foglio, finestra', 7, RIQUADRO + '<path d="M1.5 5.5h13"/><circle class="p" cx="12" cy="4" r=".8"/>'],
  ['pannello-rapido', 'Pannello rapido', 7, '<rect x="1.5" y="2.5" width="13" height="4.5" rx="2.25"/><circle class="p" cx="12.2" cy="4.75" r="1.2"/><rect x="1.5" y="9" width="13" height="4.5" rx="2.25"/><circle cx="3.8" cy="11.25" r="1.2"/>'],
  ['foglio-del-giorno', 'Foglio del giorno (ritagli)', 7, '<rect x="1.5" y="1.5" width="6" height="7" rx="1"/><rect x="9.5" y="1.5" width="5" height="4" rx="1"/><rect x="9.5" y="7.5" width="5" height="7" rx="1"/><rect x="1.5" y="10.5" width="6" height="4" rx="1"/>'],
  ['cartellino', 'Cartellino (attività in corso)', 7, '<path d="M5 4.5h8.5a1 1 0 0 1 1 1v5a1 1 0 0 1-1 1H5L1.5 8z"/><circle cx="5" cy="8" r="1"/>'],
  ['vassoio', 'Vassoio (cose copiate)', 7, '<path d="M1.5 9.5H5l1 2h4l1-2h3.5"/><path d="M1.5 9.5v3a1 1 0 0 0 1 1h11a1 1 0 0 0 1-1v-3l-2-6.5h-9z"/>'],
  ['diario', 'Diario', 7, '<path d="M3.5 2.5a1 1 0 0 1 1-1h8v13h-8a1 1 0 0 1-1-1z"/><path d="M3.5 12.5a1 1 0 0 1 1-1h8M6 4.5h4"/>'],
  ['impostazioni', 'Impostazioni', 7, '<path d="' + RUOTA + '"/><circle cx="8" cy="8" r="2"/>'],
  ['comandi', 'Comandi', 7, '<rect x="1.5" y="3.5" width="13" height="9" rx="1"/><path d="m4.5 6.5 2 1.5-2 1.5M8 9.5h3.5"/>'],
  // Luoghi e file
  ['casa', 'Casa', 8, '<path d="M2 7.5 8 2.5l6 5"/><path d="M3.5 6.5v6a1 1 0 0 0 1 1H7V10h2v3.5h2.5a1 1 0 0 0 1-1v-6"/>'],
  ['scrivania', 'Scrivania', 8, SCHERMO + '<path d="M5.5 14.5h5M8 11.5v3"/><rect x="3.5" y="4.5" width="2" height="2" rx=".4"/><rect x="3.5" y="7.5" width="2" height="2" rx=".4"/>'],
  ['documenti', 'Documenti', 8, '<path d="' + FOGLIO + '"/><path d="M9 1.5V5h3.5M6 8.5h4m-4 3h4"/>'],
  ['immagini', 'Immagini', 8, RIQUADRO + '<path d="m1.5 11 3.8-3.8a1 1 0 0 1 1.4 0L10 10.5l1.3-1.3a1 1 0 0 1 1.4 0l1.8 1.8"/><circle cx="10.5" cy="6" r="1.3"/>'],
  ['musica', 'Musica', 8, '<path d="M6 12V3.5L13.5 2v8.5"/><circle cx="4.3" cy="12" r="1.7"/><circle cx="11.8" cy="10.5" r="1.7"/>'],
  ['filmati', 'Filmati', 8, '<rect x="2.5" y="1.5" width="11" height="13" rx="1"/><path d="M5 1.5v13m6-13v13M2.5 5H5M2.5 8H5m-2.5 3H5m6-6h2.5M11 8h2.5M11 11h2.5"/>'],
  ['cartella', 'Cartella', 8, '<path d="' + CARTELLA + '"/>'],
  ['file', 'File', 8, '<path d="' + FOGLIO + '"/><path d="M9 1.5V5h3.5"/>'],
  ['testo', 'Testo', 8, '<path d="M2.5 3.5h11m-11 3h11m-11 3h11m-11 3h7"/>'],
  ['codice', 'Codice', 8, '<path d="M5.5 4.5 2 8l3.5 3.5m5-7L14 8l-3.5 3.5M9.2 2.5 6.8 13.5"/>'],
  ['archivio', 'Archivio compresso', 8, '<rect x="1.5" y="2.5" width="13" height="3.5" rx=".5"/><path d="M2.5 6v6.5a1 1 0 0 0 1 1h9a1 1 0 0 0 1-1V6m-7 2.5h3"/>'],
  ['pacchetto', 'Pacchetto (.hpk)', 8, '<path d="M8 1.5 14 4.5v7l-6 3-6-3v-7z"/><path d="m2 4.5 6 3 6-3m-6 3v7"/>'],
  ['griglia', 'Foglio di calcolo', 8, '<rect x="2.5" y="2.5" width="11" height="11" rx="1"/><path d="M2.5 6.5h11m-11 3.5h11M6.5 2.5v11"/>'],
  ['scena', 'Presentazione', 8, SCHERMO + '<path d="M8 11.5v3m-2.5 0h5m-6-6 2.5-2.5 2 2L11.5 5.5"/>'],
  ['disco', 'Disco', 8, '<rect x="1.5" y="4.5" width="13" height="7" rx="1.5"/><circle class="p" cx="11.5" cy="8" r=".9"/><path d="M4 8h4"/>'],
  ['chiavetta', 'Chiavetta', 8, '<rect x="4.5" y="6.5" width="7" height="8" rx="1"/><path d="M5.5 6.5v-4h5v4M7 4.5h0m2 0h0"/>'],
  ['rete', 'Rete', 8, '<rect x="5.5" y="1.5" width="5" height="4" rx=".5"/><rect x="1.5" y="10.5" width="5" height="4" rx=".5"/><rect x="9.5" y="10.5" width="5" height="4" rx=".5"/><path d="M8 5.5V8M4 10.5V8h8v2.5"/>'],
  ['server', 'Server', 8, '<rect x="2.5" y="2.5" width="11" height="4.5" rx="1"/><rect x="2.5" y="9" width="11" height="4.5" rx="1"/><circle class="p" cx="5" cy="4.75" r=".8"/><circle class="p" cx="5" cy="11.25" r=".8"/>'],
  ['caratteri', 'Caratteri', 8, '<path d="M1.5 13.5 5 3h1l3.5 10.5M2.8 10h5.4"/><circle cx="12" cy="11.2" r="2.1"/><path d="M14.1 9v4.5"/>'],
  ['dizionario', 'Dizionario', 8, '<path d="M8 4C6.5 2.8 4.5 2.3 1.5 2.5v10c3-.2 5 .3 6.5 1.5 1.5-1.2 3.5-1.7 6.5-1.5v-10C11.5 2.3 9.5 2.8 8 4zm0 0v10"/>'],
  ['globo', 'Browser, rete pubblica', 8, TONDO + '<path d="M2 8h12M8 2c-1.8 1.7-2.6 3.7-2.6 6s.8 4.3 2.6 6m0-12c1.8 1.7 2.6 3.7 2.6 6s-.8 4.3-2.6 6"/>'],
  ['bussola', 'Strumenti, bussola', 8, TONDO + '<path d="m10.5 5.5-1.4 3.6-3.6 1.4 1.4-3.6z"/>'],
  ['calcolatrice', 'Calcolatrice', 8, '<rect x="3" y="1.5" width="10" height="13" rx="1.5"/><rect x="5" y="3.5" width="6" height="2.5" rx=".5"/><circle class="p" cx="5.8" cy="8.5" r=".75"/><circle class="p" cx="8" cy="8.5" r=".75"/><circle class="p" cx="10.2" cy="8.5" r=".75"/><circle class="p" cx="5.8" cy="11.5" r=".75"/><circle class="p" cx="8" cy="11.5" r=".75"/><circle class="p" cx="10.2" cy="11.5" r=".75"/>'],
  ['terminale', 'Terminale', 8, RIQUADRO + '<path d="m4.5 6 2 2-2 2m4 .5h3"/>'],
  ['anteprima', 'Anteprima', 8, '<path d="M8.5 14.5h-4a1 1 0 0 1-1-1v-11a1 1 0 0 1 1-1H9l3.5 3.5V7"/><path d="M9 1.5V5h3.5"/><circle cx="10.5" cy="10.5" r="2.3"/><path d="m12.2 12.2 2 2"/>'],
  ['dado', 'Giochi', 8, '<rect x="2.5" y="2.5" width="11" height="11" rx="2"/><circle class="p" cx="5.5" cy="5.5" r=".9"/><circle class="p" cx="8" cy="8" r=".9"/><circle class="p" cx="10.5" cy="10.5" r=".9"/>'],
  // Dispositivi
  ['schermo', 'Schermo', 9, SCHERMO + '<path d="M5.5 14.5h5M8 11.5v3"/>'],
  ['tastiera', 'Tastiera', 9, '<rect x="1.5" y="4" width="13" height="8" rx="1"/><path d="M4.5 9.5h7"/><circle class="p" cx="4" cy="6.5" r=".65"/><circle class="p" cx="6.5" cy="6.5" r=".65"/><circle class="p" cx="9" cy="6.5" r=".65"/><circle class="p" cx="11.5" cy="6.5" r=".65"/>'],
  ['mouse', 'Mouse', 9, '<rect x="4" y="1.5" width="8" height="13" rx="4"/><path d="M8 1.5v4"/>'],
  ['pad', 'Pad, Studio', 9, '<path d="M4.8 4.5h6.4a3.3 3.3 0 0 1 3.2 2.6l.6 3a1.9 1.9 0 0 1-3.2 1.7l-1.3-1.3h-5l-1.3 1.3A1.9 1.9 0 0 1 1 10.1l.6-3a3.3 3.3 0 0 1 3.2-2.6z"/><path d="M4.5 6.5V9M3.3 7.8h2.5"/><circle class="p" cx="10.5" cy="7" r=".75"/><circle class="p" cx="12" cy="8.5" r=".75"/>'],
  ['croce', 'Croce direzionale', 9, '<path d="M6.5 2.5A.5.5 0 0 1 7 2h2a.5.5 0 0 1 .5.5v4h4a.5.5 0 0 1 .5.5v2a.5.5 0 0 1-.5.5h-4v4a.5.5 0 0 1-.5.5H7a.5.5 0 0 1-.5-.5v-4h-4A.5.5 0 0 1 2 9V7a.5.5 0 0 1 .5-.5h4z"/>'],
  ['telefono', 'Telefono (dispositivo)', 9, '<rect x="4.5" y="1.5" width="7" height="13" rx="1.5"/><path d="M7 12.5h2"/>'],
  ['tablet', 'Tablet', 9, '<rect x="2.5" y="1.5" width="11" height="13" rx="1.5"/><path d="M7 12.5h2"/>'],
  ['tastierino', 'Telefono a tasti', 9, '<rect x="4" y="1.5" width="8" height="13" rx="1.5"/><rect x="5.5" y="3" width="5" height="4" rx=".5"/><circle class="p" cx="6" cy="9.3" r=".6"/><circle class="p" cx="8" cy="9.3" r=".6"/><circle class="p" cx="10" cy="9.3" r=".6"/><circle class="p" cx="6" cy="11.8" r=".6"/><circle class="p" cx="8" cy="11.8" r=".6"/><circle class="p" cx="10" cy="11.8" r=".6"/>'],
  ['cuffie', 'Cuffie', 9, '<path d="M2.5 10.5V8a5.5 5.5 0 0 1 11 0v2.5"/><path d="M2.5 10h2v4h-1a1 1 0 0 1-1-1zm11 0h-2v4h1a1 1 0 0 0 1-1z"/>'],
  // Il computer da dentro (Monitor attività)
  ['cruscotto', 'Cruscotto, misure', 9, '<path d="M2.8 12a6 6 0 1 1 10.4 0M8 9l2.6-3.1M8 3v1.2M2.9 7.6l1.2.4M13.1 7.6l-1.2.4"/><circle class="p" cx="8" cy="9" r="1"/>'],
  ['strati', 'Strati del sistema', 9, '<path d="M8 1.8 14.2 5 8 8.2 1.8 5z"/><path d="m1.8 8.2 6.2 3.2 6.2-3.2M1.8 11.2l6.2 3.2 6.2-3.2"/>'],
  ['processore', 'Processore', 9, '<rect x="4" y="4" width="8" height="8" rx="1"/><rect x="6.5" y="6.5" width="3" height="3" rx=".5"/><path d="M6 4V1.8M10 4V1.8M6 14.2V12M10 14.2V12M4 6H1.8M4 10H1.8M14.2 6H12M14.2 10H12"/>'],
  ['memoria', 'Memoria', 9, '<rect x="1.5" y="4" width="13" height="6.5" rx="1"/><path d="M4 10.5v2M6.7 10.5v2M9.3 10.5v2M12 10.5v2M4.5 6v2.5M8 6v2.5M11.5 6v2.5"/>'],
  ['scheda-grafica', 'Scheda grafica', 9, '<path d="M1.5 2.5v11"/><rect x="3" y="4" width="11.5" height="7" rx="1"/><circle cx="8.8" cy="7.5" r="2"/><path d="M5 11v2h4.5v-2"/>'],
  // Musica (Diapason)
  ['tamburo', 'Batteria che si suona', 10, '<ellipse cx="8" cy="7" rx="5.5" ry="2"/><path d="M2.5 7v4.5c0 1.1 2.5 2 5.5 2s5.5-.9 5.5-2V7M3.5 2l3 3.2M12.5 2l-3 3.2"/>'],
  ['chitarra', 'Chitarra', 10, '<path d="M13.5 2.5 8.9 7.1M9.3 6.7C8 5.6 6.4 5.9 5.8 7c-.6 1-1.4.9-2.2 1.7-1.3 1.2-1.1 3-.1 4 1 1 2.8 1.2 4-.1.8-.8.7-1.6 1.7-2.2 1.1-.6 1.4-2.3.1-3.7z"/><circle cx="6.3" cy="9.7" r=".9"/>'],
  ['basso', 'Basso', 10, '<path d="M10.5 2.5v11M5.5 2.5v11M5.5 5h5M5.5 8h5M5.5 11h5"/>'],
  ['arco', 'Archi', 10, '<path d="m2.5 13.5 11-11M4 14c3.5-.5 9.5-6 10-10"/>'],
  ['tasti', 'Pianoforte e tastiere', 10, '<rect x="1.5" y="3.5" width="13" height="9" rx="1"/><path d="M5.8 7.5v5M10.2 7.5v5"/><path class="v" d="M5.8 4.5v2.5M10.2 4.5v2.5"/>'],
  ['fiato', 'Fiati', 10, '<path d="M2.5 6.5v3M2.5 8h7M9.5 6v4l4.5 2.5v-9zM5 8v2.5a1 1 0 0 0 1 1h1.5a1 1 0 0 0 1-1V8"/>'],
  ['passi', 'Percussioni e passi', 10, '<rect class="p" x="2.5" y="2.5" width="4.5" height="4.5" rx="1"/><rect x="9" y="2.5" width="4.5" height="4.5" rx="1"/><rect x="2.5" y="9" width="4.5" height="4.5" rx="1"/><rect class="p" x="9" y="9" width="4.5" height="4.5" rx="1"/>'],
  ['metronomo', 'Metronomo', 10, '<path d="M6 2.5h4l2.5 11h-9zM8 10.5l3.5-6"/>'],
  ['scegli', 'Freccia per scegliere', 10, '<path d="M4.5 2.5v10.3l2.6-2.4 1.8 3.9 1.7-.8-1.8-3.8h3.6z"/>'],
  ['onda', 'Suono registrato', 10, '<path d="M2.5 7v2M5 5v6M7.5 2.5v11M10 5.5v5M12.5 7v2"/>'],
  ['passaggio', 'Passaggio fra due riprese', 3, '<path d="M2.5 4v8L8 8zM13.5 4v8L8 8z"/>'],
];

// Tessere delle app: tessera piena nel pigmento della famiglia, segno bianco (quasi nero di sera) e sotto il tratto
// la macchia in un tono più profondo, come una stampa a due passaggi.
// [id, nome, segno, pigmento, macchia (forme della griglia 16, piene)]
const TESSERE = [
  ['file', 'File', 'cartella', 'sabbia', '<path d="' + CARTELLA + '"/>'],
  ['testo', 'Testo', 'testo', 'sabbia', '<rect x="1.5" y="4.6" width="11.5" height="3.8" rx="1.2"/>'],
  ['documenti', 'Documenti', 'documenti', 'sabbia', '<path d="' + FOGLIO + '"/>'],
  ['griglia', 'Griglia', 'griglia', 'sabbia', '<path d="M2.5 6.5v-3a1 1 0 0 1 1-1h9a1 1 0 0 1 1 1v3zm0 0h4v7h-3a1 1 0 0 1-1-1z"/>'],
  ['scena', 'Scena', 'scena', 'sabbia', '<rect x="1.5" y="2.5" width="13" height="9" rx="1"/>'],
  ['dizionario', 'Dizionario', 'dizionario', 'sabbia', '<path d="M8 4c1.5-1.2 3.5-1.7 6.5-1.5v10c-3-.2-5 .3-6.5 1.5z"/>'],
  ['caratteri', 'Caratteri', 'caratteri', 'sabbia', '<circle cx="12" cy="11.2" r="2.6"/>'],
  ['telefono', 'Telefono', 'chiama', 'lago', '<path d="' + CORNETTA + '"/>'],
  ['messaggi', 'Messaggi', 'messaggio', 'lago', '<path d="' + BOLLA + '"/>'],
  ['posta', 'Posta', 'posta', 'lago', '<rect x="1.5" y="3.5" width="13" height="9" rx="1"/>'],
  ['contatti', 'Contatti', 'contatti', 'lago', '<path d="M4.5 1.5h8a1 1 0 0 1 1 1v11a1 1 0 0 1-1 1h-8a1 1 0 0 1-1-1v-11a1 1 0 0 1 1-1z"/>'],
  ['browser', 'Browser', 'globo', 'lago', '<circle cx="8" cy="8" r="6"/>'],
  ['calendario', 'Calendario', 'calendario', 'salvia', '<path d="M2.5 6.5v-2a1 1 0 0 1 1-1h9a1 1 0 0 1 1 1v2z"/>'],
  ['orologio', 'Orologio', 'orologio', 'salvia', '<circle cx="8" cy="8" r="6"/>'],
  ['calcolatrice', 'Calcolatrice', 'calcolatrice', 'salvia', '<rect x="3" y="1.5" width="10" height="13" rx="1.5"/>'],
  ['strumenti', 'Strumenti', 'bussola', 'salvia', '<circle cx="8" cy="8" r="6"/>'],
  ['foto', 'Foto', 'immagini', 'glicine', '<path d="m1.5 11 3.8-3.8a1 1 0 0 1 1.4 0L10 10.5l1.3-1.3a1 1 0 0 1 1.4 0l1.8 1.8v1.5a1 1 0 0 1-1 1h-11a1 1 0 0 1-1-1z"/><circle cx="10.5" cy="6" r="1.3"/>'],
  ['musica', 'Musica', 'musica', 'glicine', '<circle cx="4.3" cy="12" r="2.3"/><circle cx="11.8" cy="10.5" r="2.3"/><path d="M6 3.5 13.5 2v2.5L6 6z"/>'],
  ['anteprima', 'Anteprima', 'anteprima', 'glicine', '<path d="M9 1.5H4.5a1 1 0 0 0-1 1v11a1 1 0 0 0 1 1h7a1 1 0 0 0 1-1V5z"/>'],
  ['fotocamera', 'Fotocamera', 'fotocamera', 'glicine', '<path d="M1.5 5.5a1 1 0 0 1 1-1h2.2l1.1-1.6a1 1 0 0 1 .8-.4h2.8a1 1 0 0 1 .8.4l1.1 1.6h2.2a1 1 0 0 1 1 1v7a1 1 0 0 1-1 1h-11a1 1 0 0 1-1-1z"/>'],
  ['studio', 'Studio', 'pad', 'glicine', '<path d="M4.8 4.5h6.4a3.3 3.3 0 0 1 3.2 2.6l.6 3a1.9 1.9 0 0 1-3.2 1.7l-1.3-1.3h-5l-1.3 1.3A1.9 1.9 0 0 1 1 10.1l.6-3a3.3 3.3 0 0 1 3.2-2.6z"/>'],
  ['giochi', 'Giochi', 'dado', 'glicine', '<rect x="2.5" y="2.5" width="11" height="11" rx="2"/>'],
  ['impostazioni', 'Impostazioni', 'impostazioni', 'ardesia', '<path d="' + RUOTA + '"/>'],
  ['terminale', 'Terminale', 'terminale', 'ardesia', '<rect x="1.5" y="2.5" width="13" height="11" rx="1"/>'],
  ['dischi', 'Dischi', 'disco', 'ardesia', '<rect x="1.5" y="4.5" width="13" height="7" rx="1.5"/>'],
  ['server', 'Server', 'server', 'ardesia', '<rect x="2.5" y="2.5" width="11" height="4.5" rx="1"/><rect x="2.5" y="9" width="11" height="4.5" rx="1"/>'],
  ['installa', 'Installa', 'pacchetto', 'ardesia', '<path d="M8 1.5 14 4.5 8 7.5 2 4.5z"/>'],
  ['cestino', 'Cestino', 'cestino', 'ardesia', '<path d="m3.8 4.5.7 8.1a1 1 0 0 0 1 .9h5a1 1 0 0 0 1-.9l.7-8.1z"/>'],
  ['informazioni', 'Informazioni', 'info', 'ardesia', '<circle cx="8" cy="8" r="6"/>'],
  ['aiuto', 'Aiuto', 'che-cose', 'ardesia', '<circle cx="8" cy="8" r="6"/>'],
];

// Fogli dei file: carta con l'angolo piegato del colore dell'app che li apre, e il segno del tipo.
// [id, nome, pigmento, segno]
const FOGLI = [
  ['documento', 'Documento (.hdoc, .docx, .odt)', 'sabbia', 'testo'],
  ['testo-semplice', 'Testo (.txt, .md)', 'sabbia', 'testo'],
  ['foglio-calcolo', 'Foglio di calcolo (.ods, .xlsx)', 'sabbia', 'griglia'],
  ['presentazione', 'Presentazione (.odp, .pptx)', 'sabbia', 'scena'],
  ['immagine', 'Immagine', 'glicine', 'immagini'],
  ['audio', 'Audio', 'glicine', 'musica'],
  ['video', 'Video', 'glicine', 'riproduci'],
  ['pdf', 'PDF', 'glicine', 'anteprima'],
  ['contatto', 'Contatto (.vcf)', 'lago', 'persona'],
  ['evento', 'Evento (.ics)', 'salvia', 'calendario'],
  ['codice', 'Codice', 'ardesia', 'codice'],
  ['archivio', 'Archivio (.zip, .tar)', 'ardesia', 'archivio'],
  ['pacchetto', 'Pacchetto (.hpk)', 'ardesia', 'pacchetto'],
  ['sconosciuto', 'Sconosciuto', 'ardesia', 'che-cose'],
];

// Cartelle speciali: cartella di sabbia con il segno del luogo sul davanti.
const CARTELLE = [['cartella', 'Cartella', null], ['casa', 'Casa', 'casa'], ['scrivania', 'Scrivania', 'scrivania'],
  ['documenti', 'Documenti', 'documenti'], ['scaricati', 'Scaricati', 'scarica'], ['immagini', 'Immagini', 'immagini'],
  ['musica', 'Musica', 'musica'], ['filmati', 'Filmati', 'filmati'], ['giochi', 'Giochi', 'dado']];

const segno = id => { const s = SEGNI.find(x => x[0] === id); if (!s) throw new Error('segno ' + id); return s[3]; };
const SVG16 = (inner, extra = '') => '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1" stroke-linecap="round" stroke-linejoin="round"' + extra + '><style>.p{fill:currentColor;stroke:none}.pf{fill:currentColor}.v{stroke-width:2}</style>' + inner + '</svg>';
// Tessera a 48: carta 4..44 con angolo 22%, segno ×1,5 al centro (tratto 2 a 48 punti), macchia spostata di mezza
// unità in basso a destra come una stampa a due passaggi.
function tessera(t, c) {
  const [id, , s, pig, macchia] = t;
  return '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 48 48"><rect x="4" y="4" width="40" height="40" rx="10.4" fill="' + c[pig] + '"/>' +
    '<g transform="translate(12 12) scale(1.5)"><g transform="translate(.5 .5)" fill="' + c.ombra + '" stroke="none">' + macchia + '</g>' +
    '<g fill="none" stroke="' + c.su + '" stroke-width="1.333" stroke-linecap="round" stroke-linejoin="round" color="' + c.su + '"><style>.p{fill:currentColor;stroke:none}.pf{fill:currentColor}.v{stroke-width:2}</style>' + segno(s) + '</g></g></svg>';
}
// Tessera tonda delle isole in basso (Ivan 21/12/2026): la stessa tessera tagliata a cerchio, segno uguale.
const tonda = (t, c) => tessera(t, c).replace('viewBox="0 0 48 48"><rect x="4" y="4" width="40" height="40" rx="10.4"', 'viewBox="4 4 40 40"><rect x="4" y="4" width="40" height="40" rx="20"');
// Foglio a 48: carta 32×41 con l'angolo piegato di 13 e il segno ×1,25 nel pigmento della famiglia.
const FOGLIO48 = 'M9.5 3.5h18l13 13v27a1 1 0 0 1-1 1h-30a1 1 0 0 1-1-1v-39a1 1 0 0 1 1-1z', PIEGA48 = 'M27.5 3.5v11a2 2 0 0 0 2 2h11z';
function foglio(f, c) {
  const [id, , pig, s] = f;
  return '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 48 48"><path d="' + FOGLIO48 + '" fill="' + c.carta + '" stroke="' + c.bordo + '"/>' +
    '<path d="' + PIEGA48 + '" fill="' + c[pig] + '" stroke="' + c.bordo + '" stroke-linejoin="round"/>' +
    '<g transform="translate(14.5 19) scale(1.25)" fill="none" stroke="' + c[pig] + '" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round" color="' + c[pig] + '"><style>.p{fill:currentColor;stroke:none}.pf{fill:currentColor}.v{stroke-width:2}</style>' + segno(s) + '</g></svg>';
}
function cartella(k, c) {
  const [id, , s] = k;
  return '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 48 48"><path d="M4.5 12.5a2 2 0 0 1 2-2h11l4 4h20a2 2 0 0 1 2 2v21a2 2 0 0 1-2 2h-35a2 2 0 0 1-2-2z" fill="' + c.cartellaScura + '"/>' +
    '<path d="M4.5 18.5a2 2 0 0 1 2-2h35a2 2 0 0 1 2 2v19a2 2 0 0 1-2 2h-35a2 2 0 0 1-2-2z" fill="' + c.cartella + '"/>' +
    (s ? '<g transform="translate(16 20) scale(1)" fill="none" stroke="rgba(0,0,0,.55)" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round" color="rgba(0,0,0,.55)"><style>.p{fill:currentColor;stroke:none}.pf{fill:currentColor}.v{stroke-width:2}</style>' + segno(s) + '</g>' : '') + '</svg>';
}
const TINTE = {
  giorno: { carta: '#FFFFFF', bordo: '#D8D0C4', inchiostro: '#0D1B2E', su: '#FFFFFF', ombra: 'rgba(0,0,0,.2)', cartella: '#F0A73A', cartellaScura: '#C98418',
    sabbia: '#C97C14', lago: '#2B6FD8', salvia: '#208F5A', glicine: '#7653D6', ardesia: '#5A6A80' },
  notte: { carta: '#1F232A', bordo: '#3A3F47', inchiostro: '#EEF2F6', su: '#0A0D12', ombra: 'rgba(255,255,255,.3)', cartella: '#F5B83D', cartellaScura: '#B98526',
    sabbia: '#F5B83D', lago: '#33C8F5', salvia: '#3DDC97', glicine: '#B68CFF', ardesia: '#93A0B2' },
};
if (typeof module !== 'undefined') module.exports = { GRUPPI, SEGNI, TESSERE, FOGLI, CARTELLE, TINTE, SVG16, FOGLIO48, PIEGA48, tessera, tonda, foglio, cartella, segno };
