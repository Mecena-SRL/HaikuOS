# Lanterna, il motore grafico

> Ordine di Ivan (26/12/2026): il motore è nostro; ogni programma Linux, Windows, Mac e HaikuOS deve poterlo usare con tutto ciò che trova nel
> motore del suo sistema; raggi, PhysX, 2D, 3D, fotorealismo, occlusioni, video; anche gli emulatori; poi ci si appoggia l'editor di giochi.
> Il nome l'ha scelto Ivan il 27/12/2026.

Qui c'è che cos'è, dove vive e dove va. Com'è fatto oggi: la lingua in [gpu-api.md](gpu-api.md), il 2D in [disegno.md](disegno.md), il 3D e Vulkan
in [grafica-3d.md](grafica-3d.md), i filmati in [video.md](video.md), le schede in [gpu-driver.md](gpu-driver.md).

## 1. Dove vive

**Non è un'app e non sta nel microkernel.** È una parte del sistema che ogni programma usa da dentro la propria sandbox.

| Strato | Che cosa contiene | Dove gira |
|---|---|---|
| Porte | Vulkan, OpenGL, DirectX, Metal, OpenCL, video: ciò che i programmi degli altri si aspettano di trovare | nella sandbox del programma |
| **Lanterna** | la lingua e i suoi compilatori (`hgpu`), 2D (`hdraw`), 3D (`h3d`), filmati (`hvideo`, `prisma`); poi raggi, fisica, luce | nella sandbox del programma; la scrivania ne ha una sua |
| Monolite | permessi, quote, chi passa prima, un lavoro diviso fra più schede (`fusion`) | nel nucleo |
| Microkernel della GPU | registri, code e memoria della scheda, schermo, **circuiti che codificano e decodificano i video** (`gpudrv`) | microkernel hardware, isolato |

- **Nel nucleo entra solo ciò che tocca la scheda.** Se il motore stesse lì, ogni errore di un gioco fermerebbe il computer, e ogni disegno
  costerebbe un passaggio in più. Dividono così anche gli altri: in Windows il driver che traduce i programmi è una libreria caricata dall'app, e nel
  nucleo restano memoria e turni della scheda; sui Mac programmi e comandi si preparano nell'app, il nucleo tiene pagine e code.
- **I file che vengono da fuori si aprono in una sandbox**: filmati, immagini, programmi grafici. Android ha spezzato apposta il suo servizio dei
  filmati, perché un video fatto male non arrivasse al resto. Per i video quindi Lanterna legge il file e la scheda riceve un fotogramma alla volta
  coi suoi riferimenti; dove il circuito manca, lo stesso fotogramma si fa sul processore.
- **Ciò che arriva al nucleo si ricontrolla**: programmi nella nostra lingua (`Code::check`) e comandi del contratto (`Cmd::check`).
- **Nessuna copia per strada**: finestra, fotogramma e immagine dell'app sono la stessa memoria, mostrata alla scheda (`Gpu::import`).

**Oggi** la scrivania, col suo 2D e le sue immagini, gira ancora dentro il nucleo x86. Va portata fuori come si è fatto con le app: è il passo 9.

## 2. Le porte

Un motore solo sotto, e per ogni sistema la porta che i suoi programmi già cercano. Dove una porta aperta esiste già si usa quella, sopra il nostro Vulkan.

| Chi | Cerca | Da noi |
|---|---|---|
| Linux | Vulkan | **nostro** (`hvk/`): c'è la 1.0, e della 1.1-1.3 ciò che chiede Zink |
| | OpenGL, OpenCL | Zink e rusticl di Mesa (MIT) sopra il nostro Vulkan: OpenGL 3.3 gira, coi primi giochi |
| | VA-API, Vulkan Video | nostre, sopra `prisma` e i circuiti della scheda |
| Windows | DirectX 8-11 | DXVK (zlib). La 3.0 (giugno 2026) vuole Vulkan 1.4 e preferisce i descrittori in memoria (`VK_EXT_descriptor_heap`) |
| | DirectX 12 | vkd3d-proton 3.1 (LGPL: si scarica, non si copia qui); coi raggi, fino a DXR 1.2 |
| | PhysX sulla scheda (CUDA) | §5 |
| Mac | Metal, VideoToolbox | nostre, da scrivere: i programmi arrivano già compilati, in una forma vicina a quella di LLVM |
| Emulatori | Vulkan, con richieste insolite | §8 |
| HaikuOS, Haiku Studio | niente di tutto ciò | la lingua coi tipi e `h3d`, senza passare da nessuna porta |

