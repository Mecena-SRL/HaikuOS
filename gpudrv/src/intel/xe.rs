//! La 12,5: un comando solo lancia un programma, e porta con sé ciò che prima stava in giro (la descrizione del
//! programma, le prime parole, i posti delle corsie, che ora conta la scheda).
//!
//! Comandi da Mesa (`src/intel/genxml/gen125.xml`, `src/intel/vulkan/genX_init_state.c`, `genX_cmd_compute.c`) e dal
//! driver di calcolo di Intel (`compute-runtime`), Copyright © Intel Corporation, licenza MIT.

use super::*;

impl Ink<'_> {
    /// Prepara chi calcola, a ogni invio: così non ci si deve fidare di ciò che il contesto ricorda.
    pub(super) fn begin(&mut self) -> Result<(), Error> {
        let (arc, m) = (self.model.card(), self.model.mocs()[0]);
        // Dimentica stato, costanti e tessiture; le Arc anche le istruzioni (Wa_16013000631, Wa_14014427904).
        let forget = STALL | 1 << 10 | 1 << 3 | 1 << 2 | (arc as u32) << 11;
        self.s.put(&[0x6904_9312])?;
        // Tutto al valore di partenza (le Arc prima vogliono finire, Wa_14015782607), e la cache L3 intera.
        self.pc(forget, 0, 0)?;
        self.s.put(&[0x6105_0000, if arc { 0x0387_0000 } else { 0x039f_0000 }, 0x1100_0001, 0xb134, 1 << 9])?;
        self.pc(STALL, 0, 0)?;
        self.bases(0)?;
        // Ciò che ricordava valeva per gli indirizzi di prima.
        self.pc(forget, 0, 0)?;
        // Le tabelle dei buffer stanno negli slot, in fondo allo spazio.
        self.s.put(&[0x7919_0002, m, 0, (4 * SLOTS * (ROWS + SLOT)).next_multiple_of(PAGE as usize) as u32])?;
        self.pc(STALL | 1 << 10 | 1 << 2, 0, 0)?;
        self.front(false)
    }

    /// Un comando per i gruppi interi, e uno per i fili che avanzano.
    pub(super) fn walk(&mut self, p: &Prog, args: &[u32], bufs: &[View], threads: u64) -> Result<(), Error> {
        let (k, teams, wide) = (&p.k, p.k.threads(), p.k.lanes / 16);
        let (row, table) = self.s.state(16)?;
        for (r, b) in row.iter_mut().zip(bufs) {
            *r = self.view(*b)?;
        }
        if k.consts > 1 {
            // Le parole dopo le prime otto, che porta il lancio.
            let (w, va) = self.s.state(8 * (k.consts as usize - 1))?;
            w.iter_mut().zip(args.iter().skip(8)).for_each(|(w, v)| *w = *v);
            row[eu::REST as usize] = self.view(View { va, len: 32 * (k.consts as u64 - 1), shown: false })?;
        }
        // Memoria di blocco di un gruppo, e di tutti quelli che stanno insieme in una sottofetta; più thread ha un
        // gruppo, meno gruppi si danno per volta.
        let slm = if k.slm == 0 { 0 } else { k.slm.ilog2() - 9 };
        let all = self.units.group / teams * k.slm;
        let all = 8 + [0, 16, 32, 64, 96].iter().position(|kb| all <= kb << 10).unwrap_or(5) as u32;
        let batch = (teams > 16) as u32 + (teams > 32) as u32;
        if k.alone {
            self.front(true)?;
        }
        let (full, rest) = ((threads / k.width as u64) as u32, (threads % k.width as u64) as u32);
        for (from, to, width) in [(0, full, k.width), (full, full + 1, rest)] {
            if from == to || width == 0 {
                continue;
            }
            let mut w = [0; 39];
            // I posti delle corsie, solo in fila, e otto parole; quali corsie ha l'ultimo thread di ogni gruppo.
            w[0] = 0x7208_0025;
            w[4] = wide << 30 | 1 << 29 | 1 << 26 | 1 << 25 | wide << 17;
            w[5] = !0 >> (31 - (width - 1) % k.lanes);
            w[6] = width - 1;
            w[7..11].copy_from_slice(&[to, 1, 1, from]);
            // Il programma, che decide lui dei numeri piccolissimi e non si ferma a metà.
            (w[18], w[20], w[22]) = (p.va as u32, 1 << 20 | 1 << 19, table as u32);
            w[23] = teams | slm << 16 | batch << 26 | (k.barrier as u32) << 28;
            (w[24], w[26]) = (all, self.model.mocs()[0] << 4);
            w[31..].iter_mut().zip(args).for_each(|(w, v)| *w = *v);
            self.s.put(&w)?;
        }
        if k.alone { self.front(false) } else { Ok(()) }
    }
}
