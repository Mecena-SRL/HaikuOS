# Grafica 3D: che cosa prendiamo dagli altri, e come la facciamo noi

Ivan vuole che il nostro motore grafico, da pronto, stia al posto di Vulkan, OpenGL e DirectX anche per le app Linux e Windows (22/12/2026). Qui
c'è lo studio di quei sistemi e di quelli delle console, e il progetto che ne viene. La lingua è in [gpu-api.md](gpu-api.md), il 2D in
[disegno.md](disegno.md), i driver in [gpu-driver.md](gpu-driver.md).

Solo fonti pubbliche. Per Sony e Nintendo valgono la documentazione aperta e la ricerca di chi studia le console: gli SDK sono riservati, e nel
repo non entra niente che ne venga.

## 1. Che cosa insegna ognuno

| Sistema | L'idea | Da noi |
|---|---|---|
| **Vulkan** 1.4, tappa 2026 | Niente di nascosto: memoria, code, attese e barriere le dice chi disegna. I punti nel tempo sono numeri che crescono | È il contratto dei driver (`hal.rs`: `Lines`, `Point`, `Barrier`). Fatto |
| **Metal** 4 | Le risorse non si «legano» una a una: si scrive il loro indirizzo in memoria, dentro una struttura qualunque | Un programma riceve poche memorie grandi, e il resto sono numeri. Così anche Vulkan, che dal 2026 mette i descrittori in memoria normale, e la proposta «No Graphics API» |
| **DirectX** 11 e 12 | La regola di quali pixel tocca un triangolo è scritta al millesimo: vertici arrotondati a un 256° di pixel, e sul bordo conta solo il lato in alto o a sinistra | La stessa regola, in numeri interi: gli stessi pixel su ogni scheda e sul processore |
| **OpenCL** 3.1 | Un programma di calcolo non sa niente di grafica, e ogni processore ne esegue la forma intermedia (SPIR-V) | Una lingua sola per calcolo e disegno; SPIR-V si traduce nella nostra |
| **OpenGL** | Facile da usare, ma il driver deve indovinare: a ogni disegno ricontrolla tutto lo stato | Non lo rifacciamo: Mesa lo scrive già sopra Vulkan (Zink, licenza MIT). La parte facile, per le nostre app, è `Painter` |
| **deko3d**, grafica aperta per Switch | Le liste di comandi si preparano una volta e si rilanciano; la memoria la divide l'app | `Lista`: ciò che non cambia non si rifà |
| **PSP, PS2, GameCube, DS** (analisi pubbliche) | Una lista di comandi in RAM che la scheda legge da sola. Poca memoria veloce vicino a chi dipinge, usata a strisce. Il DS non ha nemmeno un'immagine intera: 48 righe, e poi sullo schermo | Tessere da 64 pixel, che stanno nella cache. Per chi ha poca RAM si può dipingere a fasce |

**Video.** DirectX 12, Vulkan Video e VideoToolbox fanno tutti la stessa scelta: chi legge il file è il programma, la scheda riceve un fotogramma
alla volta con i suoi riferimenti, su una coda sua, e il risultato resta nella sua memoria nei colori del video (luce e tinta). In RGB si passa solo
disegnandolo. È la forma di `Work::VIDEO` nel contratto dei driver e di [video.md](video.md); mancano le unità video delle schede vere.

**Intelligenza artificiale dentro i programmi grafici.** DirectX (Shader Model 6.10, in prova dal 27/04/2026) e Vulkan aggiungono la matrice per
vettore con l'unità apposta delle schede. Da noi è un'operazione della lingua da aggiungere quando un driver la sa fare; prima non serve.

**Lavoro che la scheda si dà da sola** (work graphs, lanci indiretti): evita di chiedere al processore quanti fili servono. Da noi è
`Cmd::DispatchUpTo`: quanti blocchi lanciare lo ha scritto in memoria il giro prima. Una scheda che non lo sa fare li lancia tutti, e quelli di
troppo escono subito.

## 2. Triangoli senza unità fisse

Ogni scheda ha circuiti apposta per i triangoli, diversi per ogni famiglia: usarli vuol dire riscrivere quella parte del driver cinque volte. Noi i
triangoli li disegniamo con **programmi di calcolo nella nostra lingua**: funziona da subito su ogni scheda che ha un driver, e sul processore.

Quanto costa, secondo chi l'ha misurato: nel 2011 da 1,5 a 8 volte più lento dei circuiti (Laine e Karras, NVIDIA). Nel 2026 *CuRast* è fino a 12
volte **più veloce** di Vulkan coi modelli da centinaia di milioni di triangoli, e dieci volte più lento con quelli semplici. Dove i circuiti
convengono si useranno poi, una famiglia per volta, senza cambiare chi sta sopra.

