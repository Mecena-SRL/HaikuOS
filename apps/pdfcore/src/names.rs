//! Nomi dei glifi (Adobe Glyph List, la parte latina) e codifiche dei font semplici.

/// ASCII da 32 a 126, poi Latin-1 da 160 a 255: un nome per codice.
const ASCII: &str = "space exclam quotedbl numbersign dollar percent ampersand quotesingle parenleft parenright asterisk plus comma hyphen period slash zero one two three four five six seven eight nine colon semicolon less equal greater question at A B C D E F G H I J K L M N O P Q R S T U V W X Y Z bracketleft backslash bracketright asciicircum underscore grave a b c d e f g h i j k l m n o p q r s t u v w x y z braceleft bar braceright asciitilde";
const LATIN1: &str = "nbspace exclamdown cent sterling currency yen brokenbar section dieresis copyright ordfeminine guillemotleft logicalnot sfthyphen registered macron degree plusminus twosuperior threesuperior acute mu paragraph periodcentered cedilla onesuperior ordmasculine guillemotright onequarter onehalf threequarters questiondown Agrave Aacute Acircumflex Atilde Adieresis Aring AE Ccedilla Egrave Eacute Ecircumflex Edieresis Igrave Iacute Icircumflex Idieresis Eth Ntilde Ograve Oacute Ocircumflex Otilde Odieresis multiply Oslash Ugrave Uacute Ucircumflex Udieresis Yacute Thorn germandbls agrave aacute acircumflex atilde adieresis aring ae ccedilla egrave eacute ecircumflex edieresis igrave iacute icircumflex idieresis eth ntilde ograve oacute ocircumflex otilde odieresis divide oslash ugrave uacute ucircumflex udieresis yacute thorn ydieresis";
const OTHER: &[(&str, u32)] = &[
    ("quoteleft", 0x2018),
    ("quoteright", 0x2019),
    ("quotedblleft", 0x201C),
    ("quotedblright", 0x201D),
    ("quotesinglbase", 0x201A),
    ("quotedblbase", 0x201E),
    ("bullet", 0x2022),
    ("endash", 0x2013),
    ("emdash", 0x2014),
    ("ellipsis", 0x2026),
    ("dagger", 0x2020),
    ("daggerdbl", 0x2021),
    ("perthousand", 0x2030),
    ("guilsinglleft", 0x2039),
    ("guilsinglright", 0x203A),
    ("fraction", 0x2044),
    ("Euro", 0x20AC),
    ("trademark", 0x2122),
    ("minus", 0x2212),
    ("fi", 0xFB01),
    ("fl", 0xFB02),
    ("ff", 0xFB00),
    ("ffi", 0xFB03),
    ("ffl", 0xFB04),
    ("OE", 0x152),
    ("oe", 0x153),
    ("Scaron", 0x160),
    ("scaron", 0x161),
    ("Zcaron", 0x17D),
    ("zcaron", 0x17E),
    ("Ydieresis", 0x178),
    ("florin", 0x192),
    ("circumflex", 0x2C6),
    ("tilde", 0x2DC),
    ("dotlessi", 0x131),
    ("Lslash", 0x141),
    ("lslash", 0x142),
    ("breve", 0x2D8),
    ("dotaccent", 0x2D9),
    ("ring", 0x2DA),
    ("ogonek", 0x2DB),
    ("hungarumlaut", 0x2DD),
    ("caron", 0x2C7),
];
/// Stringhe standard del CFF (SID 0-390), fino alle prime 229; le altre sono di set rari.
pub const CFF_STD: &str = ".notdef space exclam quotedbl numbersign dollar percent ampersand quoteright parenleft parenright asterisk plus comma hyphen period slash zero one two three four five six seven eight nine colon semicolon less equal greater question at A B C D E F G H I J K L M N O P Q R S T U V W X Y Z bracketleft backslash bracketright asciicircum underscore quoteleft a b c d e f g h i j k l m n o p q r s t u v w x y z braceleft bar braceright asciitilde exclamdown cent sterling fraction yen florin section currency quotesingle quotedblleft guillemotleft guilsinglleft guilsinglright fi fl endash dagger daggerdbl periodcentered paragraph bullet quotesinglbase quotedblbase quotedblright guillemotright ellipsis perthousand questiondown grave acute circumflex tilde macron breve dotaccent dieresis ring cedilla hungarumlaut ogonek caron emdash AE ordfeminine Lslash Oslash OE ordmasculine ae dotlessi lslash oslash oe germandbls onesuperior logicalnot mu trademark Eth onehalf plusminus Thorn onequarter divide brokenbar degree thorn threequarters twosuperior registered minus eth multiply threesuperior copyright Aacute Acircumflex Adieresis Agrave Aring Atilde Ccedilla Eacute Ecircumflex Edieresis Egrave Iacute Icircumflex Idieresis Igrave Ntilde Oacute Ocircumflex Odieresis Ograve Otilde Scaron Uacute Ucircumflex Udieresis Ugrave Yacute Ydieresis Zcaron aacute acircumflex adieresis agrave aring atilde ccedilla eacute ecircumflex edieresis egrave iacute icircumflex idieresis igrave ntilde oacute ocircumflex odieresis ograve otilde scaron uacute ucircumflex udieresis ugrave yacute ydieresis zcaron";

