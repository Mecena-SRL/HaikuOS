//! Dai byte al testo: le codifiche che il web usa ancora (standard Encoding). I siti nuovi sono in UTF-8, quelli
//! vecchi hanno un byte per lettera e una tabella per lingua.
use alloc::string::String;
use alloc::vec::Vec;

/// Codifiche a un byte: le lettere da 0x80 in su. Lo spazio vuol dire «il carattere con lo stesso numero».
#[rustfmt::skip]
static ONE: &[(&str, &str)] = &[
    ("windows-1252", "€ ‚ƒ„…†‡ˆ‰Š‹Œ Ž  ‘’“”•–—˜™š›œ žŸ ¡¢£¤¥¦§¨©ª«¬ ®¯°±²³´µ¶·¸¹º»¼½¾¿ÀÁÂÃÄÅÆÇÈÉÊËÌÍÎÏÐÑÒÓÔÕÖ×ØÙÚÛÜÝÞßàáâãäåæçèéêëìíîïðñòóôõö÷øùúûüýþÿ"),
    ("windows-1250", "€ ‚ „…†‡ ‰Š‹ŚŤŽŹ ‘’“”•–— ™š›śťžź ˇ˘Ł¤Ą¦§¨©Ş«¬ ®Ż°±˛ł´µ¶·¸ąş»Ľ˝ľżŔÁÂĂÄĹĆÇČÉĘËĚÍÎĎĐŃŇÓÔŐÖ×ŘŮÚŰÜÝŢßŕáâăäĺćçčéęëěíîďđńňóôőö÷řůúűüýţ˙"),
    ("windows-1251", "ЂЃ‚ѓ„…†‡€‰Љ‹ЊЌЋЏђ‘’“”•–— ™љ›њќћџ ЎўЈ¤Ґ¦§Ё©Є«¬ ®Ї°±Ііґµ¶·ё№є»јЅѕїАБВГДЕЖЗИЙКЛМНОПРСТУФХЦЧШЩЪЫЬЭЮЯабвгдежзийклмнопрстуфхцчшщъыьэюя"),
    ("windows-1253", "€ ‚ƒ„…†‡ ‰ ‹     ‘’“”•–— ™ ›     ΅Ά£¤¥¦§¨©ª«¬ ®―°±²³΄µ¶·ΈΉΊ»Ό½ΎΏΐΑΒΓΔΕΖΗΘΙΚΛΜΝΞΟΠΡ�ΣΤΥΦΧΨΩΪΫάέήίΰαβγδεζηθικλμνξοπρςστυφχψωϊϋόύώ�"),
    ("windows-1254", "€ ‚ƒ„…†‡ˆ‰Š‹Œ    ‘’“”•–—˜™š›œ  Ÿ ¡¢£¤¥¦§¨©ª«¬ ®¯°±²³´µ¶·¸¹º»¼½¾¿ÀÁÂÃÄÅÆÇÈÉÊËÌÍÎÏĞÑÒÓÔÕÖ×ØÙÚÛÜİŞßàáâãäåæçèéêëìíîïğñòóôõö÷øùúûüışÿ"),
    ("windows-1257", "€ ‚ „…†‡ ‰ ‹ ¨ˇ¸ ‘’“”•–— ™ › ¯˛  �¢£¤�¦§Ø©Ŗ«¬ ®Æ°±²³´µ¶·ø¹ŗ»¼½¾æĄĮĀĆÄÅĘĒČÉŹĖĢĶĪĻŠŃŅÓŌÕÖ×ŲŁŚŪÜŻŽßąįāćäåęēčéźėģķīļšńņóōõö÷ųłśūüżž˙"),
    ("iso-8859-2", "                                 Ą˘Ł¤ĽŚ§¨ŠŞŤŹ ŽŻ°ą˛ł´ľśˇ¸šşťź˝žżŔÁÂĂÄĹĆÇČÉĘËĚÍÎĎĐŃŇÓÔŐÖ×ŘŮÚŰÜÝŢßŕáâăäĺćçčéęëěíîďđńňóôőö÷řůúűüýţ˙"),
    ("iso-8859-5", "                                 ЁЂЃЄЅІЇЈЉЊЋЌ ЎЏАБВГДЕЖЗИЙКЛМНОПРСТУФХЦЧШЩЪЫЬЭЮЯабвгдежзийклмнопрстуфхцчшщъыьэюя№ёђѓєѕіїјљњћќ§ўџ"),
    ("iso-8859-7", "                                 ‘’£€₯¦§¨©ͺ«¬ �―°±²³΄΅Ά·ΈΉΊ»Ό½ΎΏΐΑΒΓΔΕΖΗΘΙΚΛΜΝΞΟΠΡ�ΣΤΥΦΧΨΩΪΫάέήίΰαβγδεζηθικλμνξοπρςστυφχψωϊϋόύώ�"),
    ("iso-8859-15", "                                 ¡¢£€¥Š§š©ª«¬ ®¯°±²³Žµ¶·ž¹º»ŒœŸ¿ÀÁÂÃÄÅÆÇÈÉÊËÌÍÎÏÐÑÒÓÔÕÖ×ØÙÚÛÜÝÞßàáâãäåæçèéêëìíîïðñòóôõö÷øùúûüýþÿ"),
    ("koi8-r", "─│┌┐└┘├┤┬┴┼▀▄█▌▐░▒▓⌠■∙√≈≤≥\u{a0}⌡°²·÷═║╒ё╓╔╕╖╗╘╙╚╛╜╝╞╟╠╡Ё╢╣╤╥╦╧╨╩╪╫╬©юабцдефгхийклмнопярстужвьызшэщчъЮАБЦДЕФГХИЙКЛМНОПЯРСТУЖВЬЫЗШЭЩЧЪ"),
];

