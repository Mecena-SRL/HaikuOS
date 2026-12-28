# Impostazioni di sistema

> Stato: **fatto in parte** (15/12/2026). Ivan ha scelto la prima risposta di ogni domanda (sotto); le Impostazioni sono rifatte
> come quelle di KDE con le caselle grandi: vedi «Com'è oggi» in fondo e [carta-e-luce.md](carta-e-luce.md) §6.
> Regole di base in §3 (Libero, Comodità, Fisso) e §5 fase 8.

## Da dove partono gli altri sistemi (sintesi)

- **Windows 11**: categorie in colonna a sinistra, ricerca in alto, pagina «Impostazioni consigliate» al primo avvio.
- **GNOME / KDE**: elenco a sinistra con icone, ricerca che porta alla singola voce, pannelli che si aprono anche da riga di comando.
- **Android / ChromeOS**: pagina di benvenuto con poche scelte, categorie a schede grandi, «Suggerimenti» per i problemi.
- **Console e TV** (Xbox, PlayStation, Switch): caselle grandi con un'icona e una parola; si usano con le frecce e il tasto di conferma (la grammatica di §4, uguale al GBA).
- **Industriali e amatoriali** (pannelli di controllo, Raspberry Pi config): poche voci, testi brevi, valori con limiti dichiarati.

Cosa prendiamo: categorie con parole semplici, ricerca che porta alla voce (non solo alla pagina), un primo avvio di
poche scelte, suggerimenti per i problemi quando servono, e le stesse schermate su GBA, PC e telefono.

## Struttura proposta (10 categorie + Avanzate)

| # | Categoria | Cosa contiene | Viene da |
|---|---|---|---|
| 1 | **Aspetto** | Luce (automatica o fissa), accento, sfondo, testo 100-200%, densità, Atmosfere | Aspetto + Schermo e testo |
| 2 | **Tavoli e Orizzonte** | Nomi dei tavoli, Orizzonte (lato sulle schermate grandi), Indice e preferiti | Scrivanie virtuali + Dock |
| 3 | **Fogli e finestre** | Forma dei fogli, sigillo (cosa fa il ×), movimento e suoni | Finestre |
| 4 | **Tasti e comandi** | Mano (destra o sinistra), profilo dei tasti («PC classico», «HaikuOS», «console»), scorciatoie | Tastiera e scorciatoie |
| 5 | **Avvisi** | Carta quieta: Silenzio, appuntamenti (9, 16, 19), per ogni app la categoria | Nuova (oggi non esiste) |
| 6 | **Permessi** | Per app: fotocamera, microfono, file, rete; assistente spento di base | Privacy e permessi |
| 7 | **Persone e password** | Utenti, amministratore, password, chiave di recupero | Password e sicurezza |
| 8 | **Dischi e archivio** | Dischi, cifratura, quanto spazio usano i fogli e le versioni (diario, Kintsugi) | Nuova (in parte in Dischi) |
| 9 | **Rete** | Wi-Fi, schede di rete, stato | Nuova |
| 10 | **Sistema** | Lingua, data e ora, aggiornamenti, Informazioni (versione, hardware) | Aggiornamenti + Lingua |
| — | **Avanzate** | Configuratore completo (104 voci), tavoli per schermo, file di sistema | Configuratore |

Le voci di **Avanzate** non compaiono nel primo elenco: si raggiungono da Avanzate o dalla ricerca.

## Ricerca