Il motore è **`h3d/`**. Un tratto di disegni, fino a 65.536 triangoli per volta, si fa in cinque giri (`programmi.rs`):

1. **Vertici** (`vertici`). Un filo per angolo: trova il vertice (sciolti, striscia, ventaglio; indici da 1, 2 o 4 byte; istanze), esegue il
   programma dell'app, scrive posizione e valori da interpolare.
2. **Triangoli** (`triangoli`). Un filo per triangolo: butta quelli girati, fuori o troppo piccoli per toccare un centro di pixel; arrotonda i
   vertici a un 256° di pixel; prepara i lati e i piani; accende il suo bit nella maschera di ogni tessera da 64×64 che tocca, e la prima volta
   mette la tessera in fila. I bit sono già in ordine e la maschera ha una misura fissa: non si ordina niente e non si trabocca mai.
3. **Che cosa tocca ogni blocco** (`affina`), solo per le tessere in fila. Un filo per blocco da 8×8 pixel, 64 per tessera: insieme leggono ogni
   triangolo una volta sola, ne fanno l'elenco, segnano per ogni blocco chi lo tocca e chi lo copre tutto, e mettono in fila i blocchi toccati.
4. **Chi si vede** (`visibile`), solo sui blocchi in fila. Ogni pixel passa in ordine i triangoli del suo blocco, con la profondità, e si segna
   l'ultimo che passa. Dove un triangolo copre tutto il blocco i lati non si guardano.
5. **Colori** (`colori`), sugli stessi blocchi. Un lancio per ogni programma dell'app: ogni pixel si colora **una volta sola**, col triangolo che si
   vede. Quelli coperti non costano.

Chi mescola i colori (vetri, fumo, scritte), scarta pixel o decide la profondità ha bisogno dell'ordine: per loro i giri 4 e 5 sono uno solo
(`mescola`), e il pixel passa i triangoli in ordine colorandoli subito. Un tratto ha così più **passate**, ognuna coi suoi blocchi: i disegni opachi
insieme, e quelli ordinati di fila insieme finché il programma è lo stesso. Anche chi scarta può però chiedere che la profondità si decida prima di
colorare (`Fase::presto`), e un programma che scrive in memoria non gira mai per un pixel fuori dalla tela (`Fase::scrive`).

**Chi lo usa** scrive un `Fase` (che cosa fa di un vertice e di un pixel, nella lingua coi tipi) e ne fa un `Programma`; un `Registro` raccoglie i
disegni e li divide in tratti da sé; `Motore::manda` li dà a qualunque `hal::Gpu`. Un esempio intero sono i cubi di `tests/scene/mod.rs`;
`cargo run --release --example quadro -- quadro.ppm` li disegna in un file.

**Lati esatti.** I conti a 64 bit si fanno una volta per triangolo; poi ogni pixel fa due prodotti e due somme a 32 bit, senza errori. Vale fino a
16.384 pixel di lato e 8 milioni di pixel di rettangolo. I triangoli più grandi, o in parte alle spalle di chi guarda, si fanno coi float prima
della divisione per la distanza, senza tagliarli in pezzi. Due vicini hanno gli stessi conti sul lato in comune, che passa proprio per i vertici.
La pendenza della profondità si ricava da due prodotti e dal loro resto: anche con un vertice a migliaia di pixel dalla vista (un pavimento, un
muro) sbaglia meno di tre milionesimi; coi due prodotti soli erano 170.

**Profondità e stampo.** La profondità sta in 32 bit o, se l'app lo chiede, a gradini di 16 o 24 bit; un triangolo può spostarla (ombre) e fermarsi ai
limiti invece di sparire. Lo stampo (specchi, ombre, contorni) è un'immagine a parte, e cambia anche dove il triangolo non si vede. Un disegno può contare i
pixel che passano: chi disegna con la scheda chiede così che cosa è nascosto.

**Linee, punti e contorni.** Una linea larga e un punto sono due triangoli, un triangolo disegnato solo coi bordi sono sei: li prepara lo stesso
programma di tutti, in una versione sua (`sottile`). Una linea si taglia prima di dividere per la distanza, e chi sta appena fuori dalla vista si vede
lo stesso, se è così largo da arrivarci. Di un contorno, davanti o dietro e quanto spostarlo li decide il triangolo intero: se è tutto fuori dalla
vista, non si vede nemmeno il contorno.