/// Il nome di serie di una codifica; `None` = non la conosciamo.
pub fn label(s: &str) -> Option<&'static str> {
    let s = s.trim().to_ascii_lowercase();
    let (s, name) = (s.strip_prefix("x-").unwrap_or(&s), |n: &str| ONE.iter().map(|o| o.0).find(|o| *o == n));
    match s {
        "utf-8" | "utf8" | "unicode-1-1-utf-8" | "unicode20utf8" => Some("utf-8"),
        "utf-16" | "utf-16le" | "ucs-2" | "iso-10646-ucs-2" | "unicode" => Some("utf-16le"),
        "utf-16be" => Some("utf-16be"),
        "user-defined" => Some("x-user-defined"),
        "ascii" | "us-ascii" | "latin1" | "l1" | "iso-8859-1" | "iso8859-1" | "iso88591" | "iso_8859-1" | "cp819" => name("windows-1252"),
        "latin2" | "l2" => name("iso-8859-2"),
        "latin5" | "l5" | "iso-8859-9" | "iso8859-9" | "iso_8859-9" => name("windows-1254"),
        "latin-9" | "latin9" => name("iso-8859-15"),
        "koi8" | "koi" | "koi8_r" => name("koi8-r"),
        s => name(s).or_else(|| match (s.strip_prefix("cp"), s.strip_prefix("iso8859-").or_else(|| s.strip_prefix("iso_8859-"))) {
            (Some(n), _) => name(&alloc::format!("windows-{n}")),
            (_, Some(n)) => name(&alloc::format!("iso-8859-{n}")),
            _ => None,
        }),
    }
}

