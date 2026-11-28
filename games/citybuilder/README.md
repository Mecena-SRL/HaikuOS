# Città-impero: regole

Gioco a turni, vince chi arriva per primo a 50 cittadini. Scelte di design (valori decisi, da rivedere con i test):

- **Mappa**: 24×12, generata dal seme (splitmix64). Erba, foresta, montagna, acqua.
- **Equità**: giocatore e IA hanno le stesse regole, incluso un solo edificio per turno (`BuildError::TurnLimit`).
- **Crescita**: +1 cittadino a turno, +1 ogni tre fattorie (massimo +3), solo con cibo ≥ 2 e casa libera.
- **Pareggio**: se entrambi arrivano a 50 nello stesso turno, la partita è patta (`Status::Draw`).
- **Tetto di turni**: 80. Allo scadere vince chi ha più cittadini, parità = patta.
- **Traguardi** (una volta per impero): 10 cittadini +10 legno; 25 +5 pietra; 40 +5 oro.
- **Edifici**: casa su erba (10 legno); fattoria su erba (5 legno); legnaia su foresta (5 legno); cava su montagna (8 legno); mercato (15 legno, 5 pietra, +3 oro/turno); biblioteca (10 legno, 10 pietra, 5 oro, +2 conoscenza/turno).
- **Ricerca**: `r` sblocca l'irrigazione con 20 conoscenza (+2 cibo per fattoria).
- **Cantiere**: un edificio completa dopo due fine turno (il secondo turno è tutto del cantiere; compare come `_`).
- **Costi crescenti**: ogni due edifici dello stesso tipo, il successivo costa un legno in più.
- **Demolizione** (`x`): rimuove l'edificio sul cursore e rimborsa metà del legno base. Conta come azione del turno.
- **Eventi**: ogni 10 turni, uguali per entrambi: raccolto abbondante (+12 cibo), siccità (-8 cibo), epidemia (-1 cittadino), festa (+4 oro), tempesta (-1/3 del legno posseduto).
- **Rimonta**: chi è indietro di 5 cittadini riceve +2 cibo a turno. Vale per entrambi.
- **Quartiere di mercato**: se una casa è entro due caselle da un mercato, la crescita di quel turno è +1.
- **Vene di pietra**: il seme sceglie due coppie di montagne speculari (rispetto al centro della mappa). Una cava su vena dà +1 pietra.
- **Bilancio del cibo**: la riga `cibo` mostra il saldo per turno e le scorte (es. `+4 a turno` o `-2, scorte per 3`).
- **Zoom** (solo screenshot): quattro livelli, dalla città alla singola fattoria: 1 città con le zone (griglia 2x2 e conteggi tu/IA), 2 quartieri (edifici con i marcatori), 3 strade ed edifici (persone, fumo, cantieri), 4 colture e animali (grano e pecore).
- **Messaggi**: `ricerca non disponibile` dice quanta conoscenza serve; `terreno sbagliato` dice quale terreno serve.
- **Personalità IA** (dal seme): agricola (fattorie per prime), mercante (mercato e biblioteca per primi), costruttore (case, legnaie, cave per prime). Cambia solo l'ordine.

## Screenshot
- `--shot-zoom <file.ppm> <livello 1-4> <x> <y> [W H]`: vista ingrandita sulla tessera (x, y), partita avanzata.
- `--shot`, `--shot-avanzato`, `--shot-title`, `--shot-pause`: fotogrammi di base.

## Comandi
`w a s d` muovono il cursore (la tessera evidenziata); `b <edificio>` avvia un cantiere sul cursore;
`x` demolisce; `t` fine turno; `r` ricerca; `p` pausa; `q` esci. Con `b <edificio> <x> <y>` si può costruire altrove.
`m` scambia 5 oro in 6 cibo, senza consumare l'azione del turno. Avvio con `--difficolta facile|normale|difficile`.