**Come si vede una linea** lo dice `Linea`: dritta (un rettangolo), a gradini (un pixel per colonna o per riga, come le vuole OpenGL) o sfumata, con
l'alfa che scende ai lati e in punta. Può essere tratteggiata: `triangoli` misura ogni linea, `strada` somma le lunghezze lungo una striscia, e ogni
pixel sa quanta strada c'è prima di lui. Quanta parte del pixel copre una linea sfumata si calcola, non si campiona.

**Strisce che ripartono.** Dopo un indice con tutti i bit accesi una striscia ricomincia da capo. Prima dei vertici due giri (`riparte`, `riprese`)
lasciano quattro parole ogni 64 indici: quali la fanno ricominciare, da dove parte quella aperta e quante figure ci sono prima. Così ogni vertice sa
da solo di che striscia è, da che parte gira e il numero della sua figura. Dove si ricomincia non c'è nessuna figura, e il programma dell'app non parte.

**Vertici salvati.** Un disegno può lasciare in memoria ciò che il suo programma ha contato per ogni vertice: così un'app fa muovere polvere e stoffe
alla scheda, e poi le disegna. Un filo solo (`figure`) guarda quante figure stanno ancora nelle memorie date dall'app e porta avanti il conto; poi ogni
vertice sa da sé dove va il suo. Una figura che non ci sta tutta non si salva, e la posizione è quella detta dal programma, prima della vista.