/// I byte come testo. Il segno in testa vince sulla codifica dichiarata; senza dichiarazione vale UTF-8, o la
/// codifica dei vecchi siti occidentali se i byte non lo sono.
pub fn decode(b: &[u8], set: Option<&str>) -> String {
    let wide = |b: &[u8], f: fn([u8; 2]) -> u16| char::decode_utf16(b.chunks_exact(2).map(|c| f([c[0], c[1]]))).map(|c| c.unwrap_or('\u{fffd}')).collect();
    let set = match b {
        [0xef, 0xbb, 0xbf, rest @ ..] => return String::from_utf8_lossy(rest).into_owned(),
        [0xff, 0xfe, rest @ ..] => return wide(rest, u16::from_le_bytes),
        [0xfe, 0xff, rest @ ..] => return wide(rest, u16::from_be_bytes),
        _ => set.map(|s| label(s).unwrap_or("utf-8")),
    };
    let one = match set {
        Some("utf-8") => return String::from_utf8_lossy(b).into_owned(),
        Some("utf-16le") => return wide(b, u16::from_le_bytes),
        Some("utf-16be") => return wide(b, u16::from_be_bytes),
        Some("x-user-defined") => return b.iter().map(|b| if *b < 128 { *b as char } else { char::from_u32(0xf700 + *b as u32).unwrap_or('\u{fffd}') }).collect(),
        None if core::str::from_utf8(b).is_ok() => return String::from_utf8_lossy(b).into_owned(),
        s => s.unwrap_or(ONE[0].0),
    };
    let mut table = ['\u{fffd}'; 128];
    let row = ONE.iter().find(|o| o.0 == one).map_or("", |o| o.1);
    table.iter_mut().zip(row.chars()).zip(128u8..=255).for_each(|((t, c), b)| *t = if c == ' ' { b as char } else { c });
    b.iter().map(|b| if *b < 128 { *b as char } else { table[*b as usize - 128] }).collect()
}

/// Come `decode`, senza una copia quando i byte sono già il testo.
pub fn text(b: Vec<u8>, set: Option<&str>) -> String {
    if set.is_some_and(|s| label(s) != Some("utf-8")) || b.starts_with(&[0xef, 0xbb, 0xbf]) || b.starts_with(&[0xff, 0xfe]) || b.starts_with(&[0xfe, 0xff]) {
        return decode(&b, set);
    }
    String::from_utf8(b).unwrap_or_else(|e| decode(e.as_bytes(), set))
}

/// La codifica scritta nella pagina (`<meta charset>`), cercata all'inizio.
pub fn sniff(b: &[u8]) -> Option<&'static str> {
    let head: String = b[..b.len().min(1024)].iter().map(|b| (*b as char).to_ascii_lowercase()).collect();
    let s = head.split_once("charset=")?.1.trim_start_matches(['"', '\'', ' ']);
    let name = label(&s[..s.find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))).unwrap_or(s.len())])?;
    // chi si è fatto leggere fin qui non può essere in UTF-16
    Some(if name.starts_with("utf-16") { "utf-8" } else { name })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codifiche() {
        assert_eq!(decode(&[0x63, 0x61, 0x66, 0xe8, 0x80], Some("windows-1252")), "cafè€");
        assert_eq!(decode(&[0x63, 0x61, 0x66, 0xe8], None), "cafè");
        assert_eq!(decode("già".as_bytes(), None), "già");
        assert_eq!([text(b"caf\xc3\xa8".into(), None), text(b"caf\xe8".into(), None), text(b"caf\xe8".into(), Some("latin1"))], ["cafè"; 3]);
        assert_eq!(decode(&[0xef, 0xbb, 0xbf, b'a'], Some("latin1")), "a");
        assert_eq!(decode(&[0xff, 0xfe, 0xe8, 0], None), "è");
        assert_eq!(decode(&[0xcf, 0xf0, 0xe8, 0xe2, 0xe5, 0xf2], Some("CP1251")), "Привет");
        assert_eq!(decode(&[0xa4, 0x80], Some("ISO8859-15")), "€\u{80}");
        assert_eq!(sniff(b"<meta charset=\"ISO-8859-1\">"), Some("windows-1252"));
        assert_eq!(sniff(b"<meta http-equiv=Content-Type content='text/html; charset=koi8-r'>"), Some("koi8-r"));
    }
}
