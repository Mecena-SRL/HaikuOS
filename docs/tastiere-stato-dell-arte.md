# Tastiere virtuali: studio comparativo

> Stato: studio di base. Le ricerche online hanno restituito soprattutto titoli e link, non dati misurati: quasi tutto è **da verificare** sulle fonti ufficiali prima di farne specifiche.
> Fonti trovate (da leggere): [Minuum, review Digital Trends](https://www.digitaltrends.com/mobile/minuum-android-keyboard-review/), [Minuum, New Atlas](https://newatlas.com/minuum-qwerty-keyboard/26732), [Minuum, Core77](https://core77.com/posts/24599/Potential-UI-Gamechanger-Minuum-Linear-Keyboard), [Gboard, Android Authority](https://www.androidauthority.com/gboard-features-3533885/), [QuickType iOS 8, MacRumors](https://www.macrumors.com/2014/06/02/quicktype-ios-8-typing-suggestions), [QuickPath iOS 13, Six Colors](https://sixcolors.com/post/2019/09/13-features-of-ios-13-quickpath-keyboard/), [Touch keyboard Windows, Microsoft](https://support.microsoft.com/en-us/windows/touch-keyboard-overview-004f3d67-855b-27f0-6f7c-d5145f691181), [Maliit su KDE, linuxlinks](https://www.linuxlinks.com/maliit-virtual-keyboard/), [Celia Keyboard, Huawei](https://consumer.huawei.com/ph/support/content/en-us15921295/).

## 1. Confronto

| Tastiera | Previsione | Scrittura a scorrimento | Modalità compatta | Layout | Punto di forza | Da copiare | Da evitare |
|---|---|---|---|---|---|---|---|
| Android (AOSP) | Base | Limitata | No | Standard | Semplice, leggera | Struttura a righe | Previsione debole |
| Google Gboard | Forte | Sì | No (solo numeri) | Molti, lingue | Ricerca integrata, pressione per simboli | Pressione prolungata per simboli | Dati inviati al servizio |
| Swype | Media | Sì (origine del genere) | No | Standard | Idea del gesto | Gesto sulle lettere | Ormai poco aggiornata |
| Minuum | Forte (riempie i vuoti) | No | **Sì**: una striscia sottile sotto | Compresso | Spazio per lo schermo | Idea di tastiera a una riga | Lettere piccole, curva di apprendimento |
| Apple iOS (QuickType, QuickPath) | Forte | Sì (QuickPath) | No | Standard | Previsione in riga sopra i tasti, trackpad con barra spazio | Barra di suggerimenti, cursore con spazio | Scelte chiuse |
| SwiftKey (Microsoft) | Molto forte | Sì (Flow) | No | Molti | Apprendimento personale | Apprendimento locale | Dipendenza da account |
| Windows touch keyboard | Media | Sì (Windows 11) | Sì: divisa e flottante | ISO completo | Scrittura a mano, emoji | Tastiera divisa per i pollici | Lenta da caricare |
| Huawei Celia | Forte (AI) | Sì | Sì | Standard | Assistente integrato | Scorciatoie intelligenti | Funzioni legate all'azienda |
| Xiaomi (HyperOS) | Media-forte | Sì | Sì | Standard | Temi e personalizzazione | Layout personalizzabile | Dati inviati ai servizi |
| GNOME (on-screen keyboard) | Bassa | No | No | Standard | Integrata nel desktop | Integrazione con la shell | Poche funzioni |
| KDE Plasma (Maliit / Plasma Keyboard) | Bassa-media | No | No | Standard | Più lingue, Wayland | Architettura a plugin | Stabilità su Wayland (da verificare) |
| SteamOS (Steam Deck) | Bassa | No | No | Con gamepad | Navigazione con controller | Tastiera con stick e tasti | Poco per testo lungo |
| Symbian (Nokia) | Media | No | No | Tastiera fisica e touch | Scrittura a mano | Riconoscimento della scrittura | Obsoleta (da verificare) |

## 2. Cosa tenere

1. **Previsione in riga sopra i tasti** (iOS): il suggerimento non copre la tastiera.
2. **Scrittura a scorrimento** (Gboard, QuickPath, Swype): gesto sulle lettere, da aggiungere al motore.
3. **Modalità compatta** (Minuum): tastiera a una striscia per dare spazio allo schermo. Da fare come forma separata.
4. **Pressione prolungata** per accenti e simboli (Gboard).
5. **Tastiera divisa e flottante** per tablet (Windows, iPadOS): da verificare.
6. **Apprendimento locale**, senza invio dati (SwiftKey è più forte ma invia dati: scelta da fare).

## 3. Tasti al posto giusto (ergonomia)

- Tasti frequenti al centro e vicino alle dita (regola generale, da verificare su misure).
- Tasto spazio largo e sotto il pollice.
- Invio e cancella vicino al bordo destro, lontani dal centro per evitare errori.
- Bersagli di almeno 44 pt / 48 dp (da verificare).
- Layout italiano ISO come base, con à è é ì ò ù sulla riga dedicata.

## 4. Stato del nostro motore (`desk/src/keyboard.rs`)

- Presenti: tre forme, layout a dati, maiuscole, blocco, simboli, accenti.
- Mancanti: previsione, scrittura a scorrimento, modalità compatta (Minuum), pressione prolungata, tastiera divisa per tablet.

## 5. Prossimi passi (proposta)

1. Modalità compatta: forma `Form::Strip` a una riga, con previsione (prossima PR).
2. Scrittura a scorrimento: traccia del dito sulle lettere e scelta della parola più probabile.
3. Previsione in riga sopra i tasti.
4. Misure su hardware reale: tempo di digitazione, errori (da fare).

**Decisione da prendere:** la previsione si fa solo sul dispositivo, senza invio dati? Consiglio: sì (coerente con sicurezza e semplicità del progetto).