**Programmi di geometria.** L'app può mettere un programma suo fra i vertici e i triangoli: riceve una figura intera, coi suoi vicini se li vuole, e ne
crea altre (fili d'erba, contorni, le sei facce di un cubo di riflessi). `geometria` prende il posto di `vertici`, con un filo per figura che entra. Ogni
filo ha il posto per tutto ciò che può creare; i posti vuoti stanno alle spalle di chi guarda, e `triangoli` li butta senza sapere niente. Se i
vertici si salvano, `figure` conta quante figure ha dato ogni filo e `copia` le porta nelle memorie, senza buchi e in ordine. Il programma può tenere fino
a quattro **file** di vertici: si salvano e si contano tutte, se ne disegna una.

**Strati e riquadri.** Una figura può dire su quale strato della tela va e in quale di 16 riquadri: glielo dice un suo valore, quello del vertice che dà
il tono (`Fase::sceglie`). La passata si ripete per ogni strato, e ognuno butta subito le figure degli altri. Chi disegna su una tela semplice non paga niente.

**Bordi lisci.** Un pixel può avere 2, 4 o 8 campioni, negli stessi posti su ogni scheda. Ognuno ha la sua immagine, una dopo l'altra: i conti di un
campione restano una somma, a vettori. Ogni campione prova da sé profondità e stampo, coi lati esatti anche fuori dal centro. Il colore si calcola
**una volta per triangolo** e va ai campioni che copre; una volta per campione solo se il programma lo chiede. Se i campioni di un pixel vedono tutti lo
stesso triangolo, `visibile` scrive un nome solo. Anche la trasparenza può dire quanti campioni coprire (foglie, reti): la soglia cambia fra quattro
pixel vicini, e le sfumature sono quattro volte tante. La media, alla fine, dà l'immagine da mostrare.

**Ogni immagine ha la sua misura.** La tela dice fin dove si disegna; colori, profondità e stampo possono essere più grandi, ognuno per conto suo, e
ciò che avanza resta com'era. Al posto della mescolanza un'uscita può fare un'operazione fra i bit di prima e quelli nuovi (`Miscela::Bit`). Per la
prima uscita un programma può dare anche un secondo colore (`Tinta::secondo`), che dice quanto conta ogni canale del primo: vetri colorati, caratteri nitidi.

**Chi non usa una cosa non la paga.** `Modo` dice prima di scrivere il programma se ci sono stampo, profondità a gradini, conti, linee, punti o più campioni: chi
disegna triangoli normali fa girare un programma dove non se ne parla.

**Derivate.** Per scegliere quanto rimpicciolire un'immagine serve sapere di quanto cambia fra un pixel e il vicino. Le schede colorano quattro pixel
insieme, anche quelli fuori dal triangolo. Da noi `Pixel::accanto` dà il punto dei due vicini, e si calcolano lì solo i valori che servono: niente
pixel sprecati e nessuna istruzione nuova da chiedere alle schede. I vicini seguono i rami di questo pixel: dove prenderebbero un'altra strada le schede
vedono un salto e sfocano l'orlo, noi no.

**Immagini** (`immagini.rs`). Stanno in blocchi di 8×8 pixel, sia quelle da leggere sia quelle su cui si disegna. Un lettore solo, con le nostre
formule, sa fare ciò che chiede Vulkan: righe, piane, a tre dimensioni, cubi e file; pixel più vicino o sfumato, anche fra due misure; ogni modo di
uscire dal bordo; confronti (ombre), quattro pixel in un colpo; 66 formati. Un'immagine piana vista di sbieco (filtro anisotropo) si legge in più punti,
fino a 16, lungo il lato lungo di ciò che il pixel copre, e il lato corto sceglie il livello: è la formula di Vulkan. Venti parole descrivono un'immagine e otto dicono come leggerla: ciò che
si sa già quando si scrive il programma non costa niente (`parola.rs`), il resto lo decide leggendo quelle parole. La curva di sRGB la segue una
retta più un polinomio: sbaglia di un ventesimo di gradino a 8 bit quando si legge e di un decimo quando si scrive (quanto concede Direct3D), e i 256
valori vanno e tornano identici. Le unità apposta delle schede si useranno dove
il driver le offre.

**Quanto costa oggi**, a 1920×1080 su **un solo core** da 2,1 GHz con AVX2, senza scheda (`cargo run --release --example misura`):

| Scena | Vertici e triangoli | Chi si vede | Colori | Totale |
|---|---|---|---|---|
| Un cubo a tutto schermo, con immagine | meno di 0,1 ms | 4 ms | 16 ms | 20 ms |
| 1.000 cubi | 1 ms | 30 ms | 20 ms | 51 ms |
| 8.000 cubi, 96.000 triangoli | 9 ms | 88 ms | 23 ms | 120 ms |

**Come si prova.** Un disegnatore scritto a parte, coi numeri a 64 bit, rifà scene a caso con ogni prova di profondità, stampo, mescolanza, figura e modo
di dare i vertici, e confronta ogni pixel, ogni campione e ogni conto; `GIRI=3000` ne fa migliaia, `SEME=7` altri. Pavimenti che passano dietro a chi guarda e piani a quadretti contano quante volte si
tocca ogni pixel: ne sbaglia uno ogni dieci milioni, dove un triangolo visto di taglio diventa più sottile di un 256°. Le letture delle immagini si
rifanno a parte allo stesso modo: 900.000 a caso (`tests/immagini.rs`). Una scena con cubi, immagini e vetri dà gli stessi pixel su ogni scheda finta (`scena` in `gpudrv/tests/banco`) e sulla scheda virtuale di QEMU. **Mai su una scheda vera.**

**Che cosa manca:** immagini compresse; vertici in comune calcolati una volta sola.

## 3. Al posto di Vulkan, OpenGL e DirectX

Il perno è uno solo: **Vulkan scritto da noi**. Sopra ci stanno già OpenGL (Zink), OpenCL (rusticl) e DirectX 8-11 (DXVK, licenza zlib).

```
app Linux ─ libvulkan ─┐                              ┌─ processore (compilatore della lingua)
OpenGL ─ Zink ─────────┤─ il nostro Vulkan ─ lingua ──┤
app Windows ─ DXVK ────┘   (SPIR-V → la nostra)       └─ hal::Gpu: Intel, AMD, NVIDIA, Adreno, virtio
```

- **Dentro l'app** gira una libreria (`libvulkan_haiku.so`, che il caricatore di Khronos trova da un file in `usr/share/vulkan/icd.d`; per Windows
  `vulkan-1.dll`). Traduce i programmi e scrive i comandi.
- **Al sistema** arrivano solo programmi nella nostra lingua e comandi del contratto. Si ricontrollano lì (`Code::check`, `Cmd::check`): un'app non
  può leggere la memoria di un'altra, perché nella lingua non si può nemmeno scrivere.
- **Senza scheda**, o finché il dispositivo manca, la stessa libreria fa tutto sul processore.
- **Memoria.** Quella di un'app sta in poche memorie grandi, fino a 4 GB l'una. Un descrittore è un posto e una lunghezza, e ogni accesso si controlla.
- **DirectX 12**: vkd3d è LGPL, si può scaricare ma non copiare qui; oppure lo si scrive.

### I programmi delle app

SPIR-V è la forma in cui arrivano tutti i programmi grafici (anche quelli di DirectX, passati da DXVK). Lo traduce **`hvk/`**:

1. `modulo.rs` lo legge e controlla che stia in piedi. Ogni nome vale una cosa sola; ciò che non torna è un errore, mai un arresto.
2. `rami.rs` fa dei blocchi un albero di rami e cicli, la sola forma che la nostra lingua conosce. Chi va altrove (esce da un ciclo, torna
   dalla funzione) fa un salto: una cornice attorno al pezzo, e una bandiera se le cornici da attraversare sono più d'una.
