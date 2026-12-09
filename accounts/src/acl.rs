//! Permessi sui file: proprietario, gruppo, tutti (bit rwx come `chmod`). L'amministratore
//! NON legge i file degli altri per diritto: può cambiare permessi e proprietario, e così
//! recuperarli, ma resta traccia di ogni passo.
use crate::users::{Accounts, Gid, Uid};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Perm(pub u8);

impl Perm {
    pub const X: Perm = Perm(1);
    pub const W: Perm = Perm(2);
    pub const R: Perm = Perm(4);
    pub const NONE: Perm = Perm(0);
    pub const RW: Perm = Perm(6);
    pub const fn has(self, p: Perm) -> bool {
        self.0 & p.0 == p.0
    }
}

/// `mode` come in `Stat`/`chmod` di Kintsugi (0o755...). Vero se `uid` può fare `want`.
pub fn allowed(acc: &Accounts, uid: Uid, owner: Uid, group: Gid, mode: u16, want: Perm) -> bool {
    let Some(u) = acc.user(uid) else { return false };
    if u.disabled {
        return false;
    }
    let shift = if uid == owner { 6 } else if u.in_group(group) { 3 } else { 0 };
    let bits = ((mode >> shift) & 7) as u8;
    bits & want.0 == want.0
}

/// Cambiare permessi o proprietario: il proprietario o un amministratore.
pub fn can_chmod(acc: &Accounts, uid: Uid, owner: Uid) -> bool {
    acc.user(uid).is_some_and(|u| !u.disabled && (u.uid == owner || u.admin))
}

#[cfg(test)]
mod tests {
    use super::*;
    use haiku_setup::password::SALT_LEN;

    #[test]
    fn proprietario_gruppo_altri() {
        let mut a = Accounts::new();
        let s = [1; SALT_LEN];
        let mamma = a.add_user_with("mamma", "x", &s, true, 10).unwrap();
        let papa = a.add_user_with("papa", "x", &s, false, 10).unwrap();
        let g = a.add_group("coppia").unwrap();
        let figlio = a.add_user_with("figlio", "x", &s, false, 10).unwrap();
        a.join(papa, g).unwrap();
        // File di mamma, gruppo coppia: rw per lei, r per il gruppo, niente per gli altri.
        let m = 0o640;
        assert!(allowed(&a, mamma, mamma, g, m, Perm::RW));
        assert!(allowed(&a, papa, mamma, g, m, Perm::R));
        assert!(!allowed(&a, papa, mamma, g, m, Perm::W));
        assert!(!allowed(&a, figlio, mamma, g, m, Perm::R));
        assert!(!allowed(&a, 9999, mamma, g, 0o777, Perm::R), "utente sconosciuto");
    }

    #[test]
    fn admin_non_legge_per_diritto_ma_puo_cambiare() {
        let mut a = Accounts::new();
        let s = [1; SALT_LEN];
        let adm = a.add_user_with("capo", "x", &s, true, 10).unwrap();
        let u = a.add_user_with("lei", "x", &s, false, 10).unwrap();
        assert!(!allowed(&a, adm, u, 77, 0o600, Perm::R));
        assert!(can_chmod(&a, adm, u));
        assert!(!can_chmod(&a, u, adm));
        a.set_disabled(u, true).unwrap();
        assert!(!allowed(&a, u, u, 77, 0o600, Perm::R));
    }
}
