# Ricognizione estetica delle app di messaggi

Richiesta di Ivan (20/12/2026): capire i punti di forza estetici delle app esistenti, anche cinesi, russe e di nicchia, per Messaggi (`docs/messaggi-sicuri.md`).
Metodo onesto: i giudizi estetici sono miei, da conoscenza delle app; ho verificato a campione (WeChat: NN/g, MAX: Wikipedia, entrambi senza dettagli grafici).
Cose recenti o incerte sono segnate «da verificare». Nessuna app è copiata: si prende l'idea, non il disegno.

## 1. Le app, una riga ciascuna

**Occidentali**

| App | Forza estetica | Da prendere |
|---|---|---|
| iMessage | colore come informazione (blu = chat, verde = SMS), bolle con coda, effetti con peso | il segno del canale (già Trama/SMS) |
| WhatsApp | quasi nessun cromo, velocità, vocali con onda, spunte | sobrietà e chiarezza dei «consegnato/letto» |
| Telegram | animazioni fluide, sticker vettoriali animati, sfondi con motivi e gradienti, cartelle, ricerca globale, reazioni a tutto schermo | sfondi generativi, cartelle (già), movimento con senso |
| Signal | calma, colore e sfumatura scelti per conversazione, «Note a me stesso» | colore per persona (già), Appunti (già) |
| Messenger | tema per conversazione, gradienti, emoji come gesto | tema di conversazione |
| Snapchat | prima la fotocamera, navigazione a gesti, avatar personali, colori saturi | gesti e fotocamera a un tocco (da valutare) |
| Discord | identità di comunità, ruoli colorati, profili ricchi, scuro ben fatto | colore e ruolo come identità di gruppo |
| Slack | densità ordinata, conversazioni a filo, emoji proprie | modo «denso» sulla scrivania |
| Google Messages | Material You: colore preso dallo sfondo | la luce che segue l'ora (già) |
| Threema, Wire | rigore svizzero/aziendale, pochissimo rumore | sobrietà delle schermate di sicurezza |

**Cinesi**

| App | Forza estetica | Da prendere |
|---|---|---|
| WeChat | cromo minimo, ma dentro la chat vivono **oggetti**: pacchetti rossi (rosso e oro, apertura animata), biglietti, mini-programmi | «Carte» nella chat (§2) e il rito del pacchetto rosso |
| QQ | personalizzazione estrema (bolle, pendenti dell'avatar, livelli), cultura giovane | bolle e avatar con carattere, ma scelti dall'utente |
| DingTalk | «DING»: l'urgenza sale di livello (app, poi SMS, poi chiamata), «chi ha letto» | allarme graduato solo per persone fidate (già la «carta quieta») |
| Feishu/Lark | aria, bianco e blu, documenti dentro la chat, conversazioni a tema | documento come carta nella chat |
| Douyin, Xiaohongshu (messaggi) | il contenuto condiviso è una scheda ricca, non un link | anteprima ricca dei link, spenta per chi vuole |

**Giappone, Corea, altri** (da verificare i dettagli recenti)

| App | Forza estetica | Da prendere |
|---|---|---|
| LINE | gli **sticker** sono il marchio (personaggi, negozio dei creatori), verde pulito | un piccolo set di sticker vettoriali nostri |
| KakaoTalk | bolla gialla inconfondibile, emoticon a personaggi, regali | un colore firma per la propria bolla |
| Viber | viola netto, sticker, comunità; diffusa anche nell'Est Europa | identità cromatica forte |
| Zalo, imo, Botim, Hike | interfacce molto semplici per reti lente e telefoni economici | la leggerezza (utile per il GBA) |

**Russe e dell'Est** (da verificare)

| App | Forza estetica | Da prendere |
|---|---|---|
| Telegram (nata in Russia) | vedi sopra: è il riferimento per fluidità e personalizzazione | — |
| MAX (VK, 2025) | «superapp»: chat, mini-app, pagamenti, servizi pubblici; linee molto vicine a Telegram | idea dei mini-servizi dentro la chat, **non** il modello (stampa: sorveglianza, niente cifratura di base) |
| VK Messenger, Sferum, TamTam, ICQ, Yandex Messenger | interfacce pulite, bot e servizi integrati | poco di nuovo; bot come «Carte» |

**Di nicchia e per la privacy**

| App | Forza estetica | Da prendere |
|---|---|---|
| Session, SimpleX, Briar, Delta Chat | forti nella sostanza (senza numero, a cipolla, senza server, via mesh), ma spartane o tecniche | **qui c'è lo spazio**: stessa sostanza, pelle da WeChat/Telegram |
| Element/Matrix | potenza da Discord, ma complessa | stanze e gruppi, senza la complessità |
| Beeper | una sola casella per tutte le chat, pulita | «tutto in un elenco» (già) |
| Bitchat, Damus (Nostr) | l'identità è una chiave, estetica da cultura hacker | identità-chiave, resa gentile |

## 2. Gli ingredienti che contano

1. **Colore come informazione** (iMessage, Kakao): il canale si capisce a colpo d'occhio. *Fatto* (tavola 04).
2. **Identità scelta da chi scrive** (QQ, Telegram, Discord, Messenger): colore per persona *fatto* (tavola 08); manca lo **sfondo generativo per conversazione** (motivi vettoriali dal colore della persona, `docs/vector-generative.md`: niente immagini pesanti, buono anche sul GBA in 4 colori).
3. **Carte nella chat** (WeChat, Feishu, MAX): posizione, evento, file, biglietto, auguri, anche un «pacchetto» di auguri da aprire. L'app dichiara i dati, il **sistema disegna la carta** (patto app-sistema, `docs/forme.md`): una sola grafica per tutte le app, uguale dal GBA al PC. Niente codice di terzi dentro la chat.
4. **Movimento con significato** (Telegram, iMessage): il sigillo che si chiude, la miccia che si consuma, la carta che si apre. Regola: movimento spento con «movimento ridotto» e assente sul GBA.
5. **Un personaggio** (LINE, Kakao, Telegram): sticker vettoriali nostri, in formato aperto leggero; sul GBA a pixel.
6. **Urgenza graduata** (DingTalk): «Suona anche se è silenzioso» per 1-3 persone scelte; è l'Allarme di sistema già deciso.
7. **Poco cromo** (WeChat, WhatsApp, Signal): ciò che non è conversazione sparisce; barra in fondo come negli altri programmi.
8. **Densità a scelta** (Slack, Discord): comoda sul telefono, densa sulla scrivania.

## 3. Cosa evitare

- La superapp chiusa (WeChat, MAX): tutto in un posto, ma scelto da altri; da noi i servizi sono carte dichiarate e revocabili.
- Trucchi per tenerti dentro: serie di giorni (Snapchat), pallini rossi ansiosi, pubblicità.
- Estetica da «strumento tecnico» (Briar, SimpleX): la sicurezza non deve sembrare una fatica.

## 4. Proposta di prossime tavole

- **09 Sfondi e temi**: 6 sfondi generativi dal colore della persona, tema di conversazione, sera.
- **10 Carte nella chat**: posizione, evento, file, biglietto, auguri/pacchetto; stessa carta su telefono, tasti e scrivania.
- **11 Sticker e personaggi**: un set di prova vettoriale + versione a pixel.