### Ogni epoca

Ordine di Ivan (28/12/2026): programmi e giochi dal DOS a oggi, Mac PowerPC compresi, con «totale compatibilità e ottimizzazione». Il motore resta uno: le
grafiche vecchie si traducono nella stessa lingua. Le loro funzioni le offrono i thread di ogni sistema; qui c'è che cosa trovano sotto.

| Epoca | Con che cosa disegnano | Da noi |
|---|---|---|
| DOS | VGA e VESA: byte scritti nella memoria della scheda, con una tavolozza che cambia anche a metà schermo | La macchina DOS (`apps/dos`) tiene memoria e registri. A Lanterna dà byte, tavolozza e una riga di stato per ogni riga dello schermo; un programma solo ne fa l'immagine, coi pixel non quadrati di allora. *Da fare* |
| Windows 3.1 e dopo | GDI: penne, pennelli, e 256 modi di combinare i bit | C'è, nel layer Windows (`apps/huser`), con le forme del motore 2D: vale anche per i programmi a 16 bit |
| Windows 95-XP | DirectDraw: superfici, tavolozze, copie con un colore trasparente | Immagini di Lanterna e le copie di `hvk/icd/src/copie.rs`, con tavolozza e colore trasparente. *Da fare* |
| | Direct3D 3-7 | D7VK, che da settembre 2026 è finito e sta sopra DXVK 3.1: vuole ciò che vuole DXVK 3, cioè il passo 3 |
| | Direct3D 8 e 9 | DXVK: passo 3 |
| 3dfx | Glide | GXVK, nato a ottobre 2026 dallo stesso DXVK: giovane, e niente giochi DOS. Per quelli la macchina DOS passa le chiamate alla stessa porta |
| Mac classico e PowerPC | QuickDraw: regioni, e modi di combinare i bit | `hdraw`: una regione è un ritaglio a righe. *Da fare* |
| | OpenGL 1 e 2 | Zink sopra il nostro Vulkan: c'è |

La licenza di D7VK e GXVK va letta prima di prenderli (DXVK è zlib). Per Direct3D 1 e 2 non c'è ancora chi li faccia: pochissimi giochi, si guarda alla fine.

## 3. Che cosa manca, e chi lo chiede

Tutto nasce come programma nella nostra lingua: così c'è su ogni scheda che ha un driver, e sul processore. I circuiti apposta si usano dopo, dove il
driver li offre, senza cambiare chi sta sopra. Il disegno di Vulkan 1.0 c'è tutto: stampo, linee, punti, contorni, conteggi, strisce che ripartono,
bordi lisci.