3. `traduci.rs` percorre l'albero due volte. La prima volta guarda: che variabili cambia ogni ramo, che valori servono fuori da dove nascono,
   che cosa bisogna contare anche per i due pixel accanto (le derivate). La seconda scrive. Le variabili di SPIR-V non diventano mai memoria:
   di ognuna si segue il registro in cui sta adesso, e se ne fa una `Var` solo dove si incontrano due strade che la lasciano diversa. Così
   un programma com'esce dal compilatore, pieno di copie, costa quanto uno già ottimizzato. La nostra lingua apre al massimo 16 rami uno dentro
   l'altro: più in fondo si fanno tutte e due le strade, e vale ciò che scrive quella giusta.
4. `traduci/conti.rs` ha le istruzioni, `matematica.rs` la libreria di GLSL, `programma.rs` ciò che entra ed esce, `calcolo.rs` i programmi di
   calcolo.

**Memoria.** Quella dell'app è un buffer solo. Una tavola, scritta dal processore a ogni disegno, dice dove comincia ogni gruppo di descrittori;
un descrittore dice da che byte comincia una memoria e quanti sono. Ciò che il programma non può cambiare si legge da una vista a parte, e
l'ottimizzatore ne fa una lettura sola. Se l'app la vuole robusta, chi va oltre la fine legge zero o scrive in un pozzo.

**Prove.** `hvk/prove/gara.py` scrive programmi a caso (rami, cicli, `switch` che cadono nel caso dopo, funzioni, strutture, matrici, memoria del
gruppo, atomiche, indici fuori posto), li fa girare sul Vulkan di Mesa e sul nostro, e confronta le parole una per una: 5.000 programmi, nessuna
differenza. Le funzioni si misurano contro il valore vero: arcoseno, arcocoseno e arcotangente sono da 250 a 2.000 volte più precise di quelle di Mesa. In
`hvk/tests` restano 14 programmi con le risposte di Mesa, tutte le funzioni, e i programmi guastati a caso.

**Immagini** (`traduci/figure.rs`). Ogni istruzione che legge o scrive un pixel diventa una domanda al lettore del motore 3D. Un descrittore porta alle
parole che descrivono l'immagine e a quelle del lettore: il formato, se il programma non lo dice, si scopre mentre gira.

**Vertici, geometria e pixel** (`disegno.rs`). I programmi di un disegno diventano insieme un `Fase` del motore 3D: solo i valori che i pixel
leggono passano da uno all'altro. In quello di geometria `EmitVertex` mette da parte i valori che le uscite hanno in quel momento, in qualunque ciclo o ramo. Dopo la tavola dei descrittori ci sono le memorie dei vertici, tre parole l'una (dove, quanti byte, il passo).
I piani di taglio dell'app (`ClipDistance`) si guardano pixel per pixel, senza spezzare triangoli.

**Mancano:** tassellazione; numeri da 8, 16 e 64 bit; indirizzi veri (`bufferDeviceAddress`). Un array si tiene nei registri: leggerlo con un indice che si sa solo
mentre gira costa quanto è lungo, e con migliaia di numeri è lentissimo.

### La libreria

**`hvk/icd/`** è `libvulkan_haiku.so`: ciò che un'app Linux trova quando cerca Vulkan. Calcola, maneggia immagini, disegna e mostra:
**il cubo di prova di Khronos (`vkcube`) gira così com'è**, e viene uguale a quello di Mesa.

- `lib.rs` risponde al caricatore di Khronos. `vk.rs` ha tipi e funzioni di Vulkan: lo scrive `vk.py` dal registro pubblico, solo quelli che gli
  altri file nominano. Per aggiungere una funzione la si scrive col suo nome e si rilancia `vk.py`: nella tavola ci va da sola. Il registro è quello di
  Vulkan 1.4.363 (`vk.xml` di `libvulkan-dev` di Debian e Ubuntu nuovi, preso dal pacchetto senza installarlo: `vk.py FILE`).
- `istanza.rs`: che cosa la scheda dice di sapere (solo ciò che è vero) e il dispositivo. `memoria.rs`: tutta la memoria di un'app è un tratto solo,
  riservato e non occupato finché non lo si tocca; la prima pagina resta vuota, e lì porta un descrittore mai scritto.