pub fn unicode(name: &[u8]) -> Option<char> {
    let n = core::str::from_utf8(name).ok()?;
    if let Some(k) = ASCII.split(' ').position(|x| x == n) {
        return char::from_u32(32 + k as u32);
    }
    if let Some(k) = LATIN1.split(' ').position(|x| x == n) {
        return char::from_u32(160 + k as u32);
    }
    if let Some(e) = OTHER.iter().find(|e| e.0 == n) {
        return char::from_u32(e.1);
    }
    let h = n.strip_prefix("uni").or_else(|| n.strip_prefix('u')).filter(|h| h.len() >= 4)?;
    char::from_u32(u32::from_str_radix(h.get(..4)?, 16).ok()?)
}

pub fn name(c: char) -> Option<&'static str> {
    match c as u32 {
        32..=126 => ASCII.split(' ').nth(c as usize - 32),
        160..=255 => LATIN1.split(' ').nth(c as usize - 160),
        u => OTHER.iter().find(|e| e.1 == u).map(|e| e.0),
    }
}

/// I caratteri di WinAnsi da 128 a 159 e di MacRoman da 128 a 255.
const WIN: &str = "€\0‚ƒ„…†‡ˆ‰Š‹Œ\0Ž\0\0‘’“”•–—˜™š›œ\0žŸ";
const MAC: &str = "ÄÅÇÉÑÖÜáàâäãåçéèêëíìîïñóòôöõúùûü†°¢£§•¶ß®©™´¨≠ÆØ∞±≤≥¥µ∂∑∏π∫ªºΩæø¿¡¬√ƒ≈∆«»…\u{a0}ÀÃÕŒœ–—“”‘’÷◊ÿŸ⁄€‹›ﬁﬂ‡·‚„‰ÂÊÁËÈÍÎÏÌÓÔ\u{f8ff}ÒÚÛÙıˆ˜¯˘˙˚¸˝˛ˇ";
/// StandardEncoding sopra 160: (codice, carattere).
const STD_HIGH: &str = "¡¢£⁄¥ƒ§¤'“«‹›ﬁﬂ\0–†‡·\0¶•‚„”»…‰\0¿\0`´ˆ˜¯˘˙¨\0˚¸\0˝˛ˇ—";

/// Il carattere del codice `c` nella codifica `base`.
pub fn encoded(base: &[u8], c: u8) -> Option<char> {
    let ch = match (base, c) {
        (b"MacRomanEncoding", 128..) => MAC.chars().nth(c as usize - 128),
        (b"WinAnsiEncoding", 128..=159) => WIN.chars().nth(c as usize - 128),
        (b"WinAnsiEncoding" | b"MacRomanEncoding", _) => Some(c as char),
        (_, 39) => Some('’'),
        (_, 96) => Some('‘'),
        (_, 0..=127) => Some(c as char),
        (_, 161..) => match c {
            161..=208 => STD_HIGH.chars().nth(c as usize - 161),
            225 => Some('Æ'),
            227 => Some('ª'),
            232 => Some('Ł'),
            233 => Some('Ø'),
            234 => Some('Œ'),
            235 => Some('º'),
            241 => Some('æ'),
            245 => Some('ı'),
            248 => Some('ł'),
            249 => Some('ø'),
            250 => Some('œ'),
            251 => Some('ß'),
            _ => None,
        },
        _ => None,
    };
    ch.filter(|&c| c >= ' ')
}