- In alto, sempre visibile sulle schermate con tastiera (Super+Spazio o Cerca dall'Indice).
- Cerca porta **alla voce**, non alla pagina: scrivendo «wi-fi» si apre Rete con la voce evidenziata.
- Capisce i sinonimi di carta: «schermo» e «luce», «audio» e «suoni», «non disturbare» e «Silenzio».

## Primo avvio

Una pagina sola, con «Fatto» e «Salta»:
1. Lingua e ora
2. Luce (automatica o fissa)
3. Mano del mouse e profilo dei tasti
4. Atmosfera (una scelta fra tre)
5. Password e recupero (solo se c'è più di un utente)

Tutto il resto si cambia dopo, dalle categorie.

## Suggerimenti per i problemi

Quando qualcosa non va (Wi-Fi assente, batteria bassa, sensore acceso), un biglietto sotto la barra
con il rimedio e il pulsante «Risolvi» che apre la voce giusta. Non compare mai da solo più di una volta
per lo stesso problema.

## Domande per Ivan (decisioni di gusto)

1. **Come appaiono le categorie?** (1) Caselle grandi con icona e parola, come le console; su GBA diventano un elenco. (2) Elenco a sinistra con ricerca in alto, come KDE. (3) Pagine a scorrimento, come le console dello Xbox.
2. **Primo avvio?** (1) Cinque passi (sopra), con «Salta». (2) Nessuna pagina: tutto si sceglie dalle categorie. (3) Un solo foglio con quattro scelte.
3. **Suggerimenti per i problemi?** (1) Un biglietto con «Risolvi» quando serve. (2) Solo nella ricerca («perché non ho audio?»). (3) Nessun suggerimento automatico.

## Fasi di lavoro (ognuna una PR, con prova in QEMU)

1. Questa proposta e le scelte di Ivan.
2. Categorie e ricerca per voce, con i pannelli esistenti spostati nelle nuove categorie (nessun pannello nuovo).
3. Primo avvio e suggerimenti.
4. Pannelli nuovi: Avvisi, Rete, Dischi e archivio, Sistema.
5. Atmosfere e comodità (mano, profilo tasti), GBA compreso.

Non provato su hardware vero: tutto va provato in QEMU (x86) e sul profilo PSP per i tempi di disegno.

## Com'è oggi (28/12/2026)

La pagina «Avanzate» (l'elenco, non modificabile, delle risposte del configuratore) è stata tolta: restano in
`design/configurator/defaults.json`.

Apertura: Cerca e 11 caselle; dentro un pannello il fianco come KDE. Rispetto alla tabella sopra:

| Casella | Contiene |
|---|---|
| **Scelte rapide** | 4 Atmosfere (Carta, Tramonto, Mare, Notte) e 8 scelte: luce, accento, sfondo, testo, movimento, mano, forma, lingua |
| Aspetto | Luce, accento, angoli, materiale sfocato, sfondo, icone sulla scrivania |
| Tavoli | Quanti, dinamici, schermo intero su un tavolo proprio, angolo attivo |
| Orizzonte | Posizione, allineamento, dimensione, ingrandimento, nascondi, indicatore, rimbalzo, fogli ridotti, Cestino |
| Fogli | Pulsanti (lato e stile Sigillo, Simboli, Riquadri), titolo, movimento, affiancare, simboli |
| Tasti | Mano, velocità del puntatore, scorrimento naturale, scorciatoie |
| Schermo | Luminosità, forma e dimensione del testo |
| Suono | Volume, uscita e microfono da usare, o «Automatica» ([audio.md](audio.md) §2 quinquies; prova `x86/scripts/test-suono.sh`) |
| Avvisi | Silenzio (gli avvisi restano nell'elenco, senza biglietto) e quanti ce ne sono; `Req::Silence`, prova `x86/scripts/test-avvisi.sh` |
| Permessi | Cosa possono fare le app isolate |
| Persone | Password, accesso e blocco automatico (5, 10, 30 minuti o mai; solo con una password) |
| Sistema | Lingua, versione, aggiornamenti |
| Rete | Schede con indirizzo, router e DNS; Wi-Fi, VPN e rete per app (`desk/src/net.rs`, dato dal kernel; prova `x86/scripts/test-rete.sh`) |
| Dischi e archivio | File e spazio della casa, versioni sigillate, riga che apre l'app Dischi (prova `x86/scripts/test-dischi.sh`) |
| App predefinite | Le app scelte per un tipo di file con «Apri con ›» e «Usa sempre per i file .jpg» (righe `apri` dei tavoli, per persona); «Usa quella del sistema» toglie la scelta |

Primo avvio (la prima volta che si aprono le Impostazioni): cinque passi con la scelta vera (Lingua, Luce,
Mano, le quattro Atmosfere, Password che apre Persone), «Salta» e «Avanti» nell'intestazione; il segno «fatto»
sta in `/Library/Setup` (`desk/src/setup.rs`, prova `x86/scripts/test-impostazioni.sh`).

Funzioni di KDE: Cerca porta alla voce (riga a fuoco), «Evidenzia le modifiche», «Predefiniti» per
pannello, frecce su ogni riga. Le scelte diverse dai predefiniti vanno nei tavoli della persona
(`~/Library/Tables`, righe `scelta`; volume, luminosità e Silenzio nella riga `livelli`) e tornano al suo accesso.
Orizzonte mostra solo le voci che valgono per la posizione scelta. Dove le parole di una scelta non ci stanno resta un
pulsante che passa alla successiva. I suggerimenti con «Risolvi» stanno in cima all'apertura.

Sistema ha fuso orario (le città dell'Orologio, con la loro ora legale) e data e ora a passi; Tasti la ripetizione;
Avvisi un interruttore per ogni app che mette biglietti.
Rete ha anche l'indirizzo a mano per scheda (`IP/24 router DNS`, vuoto = automatico; `/Library/NetworkAddresses`,
vale per la scheda, anche se è Wi-Fi e cambia rete). Un DNS scritto a mano si usa in chiaro, al posto di quelli cifrati.

## Confronto con KDE e macOS (28/12/2026)

**C'è:** ricerca, aspetto e sfondo, barra e finestre, tavoli, tastiera e mouse (mano, velocità, scorrimento,
ripetizione), schermo (forma, luminosità, testo), suono, avvisi (Silenzio, fascia notturna, per app), permessi,
password e blocco, data, ora e fuso, lingua, aggiornamenti, rete (Wi-Fi, VPN, per app, indirizzo a mano),
Bluetooth, dischi, app predefinite.

**Manca** (serve prima il sistema sotto):
- Schermo: scelta della risoluzione, più schermi, colori notturni.
- Ora dal server (NTP); il fuso si sceglie fra le città dell'Orologio.
- Disposizione di tastiera diversa da italiana, scorciatoie modificabili, touchpad.
- Energia e sospensione, stampanti, accessibilità in un pannello suo.
- Indirizzo IPv6 a mano, proxy.
- Lato della barra e profilo dei tasti; GBA.

**Scelto di non fare:** «Avanzate» e il configuratore (ripetevano gli altri pannelli); le varianti «come
macOS/GNOME/KDE» (l'identità è nostra); il mosaico di moduli di KDE (18 pannelli bastano); tre campi separati
per l'indirizzo (una riga sola).