- `legami.rs`: i descrittori stanno in quella memoria, quattro parole l'uno, come li legge il traduttore. `programmi.rs`: da SPIR-V a un programma pronto.
- `immagini.rs`: immagini, viste, lettori, e che cosa si può fare di ogni formato. `copie.rs`: copie, pulizie e ingrandimenti, con pochi programmi
  nostri che nascono la prima volta che servono. Mettere un'immagine in un'altra «disposizione» non costa niente: in memoria sta sempre allo stesso modo.
- `passate.rs`: le passate, dove si disegna, e la media dei campioni alla fine di ogni parte. Ciò che l'app disegna fra due attese diventa un
  `Registro` solo del motore 3D.
- `davanti.rs`: che cosa leggono i disegni. Una copia o un'attesa fra due passate chiuderebbe il `Registro`; se la copia non tocca la tela e non
  scrive niente che quei disegni leggono, le si fa fare **prima** di loro, e la passata dopo, se è sulla stessa tela e nessuno la legge, li continua. I
  descrittori si guardano solo quando qualcuno chiede di passare. Di chi scrive in memoria non si sa: con lui si chiude come prima.
  `disegni.rs`: le pipeline coi vertici e i pixel, ciò che si sceglie coi comandi, e i disegni, anche coi numeri letti dalla memoria. Quasi tutto ciò
  che una pipeline dice si può cambiare coi comandi (`VK_EXT_extended_dynamic_state` 1, 2 e 3). Ciò che entra nei programmi (che linea, che mescolanza,
  quanti campioni) è una `Veste`: di ognuna i programmi si fanno la prima volta che un disegno la vuole, e restano alla pipeline.
- `comandi.rs`: registrare un comando costa una riga in un elenco; la tavola di ciò che è legato si riscrive solo se è cambiato qualcosa.
  `coda.rs`: un filo esegue gli elenchi in ordine, e intanto l'app prosegue. Recinti, semafori ed eventi sono numeri e una campana sola. Ciò che si
  disegna a condizione (`Passo::Se`) guarda la parola dell'app quando tocca a lui, non quando lo si registra.
- `schermo.rs`: la finestra. Il filo della coda copia ogni fotogramma, da blocchi a righe, in una memoria che il sistema delle finestre legge: X11
  (in comune, se sta sullo stesso computer) o Wayland (`wl_shm`). Appena copiata, l'immagine è di nuovo dell'app. Le librerie delle finestre si
  cercano mentre si gira: chi calcola soltanto non le ha. A ritmo di schermo: Wayland dice quando, con X11 sono 60 al secondo. Con X11 nessuno aspetta
  la risposta dello schermo: quella di un fotogramma si legge al successivo.
- **Versioni.** Il traduttore non sa che formato avrà un'immagine, e un lettore che va bene per tutti costa. Al momento del disegno si sa: `Versioni`
  (`programmi.rs`) tiene lo stesso programma rifatto per le immagini e i lettori veri, fino a 32 volte; oltre, si usa quello che va bene per tutti.
- `lavoro.rs`: il processore come una scheda qualsiasi (`hal::Gpu`), coi programmi compilati e divisi fra tutti i core. I lanci di fila che non si
  aspettano si dividono insieme, e chi non ha lavoro resta sveglio 60 µs prima di dormire: dividere un lavoro minuscolo costa 2 µs. Una scheda vera
  prenderà il suo posto.

Si prova con `hvk/prove/vkapi.sh` (ogni famiglia di funzioni, risposte uguali a quelle di Mesa), `ICD=manifesto.json hvk/prove/gara.py` (i programmi a
caso, passando dalla libreria), `hvk/prove/immagini.py` (immagini a caso: caricate, copiate, pulite, ingrandite, lette e scritte) e
`hvk/prove/disegni.py` (disegni a caso: programmi, vertici, figure, linee, mescolanze, profondità, stampo, tagli, conti, disegni letti dalla memoria,
immagini di misure diverse, stati detti dalla pipeline o coi comandi; `LISCI=1`: tutti con 4 campioni) e `hvk/prove/salvate.py` (vertici salvati e
disegni a condizione, a caso: 5.000 scene uguali, parola per parola) e `hvk/prove/geometria.py` (programmi di geometria a caso, con strati, riquadri,
file e conti: 6.000 scene uguali) e `hvk/prove/ordine.py` (passate, copie, calcoli, attese e domande una dietro l'altra, a caso: ogni disegno deve
vedere la memoria com'era quando toccava a lui; 5.000 scene uguali parola per parola). `vulkan.py` è Vulkan da Python, fatto al volo dal registro: per una prova nuova bastano poche righe.

`hvk/prove/cubo.sh` ferma `vkcube` allo stesso fotogramma con le due librerie e confronta le fotografie: ne cambiano al massimo 10 pixel su 250.000.

I disegni non si confrontano bit per bit: dove un colore cambia in fretta conta dove cade il centro del pixel, e un pixel sul bordo può andare di
qua o di là. Di 2.000 disegni, 68 milioni di pixel, ne sono diversi 231. Sui bordi, contro i conti esatti, sbaglia più
Mesa di noi. Le altre differenze trovate sono sue, e il generatore le salta dicendo perché: linee alle spalle di chi guarda, contorni senza area,
il resto dei tratteggi lungo una striscia, i riquadri della scena di prima, la profondità delle linee con più campioni. Con 4 campioni sono uguali anche le soglie della trasparenza. Mesa ne sa solo 1 e 4: 2 e 8 li controlla il disegnatore di `h3d/tests`.

**Quanto va**, fotogrammi al secondo di vkmark a 800×600, quattro core da 2,1 GHz senza scheda, le tre misure una dopo l'altra (`cubo` di vkcube a 1080
righe: 432 contro 428). La macchina del cloud cambia passo da un'ora all'altra: contano i rapporti su una riga, non i numeri fra righe.