| Cosa | Chi la chiede | Come |
|---|---|---|
| Indirizzi veri, descrittori indicizzati o in memoria | Vulkan 1.2-1.4, DXVK 3, Blender 5 | I nostri descrittori sono già numeri in memoria: `VK_EXT_descriptor_heap` è la nostra forma |
| Numeri da 8, 16 e 64 bit | DXVK 3, Unreal (Nanite) | Prima nel traduttore, con due registri da 32; poi un'operazione della lingua, da concordare coi driver |
| Triangoli fatti da altri programmi: tassellazione, mesh (la geometria c'è) | OpenGL 4, DirectX 11-12 | Un giro di calcolo in più che scrive vertici in memoria, prima di `triangoli` |
| Disegni che la scheda si dà da sola | DirectX 12, Unreal | Un lancio col numero di blocchi letto da memoria c'è (`Cmd::DispatchUpTo`), ed è già quello delle passate |
| Immagini compresse BC, ETC2, ASTC | giochi, telefoni, emulatori | Si sciolgono leggendo, o tutte insieme al caricamento quando conviene |
| Gruppi piccoli di fili (subgroup) | emulatori, DirectX 12 | Prima larghi 1, che Vulkan ammette; poi larghi quanto i vettori del processore o della scheda |

## 4. Raggi

- **Albero.** I triangoli si ordinano lungo una curva e si uniscono coi vicini: H-PLOC (AMD, 2024) fa così un albero buono in un giro solo, circa
  1 ms per milione di triangoli su una Radeon 7900 XT. È un programma di calcolo: sta nella nostra lingua. Nodi da quattro figli, con le scatole
  arrotondate a 8 bit per leggere meno memoria; due piani (modelli e copie), come vuole Vulkan. Misura da battere: da 19 a 57 byte per triangolo,
  secondo la marca.
- **Raggi.** Una funzione della lingua coi tipi, come il lettore delle immagini: `incontra(raggio, albero)`. Sotto, un ciclo con una pila corta.
  Le schede con circuiti ricevono un'operazione apposta: AMD incrocia una scatola o un triangolo alla volta, NVIDIA e Intel percorrono tutto l'albero.
- **Vulkan e DXR.** Prima le domande dentro un programma qualunque (`VK_KHR_ray_query`), poi i programmi di raggi (`VK_KHR_ray_tracing_pipeline`): tutti
  in uno, con un bivio per ogni programma dell'app; poi le maschere per le foglie (`VK_KHR_opacity_micromap`, maggio 2026), che servono a DXR 1.2.
- **Quanto aspettarsi.** Senza scheda si vede ma non si gioca: Quake II RTX col Vulkan di Mesa sul processore fa un fotogramma al secondo.
- **Lo stesso albero serve ad altro**: urti della fisica, che cosa è nascosto, dove rimbalza il suono.

## 5. Fisica

- **PhysX è aperto**: dal 2025 anche la parte per la scheda, oltre 500 programmi CUDA, con licenza BSD a tre clausole. Si può studiare e riusare con
  l'attribuzione.
- **Giochi che ce l'hanno dentro.** Quasi tutti lo fanno girare sul processore: nel layer Windows parte da sé. Quelli vecchi che lo vogliono sulla
  scheda cercano CUDA a 32 bit: serve una porta da PTX, la lingua intermedia di NVIDIA, alla nostra. ZLUDA 6 (giugno 2026) fa così girare Mafia II sulle
  Radeon.
- **La nostra**, per le app e l'editor: urti trovati con l'albero dei raggi, e un risolutore che va bene in parallelo. Il più adatto oggi è AVBD
  (Università dello Utah, SIGGRAPH 2025): corpi rigidi, giunti e tessuti con lo stesso metodo. Fluidi, sabbia e corpi molli a particelle, dopo.

## 6. Fotorealismo

Sopra `h3d`, come scena pronta per l'editor e le app. In quest'ordine, ognuno utile da solo:

1. **Materiali e luci giuste**: metallo e ruvidezza, luci con le misure vere, colori larghi e toni da pellicola.
2. **Ombre e contatti**: ombre a tessere, buio negli angoli (GTAO).
3. **Luce che rimbalza**: punti sparsi che ricordano la luce per chi non ha raggi; coi raggi, campioni riusati fra pixel vicini e fra fotogrammi (ReSTIR).
4. **Ripulire e ingrandire**: togliere il rumore dei pochi raggi e disegnare più piccolo del vero. FSR fino alla 3 è MIT; i filtri di NVIDIA (NRD) hanno
   una licenza loro, quindi si studiano le pubblicazioni e si scrive il nostro. DLSS resta chiuso: solo col driver di NVIDIA in sandbox.
5. **Immagine di riferimento**: tutti i rimbalzi, senza fretta. Serve per i fotogrammi finali e per misurare quanto sbagliano gli altri.

Chi si interessa al metodo di una pubblicazione guarda prima se è coperto da brevetti: per ReSTIR la domanda è aperta e NVIDIA non ha risposto.

## 7. Occlusioni e scene enormi

`h3d` colora già ogni pixel una volta sola, col triangolo che si vede: ciò che è coperto non costa colori, ma costa ancora vertici e triangoli.

1. **Oggetti nascosti**: si disegna ciò che si vedeva un fotogramma fa, si riduce la profondità a scatole, e si provano solo gli altri. Due giri, nessun
   errore quando la scena cambia.
2. **Pezzi piccoli**: modelli divisi in gruppi da circa cento triangoli, buttati interi se girati, fuori o coperti.
3. **Dettaglio che scorre**: gli stessi gruppi in misure sempre più grosse, scelte pezzo per pezzo secondo quanto sono grandi sullo schermo. È l'idea di
   Nanite; meshoptimizer (MIT) prepara i gruppi.
4. **Triangoli più piccoli di un pixel**: qui i programmi di calcolo battono i circuiti (CuRast, §2 di [grafica-3d.md](grafica-3d.md)).

## 8. Emulatori

Una console vecchia ha regole sue per mescolare i colori e per la profondità, e le schede di oggi non le sanno: Xenia (Xbox 360) si scrive da sé ogni
formato e per farlo ha bisogno che ogni pixel si legga e si scriva **nell'ordine dei triangoli**. Sulle schede questa via è lenta, e non c'è dappertutto.

Da noi è la strada normale: in `mescola` un pixel passa i triangoli in ordine e tiene il colore in un registro. Quindi si possono dare a tutti, e su
ogni scheda, `VK_EXT_rasterization_order_attachment_access` e `VK_EXT_fragment_shader_interlock`. È il primo punto in cui possiamo dare più degli altri.

Servono anche: programmi pronti in fretta, perché un emulatore ne scopre di nuovi mentre si gioca (una versione che va bene per tutti subito, quella su
misura appena è pronta: `Versioni` lo fa già a metà); triangoli larghi per punti e linee; fotogrammi mostrati senza attese. Chi disegna tutto con
programmi di calcolo (parallel-gs per la PlayStation 2) vuole gruppi piccoli di fili (§3).

Emulatori sì, BIOS, chiavi e SDK riservati no: nel repo non entra niente di Sony o Nintendo che non sia pubblico.

## 9. Filmati

- **Formati.** AV1, H.264, H.265, VP8, VP9 ci sono (`prisma`, `hvideo`), sul processore. AV2 è uscito il 9 giugno 2026, senza diritti da pagare: è il
  prossimo. Per Moviola servono anche quelli da montaggio.
- **Circuiti delle schede.** Uno alla volta, dietro `Work::VIDEO` nel contratto dei driver: prima decodificare, poi codificare.
- **Porte.** Vulkan Video legge H.264, H.265, AV1 e VP9 e scrive i primi tre: basta una porta sola, e VA-API si scrive sopra la stessa.
- **Dal file allo schermo senza passare in RGB**: il fotogramma resta luce e tinta fino alla composizione, sulla scheda.

## 10. L'editor

Haiku Studio userà Lanterna senza porte in mezzo. Il confine:

| Lanterna | Haiku Studio |
|---|---|
| Scena: oggetti, materiali, luci, ossa, particelle, terreno | Come si costruisce: viste, alberi, nodi, linea del tempo |
| Fisica, raggi, immagine di riferimento, filmati | Modellare, scolpire, animare, dipingere |
| Tre qualità dalla stessa scena: telefono, computer, fotogramma finale | Gioco 2D a mappe come RPG Maker, 3D, film |
| Lo stesso risultato su ogni scheda, e quanto costa ogni oggetto | Pubblicare per HaikuOS, Linux, Windows e telefoni |

Blender (GPL) e Unreal si studiano dall'uso e dalle pubblicazioni, senza copiarne il codice; Godot è MIT.

## 11. Passi

Ogni passo ha una prova che dice quando è finito. Le velocità si misurano sempre accanto a un altro motore.

| | Passo | Finito quando |
|---|---|---|
| 1 | Vulkan 1.0 intero e svelto sul processore | nessuna funzione risponde «manca»; vkmark almeno pari a Mesa |
| 2 | OpenGL con Zink | giochi OpenGL del layer Linux sopra di noi; prove di piglit |
| 3 | Vulkan 1.3 e 1.4 | DXVK 3 parte: un gioco DirectX 11 |
| 4 | Ordine dei pixel per gli emulatori | un emulatore disegna uguale a Mesa per quella via |
| 5 | Raggi: albero, domande, programmi | Quake II RTX, fotogramma uguale a Mesa |
| 6 | DirectX 12 | un gioco con vkd3d-proton |
| 7 | Scena: materiali, luci, ombre, oggetti nascosti, fisica | un livello vero in Haiku Studio |
| 8 | Metal per i programmi del Mac | un'app Metal del layer Mac |
| 9 | Fuori dal nucleo: la scrivania in una sandbox sua | la scrivania riparte da sola dopo un errore del motore |

Sulle schede vere ogni passo arriva quando il loro driver è pronto (thread dei driver). **Finora tutto è provato solo nel cloud, senza una scheda.**

## Fonti

- Dove vive: [driver di Windows](https://learn.microsoft.com/en-us/windows-hardware/drivers/display/windows-vista-and-later-display-driver-model-architecture), [scheda dei Mac](https://asahilinux.org/docs/hw/soc/agx/), [filmati di Android](https://source.android.com/docs/core/media/framework-hardening).
- Porte: [DXVK 3](https://phoronix.com/news/DXVK-3.0-Release), [vkd3d-proton 3.1](https://phoronix.com/news/VKD3D-Proton-3.1), [Blender](https://developer.blender.org/docs/features/gpu/vulkan/device_management/), [tappa Vulkan 2026](https://phoronix.com/news/vulkan-roadmap-2026).
- Ogni epoca: [D7VK](https://www.phoronix.com/news/D7VK-2.3-Released), [GXVK](https://phoronix.com/news/GXVK-3Dfx-Glide-Vulkan).
- Raggi: [H-PLOC](https://gpuopen.com/download/publications/HPLOC.pdf), [misure degli alberi](https://zeux.io/2025/03/31/measuring-acceleration-structures/), [maschere](https://www.igorslab.de/en/vulkan-1-4-351-opacity-micromaps-ray-tracing/), [Quake II sul processore](https://www.tomshardware.com/video-games/pc-gaming/rtx-can-run-without-a-gpu-if-you-like-slideshows-quake-ii-rtx-demoed-at-1-fps-with-cpu-based-ray-tracing).
- Fisica: [PhysX aperto](https://www.cgchannel.com/2025/04/nvidia-open-sources-physxs-gpu-simulation-code), [ZLUDA 6](https://phoronix.com/news/ZLUDA-6-Released), [AVBD](https://graphics.cs.utah.edu/research/projects/avbd/).
- Fotorealismo: [FSR](https://gpuopen.com/manuals/fidelityfx_sdk/), [licenza di NVIDIA](https://developer.download.nvidia.com/gameworks/NVIDIA-RTX-SDKs-License-23Jan2023.pdf), [ReSTIR e brevetti](https://forums.developer.nvidia.com/t/is-the-restir-gi-method-patented/313089); scene enormi: [meshoptimizer](https://zeux.io/2025/09/30/billions-of-triangles-in-minutes/).
- Emulatori: [Xenia](https://xenia.jp/updates/2021/04/27/leaving-no-pixel-behind-new-render-target-cache-3x3-resolution-scaling.html), [PlayStation 2 a programmi di calcolo](https://themaister.net/blog/2024/07/03/playstation-2-gs-emulation-the-final-frontier-of-vulkan-compute-emulation).
- Filmati: [AV2](https://aomedia.org/press%20releases/Alliance-for-Open-Media-Releases-AV2-Codec/), [Vulkan Video](https://blogs.igalia.com/vjaquez/vulkan-video-status/).
