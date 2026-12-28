# Brevetti dei formati che scriviamo

Il codice di `prisma` è nostro (MIT/Apache). I brevetti sono un'altra cosa: coprono il formato, chiunque abbia scritto il codice.
Questo è un promemoria con le fonti (lette il 28/12/2026), **non un parere legale**.

| Formato | Chi licenzia | Cosa dice la pagina del programma |
|---|---|---|
| H.264 (leggere e scrivere) | [Via LA, AVC](https://www.via-la.com/licensing-programs/avc-h-264/) | Per codificatori e decodificatori dentro un sistema operativo: le prime 100.000 copie l'anno a 0 $, poi 0,20 $ e 0,10 $ a copia. Serve comunque il contratto. Alcuni brevetti durano [almeno fino al 2030](https://en.wikipedia.org/wiki/Advanced_Video_Coding). |
| AAC (leggere e scrivere) | [Via LA, AAC](https://www.via-la.com/licensing-programs/aac/) | Serve a chi distribuisce un prodotto finito che codifica o decodifica: quota iniziale di 15.000 $ (1.000 $ per aziende sotto i 15 addetti e 1 milione di ricavi), poi da 0,98 $ a copia. Nessuna soglia gratuita. I file prodotti non pagano nulla. |
| DNxHR, EXR, WAV, MOV | — | Non risultano programmi a pagamento (non è una ricerca brevettuale). |
| ProRes | Apple | Si legge soltanto; per scriverlo serve il permesso di Apple ([moviola.md §6](moviola.md)). |

**Cosa vuol dire per noi.** La distribuzione è **già in corso**: il repository è pubblico e le
[release](https://github.com/Mecena-SRL/HaikuOS/releases) offrono `haikuos.iso` a chiunque (controllato il 28/12/2026). Le app
della ISO usano i lettori di prisma, H.264 e AAC compresi. Dal 28/12/2026 la ISO usa anche il codificatore AAC, per la
musica alle cuffie Bluetooth; quello H.264 non lo chiama nessuna app (solo l'esempio `esporta`), ma il suo codice è pubblico. Va deciso se tenerci AAC e H.264 (con le licenze), toglierli dalla copia distribuita, o
proporre come formati di casa quelli liberi (AV1 e Opus, che oggi leggiamo ma non scriviamo). **Deciso da Ivan il 28/12/2026:** restano così nelle anteprime, si decide prima di una versione stabile.

Nota: un commento in `prisma/src/audio/aac.rs` dice che i brevetti americani di AAC-LC sono scaduti. Il programma di Via LA continua a
chiedere la licenza anche per AAC-LC: non darlo per acquisito.