| Scena | Due giri fa | Il giro prima | Adesso | Mesa (lavapipe) |
|---|---|---|---|---|
| vertex | 534 | 593 | 699 | 628 |
| texture, anisotropy=16 | 457, 427 | 755, 716 | 881, 858 | 677, 464 |
| shading: gouraud, phong | 288, 265 | 377, 317 | 401, 347 | 385, 311 |
| effect2d: edge, blur | 158, 118 | 226, 157 | 325, 245 | 276, 200 |
| desktop | 202 | 258 | 349 | 342 |
| cube, clear | 865, 1486 | 1643, 2485 | 1899, 2428 | 1669, 2237 |

Il filtro anisotropo è arrivato dopo: con `anisotropy=16` adesso sono 582 contro 493 di Mesa, le altre scene non cambiano.

Che cosa ha contato: gli indirizzi dei pixel di un'immagine senza scelte (la posizione resta sempre positiva e dentro limiti che l'ottimizzatore vede),
le curve di sRGB con un polinomio che parte piatto invece di due rami, otto letture sparse con un'istruzione sola, e i prodotti per zero tolti: un
programma che pesa zero un'immagine non la legge più.

Che cosa vogliono gli altri: DXVK 3 chiede Vulkan 1.4 con una decina di estensioni, DXVK 1.10 si ferma a 1.1. DaVinci Resolve 20 per Linux vuole
OpenCL 1.2 (o CUDA) e dichiara come minimo una scheda dedicata con 4 GB.

### OpenGL

Lo fa **Zink**, di Mesa, coi pacchetti di Ubuntu: traduce OpenGL in Vulkan, e sotto trova noi. Oggi dà **OpenGL 3.3 e OpenGL ES 3.1**. Per provarlo:
`VK_DRIVER_FILES=manifesto.json MESA_LOADER_DRIVER_OVERRIDE=zink LIBGL_ALWAYS_SOFTWARE=1 es2gears_x11` (la terza perché siamo un processore: se no Zink
ci scarta). Va lanciato con `MESA_SHADER_CACHE_DISABLE=true`: con la memoria dei programmi piena una prova fa cadere Mesa stessa. Si misura con
**piglit**, le prove di Mesa, stesso Zink sopra di noi e sopra lavapipe (che ha già OpenGL 4.5). Quante ne passano:

| Prove | Noi | Lavapipe |
|---|---|---|
| OpenGL 1.0 e 1.1 | 274 | 257 |
| tutte le altre (`quick_gl`, 7.515) | 6.305 | 6.187 |
| programmi, GLSL 1.10 e 1.20 (3.144) | 3.139 | 3.139 |
| programmi più nuovi, senza tassellazione e numeri a 64 bit (`quick_shader`, 10.665) | 4.858 | 10.103 |

Dei programmi più nuovi 5.800 si saltano, perché vogliono OpenGL 4; degli altri ne restano quattro: una caduta di Mesa coi numeri a 64 bit, un
programma enorme che non finisce in tempo, i numeri vicinissimi a zero, che noi teniamo e la prova vuole spariti, e una derivata fra due vicini che
prendono rami diversi. A OpenGL 4.0 manca la tassellazione.

**Giochi veri**, quelli dei pacchetti di Ubuntu, a 1280×720 su quattro core da 2,1 GHz senza scheda. `hvk/prove/partite.sh` registra una partita e la rifà
identica su di noi e su Mesa: le foto sono uguali, a parte qualche pixel ai bordi. Fotogrammi al secondo:

