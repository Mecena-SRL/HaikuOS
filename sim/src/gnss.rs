//! Posizione da satellite: frasi NMEA 0183 (RMC, GGA) di qualsiasi ricevitore e la risposta
//! `+CGPSINFO` del SIM7600. Solo interi: gradi in 1e-7, quota in cm, velocità in cm/s.

/// Un punto fisso. `sats` e `quota_cm` solo se la frase li porta (GGA, CGPSINFO).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Fix {
    pub lat_e7: i32,
    pub lon_e7: i32,
    pub quota_cm: Option<i32>,
    pub velocita_cms: Option<u32>,
    /// Rotta in decimi di grado.
    pub rotta_d: Option<u16>,
    /// Ora UTC hhmmss e data ddmmyy, come cifre.
    pub ora: Option<u32>,
    pub data: Option<u32>,
    pub sats: Option<u8>,
}

/// Numero decimale `"123.45"` come intero scalato di `10^cifre` (troncato).
fn decimale(s: &[u8], cifre: u32) -> Option<i64> {
    if s.is_empty() {
        return None;
    }
    let (neg, s) = match s.split_first() {
        Some((b'-', r)) => (true, r),
        _ => (false, s),
    };
    let mut v: i64 = 0;
    let mut dec: Option<u32> = None;
    for &c in s {
        match c {
            b'.' if dec.is_none() => dec = Some(0),
            b'0'..=b'9' => {
                if dec.is_some_and(|d| d >= cifre) {
                    continue;
                }
                v = v.checked_mul(10)?.checked_add((c - b'0') as i64)?;
                dec = dec.map(|d| d + 1);
            }
            _ => return None,
        }
    }
    let d = dec.unwrap_or(0);
    v = v.checked_mul(10i64.pow(cifre - d))?;
    Some(if neg { -v } else { v })
}

/// `ddmm.mmmm` (o `dddmm.mmmm`) e emisfero -> gradi * 1e7.
fn coordinata(v: &[u8], emi: &[u8]) -> Option<i32> {
    let t = decimale(v, 6)?; // minuti * 1e6, con i gradi * 100 davanti
    let gradi = t / 100_000_000;
    let minuti = t % 100_000_000; // minuti * 1e6
    if minuti >= 60_000_000 {
        return None;
    }
    let e7 = gradi * 10_000_000 + minuti / 6;
    let e7 = match emi {
        b"N" | b"E" => e7,
        b"S" | b"W" => -e7,
        _ => return None,
    };
    i32::try_from(e7).ok().filter(|x| x.unsigned_abs() <= 1_800_000_000)
}

fn intero(s: &[u8]) -> Option<u32> {
    decimale(s, 0).and_then(|v| u32::try_from(v).ok())
}

/// Nodi -> cm/s (1 nodo = 1852 m/h = 51,444 cm/s).
fn nodi(s: &[u8]) -> Option<u32> {
    decimale(s, 3).and_then(|n| u32::try_from(n * 51_444 / 1_000_000).ok())
}

fn campi<'a>(s: &'a [u8], out: &mut [&'a [u8]; 20]) -> usize {
    let mut n = 0;
    for c in s.split(|&b| b == b',') {
        if n == out.len() {
            break;
        }
        out[n] = c;
        n += 1;
    }
    n
}

fn hex(c: u8) -> Option<u8> {
    (c as char).to_digit(16).map(|d| d as u8)
}

/// Frase NMEA con checksum valido: `$GPRMC,...*hh`. Accetta qualsiasi costellazione (GP, GN, GL...).
pub fn nmea(riga: &[u8]) -> Option<Fix> {
    let riga = riga.strip_prefix(b"$")?;
    let stella = riga.iter().rposition(|&b| b == b'*')?;
    let (corpo, ck) = (&riga[..stella], &riga[stella + 1..]);
    let [h, l] = ck.get(..2)?.try_into().ok()?;
    if corpo.iter().fold(0u8, |a, b| a ^ b) != hex(h)? << 4 | hex(l)? {
        return None;
    }
    let mut f = [&b""[..]; 20];
    let n = campi(corpo, &mut f);
    let tipo = f[0].get(2..)?;
    let ora = |s: &[u8]| decimale(s, 0).and_then(|v| u32::try_from(v).ok());
    match tipo {
        b"RMC" if n >= 10 && f[2] == b"A" => Some(Fix {
            lat_e7: coordinata(f[3], f[4])?,
            lon_e7: coordinata(f[5], f[6])?,
            velocita_cms: nodi(f[7]),
            rotta_d: decimale(f[8], 1).and_then(|v| u16::try_from(v).ok()),
            ora: ora(f[1]),
            data: intero(f[9]),
            ..Fix::default()
        }),
        b"GGA" if n >= 10 && intero(f[6]).is_some_and(|q| q > 0) => Some(Fix {
            lat_e7: coordinata(f[2], f[3])?,
            lon_e7: coordinata(f[4], f[5])?,
            sats: intero(f[7]).and_then(|s| u8::try_from(s).ok()),
            quota_cm: decimale(f[9], 2).and_then(|v| i32::try_from(v).ok()),
            ora: ora(f[1]),
            ..Fix::default()
        }),
        _ => None,
    }
}

/// `+CGPSINFO: lat,N,lon,E,ddmmyy,hhmmss.s,quota,nodi,rotta` del SIM7600; campi vuoti = nessun fix.
pub fn cgpsinfo(r: &[u8]) -> Option<Fix> {
    let mut f = [&b""[..]; 20];
    if campi(r, &mut f) < 9 {
        return None;
    }
    Some(Fix {
        lat_e7: coordinata(f[0], f[1])?,
        lon_e7: coordinata(f[2], f[3])?,
        data: intero(f[4]),
        ora: decimale(f[5], 0).and_then(|v| u32::try_from(v).ok()),
        quota_cm: decimale(f[6], 2).and_then(|v| i32::try_from(v).ok()),
        velocita_cms: nodi(f[7]),
        rotta_d: decimale(f[8], 1).and_then(|v| u16::try_from(v).ok()),
        sats: None,
    })
}