| Gioco | Con | Noi | Mesa |
|---|---|---|---|
| Warzone 2100 | Vulkan | 15 | 1 (il suo filtro anisotropo è esatto e lentissimo) |
| SuperTuxKart | OpenGL 3.3 | 56 | 45 |
| SuperTuxKart, tutti gli effetti | OpenGL 3.3 | 17 | 17 |
| Neverball | OpenGL 1 | 44 | 62 |
| Minetest | OpenGL 2 | 7 | 12 |
| OpenArena | OpenGL 1 | 9 | 19 |

Dove Mesa vince ci sono tanti disegni piccoli e tanti triangoli piccoli: è il prossimo lavoro.

**Se un'app non va:** `HVK_DIRE=1` racconta che cosa le manca (2: anche le funzioni che cerca; 3: ogni disegno), `HVK_SALVA=cartella` tiene ogni suo
programma SPIR-V.

Oggi il 3D delle app Linux lo fa Mesa sul processore (llvmpipe, lavapipe): lento ma completo. È anche il nostro confronto, immagine per immagine.

## 4. Passi

1. Il disegno 3D nella nostra lingua, provato sul processore e sulle schede finte. **Fatto** (`h3d/`), a parte ciò che manca qui sopra.
2. Il traduttore da SPIR-V, confrontato con lavapipe. **Fatto** (`hvk/`): calcoli, immagini, vertici e pixel.
3. Vulkan 1.0 per le app Linux: **fatto** (`hvk/icd/`), ogni funzione risponde. Sopra, OpenGL 3.3 con Zink: **fatto**, coi primi giochi. Poi OpenGL 4.
4. Il dispositivo nel sistema, e la stessa strada sulle schede vere.
5. Vulkan 1.1 e poi 1.3-1.4: DXVK, giochi Windows.

Questi passi e quelli dopo (raggi, fisica, fotorealismo, emulatori, editor) stanno insieme in [lanterna.md](lanterna.md).

## Fonti

- Triangoli con programmi di calcolo: [Laine e Karras 2011](https://research.nvidia.com/publication/2011-08_high-performance-software-rasterization-gpus), [CuRast 2026](https://arxiv.org/abs/2604.21749).
- Regole dei pixel: [specifica di Direct3D 11.3](https://microsoft.github.io/DirectX-Specs/d3d/archive/D3D11_3_FunctionalSpec.htm).
- Vulkan: [tappa 2026 e descrittori in memoria](https://www.khronos.org/news/permalink/vulkan-introduces-roadmap-2026-and-new-descriptor-heap-extension), [come si presenta un driver](https://vulkan.lunarg.com/doc/view/latest/mac/LoaderDriverInterface.html), [Vulkan Video](https://www.khronos.org/blog/an-introduction-to-vulkan-video).
- Metal: [Metal 4](https://developer.apple.com/documentation/metal/understanding-the-metal-4-core-api.md), [risorse senza legami](https://developer.apple.com/wwdc22/10101), [video senza copie](https://developer.apple.com/videos/play/wwdc2020/10090/).
- DirectX: [video](https://learn.microsoft.com/en-us/windows/win32/medfound/direct3d-12-video-overview), [algebra nei programmi](https://devblogs.microsoft.com/directx/d3d12-linalg-preview/), [work graphs](https://microsoft.github.io/DirectX-Specs/d3d/WorkGraphs.html), [SPIR-V anche per DirectX](https://devblogs.microsoft.com/directx/directx-adopting-spir-v/).
- [No Graphics API](https://www.sebastianaaltonen.com/blog/no-graphics-api); OpenCL: [3.1](https://www.khronos.org/news/permalink/opencl-3.1-is-here).
- Console: [deko3d](https://www.github.com/devkitPro/deko3d/blob/master/Primer.md); analisi di Rodrigo Copetti su [GameCube](https://www.copetti.org/writings/consoles/gamecube/), [PlayStation 2](https://www.copetti.org/writings/consoles/playstation-2) e [Nintendo DS](https://www.copetti.org/writings/consoles/nintendo-ds/); [la scheda della PSP](https://www.ppsspp.org/docs/psp-hardware/gpu/ge-overview).
- Compatibilità: [DXVK](https://github.com/doitsujin/dxvk/wiki/Driver-support), [Zink](https://docs.mesa3d.org/drivers/zink.html), [Resolve 20 per Linux](https://www.blackmagicdesign.com/support/content/readme/872e312fc365492dbb9af19c469e6102).
