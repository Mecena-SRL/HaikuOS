// `Intl` per sei lingue (le altre usano l'inglese): numeri, valute, date, tempi relativi, elenchi, plurali.
// Si carica la prima volta che serve. I testi seguono CLDR, come nei browser.
(($) => {
"use strict";
const { def, ctor, show, tz, now } = $;
const T = TypeError, R = RangeError, O = Object;
const list = (s) => s.split("|");

const LANG = {
  en: {
    dec: ".", grp: ",", min: 1, order: "mdy", sep: "/", pad: false, wd: ", ", h12: true, at: " at ", on: ", ", of: " ", yof: ", ", dot: "", pct: "%", cur: "a", neg: "-", or: "or", and: "and", oxford: true,
    months: "January|February|March|April|May|June|July|August|September|October|November|December", mon: "Jan|Feb|Mar|Apr|May|Jun|Jul|Aug|Sep|Oct|Nov|Dec", days: "Sunday|Monday|Tuesday|Wednesday|Thursday|Friday|Saturday", day: "Sun|Mon|Tue|Wed|Thu|Fri|Sat",
    ago: "# ago", in: "in #", big: "K|M|B|T", bigs: " thousand| million| billion| trillion",
    long: "second|seconds|minute|minutes|hour|hours|day|days|week|weeks|month|months|quarter|quarters|year|years", short: "sec.|sec.|min.|min.|hr.|hr.|day|days|wk.|wk.|mo.|mo.|qtr.|qtrs.|yr.|yr.", tight: "s|s|m|m|h|h|d|d|w|w|mo|mo|q|q|y|y",
    auto: "|now||||this minute||||this hour|||yesterday|today|tomorrow||last week|this week|next week||last month|this month|next month||last quarter|this quarter|next quarter||last year|this year|next year|",
    money: "USD$|EUR€|GBP£|JPY¥|INR₹|CNYCN¥|KRW₩|BRLR$|CADCA$|AUDA$|MXNMX$|NZDNZ$|HKDHK$|ILS₪|VND₫|TWDNT$|PHP₱",
  },
  it: {
    dec: ",", grp: ".", min: 2, order: "dmy", sep: "/", pad: true, wd: " ", at: " alle ore ", on: ", ", of: " ", yof: " ", dot: "", pct: "%", or: "o", and: "e",
    months: "gennaio|febbraio|marzo|aprile|maggio|giugno|luglio|agosto|settembre|ottobre|novembre|dicembre", mon: "gen|feb|mar|apr|mag|giu|lug|ago|set|ott|nov|dic", days: "domenica|lunedì|martedì|mercoledì|giovedì|venerdì|sabato", day: "dom|lun|mar|mer|gio|ven|sab",
    ago: "# fa", in: "tra #", big: "K|\u00a0Mln|\u00a0Mld|\u00a0Bln", bigs: " mila| milioni| miliardi| mila miliardi",
    long: "secondo|secondi|minuto|minuti|ora|ore|giorno|giorni|settimana|settimane|mese|mesi|trimestre|trimestri|anno|anni", short: "sec.|sec.|min|min|h|h|g|gg|sett.|sett.|mese|mesi|trim.|trim.|anno|anni",
    auto: "|ora||||questo minuto||||quest’ora||l’altro ieri|ieri|oggi|domani|dopodomani|settimana scorsa|questa settimana|settimana prossima||mese scorso|questo mese|mese prossimo||trimestre scorso|questo trimestre|trimestre prossimo||anno scorso|quest’anno|anno prossimo|",
    money: "EUR€|GBP£|BRLR$|INR₹|KRW₩",
  },
  fr: {
    dec: ",", grp: "\u202f", min: 1, order: "dmy", sep: "/", pad: true, wd: " ", at: " à ", on: " ", of: " ", yof: " ", dot: "", pct: "\u00a0%", or: "ou", and: "et",
    months: "janvier|février|mars|avril|mai|juin|juillet|août|septembre|octobre|novembre|décembre", mon: "janv.|févr.|mars|avr.|mai|juin|juil.|août|sept.|oct.|nov.|déc.", days: "dimanche|lundi|mardi|mercredi|jeudi|vendredi|samedi", day: "dim.|lun.|mar.|mer.|jeu.|ven.|sam.",
    ago: "il y a #", in: "dans #", big: "\u00a0k|\u00a0M|\u00a0Md|\u00a0Bn", bigs: " mille| millions| milliards| mille milliards",
    long: "seconde|secondes|minute|minutes|heure|heures|jour|jours|semaine|semaines|mois|mois|trimestre|trimestres|an|ans", short: "s|s|min|min|h|h|j|j|sem.|sem.|m.|m.|trim.|trim.|a|a",
    auto: "|maintenant||||cette minute-ci||||cette heure-ci||avant-hier|hier|aujourd’hui|demain|après-demain|la semaine dernière|cette semaine|la semaine prochaine||le mois dernier|ce mois-ci|le mois prochain||le trimestre dernier|ce trimestre|le trimestre prochain||l’année dernière|cette année|l’année prochaine|",
    money: "EUR€|USD$US|GBP£GB|CAD$CA|INR₹|KRW₩|BRLR$",
  },
  de: {
    dec: ",", grp: ".", min: 1, order: "dmy", sep: ".", pad: false, wd: ", ", at: " um ", on: ", ", of: " ", yof: " ", dot: ".", pct: "\u00a0%", or: "oder", and: "und",
    months: "Januar|Februar|März|April|Mai|Juni|Juli|August|September|Oktober|November|Dezember", mon: "Jan.|Feb.|März|Apr.|Mai|Juni|Juli|Aug.|Sept.|Okt.|Nov.|Dez.", days: "Sonntag|Montag|Dienstag|Mittwoch|Donnerstag|Freitag|Samstag", day: "So|Mo|Di|Mi|Do|Fr|Sa",
    ago: "vor #", in: "in #", big: "|\u00a0Mio.|\u00a0Mrd.|\u00a0Bio.", bigs: " Tausend| Millionen| Milliarden| Billionen",
    long: "Sekunde|Sekunden|Minute|Minuten|Stunde|Stunden|Tag|Tagen|Woche|Wochen|Monat|Monaten|Quartal|Quartalen|Jahr|Jahren", short: "Sek.|Sek.|Min.|Min.|Std.|Std.|Tag|Tagen|Woche|Wochen|Monat|Monaten|Quart.|Quart.|Jahr|Jahren",
    auto: "|jetzt||||in dieser Minute||||in dieser Stunde||vorgestern|gestern|heute|morgen|übermorgen|letzte Woche|diese Woche|nächste Woche||letzten Monat|diesen Monat|nächsten Monat||letztes Quartal|dieses Quartal|nächstes Quartal||letztes Jahr|dieses Jahr|nächstes Jahr|",
    money: "EUR€|USD$|GBP£|JPY¥|INR₹|KRW₩|CADCA$|AUDAU$|BRLR$",
  },
  es: {
    dec: ",", grp: ".", min: 2, order: "dmy", sep: "/", pad: false, wd: ", ", at: ", ", on: ", ", of: " de ", yof: " de ", dot: "", pct: "\u00a0%", or: "o", and: "y",
    months: "enero|febrero|marzo|abril|mayo|junio|julio|agosto|septiembre|octubre|noviembre|diciembre", mon: "ene|feb|mar|abr|may|jun|jul|ago|sept|oct|nov|dic", days: "domingo|lunes|martes|miércoles|jueves|viernes|sábado", day: "dom|lun|mar|mié|jue|vie|sáb",
    ago: "hace #", in: "dentro de #", big: "\u00a0mil|\u00a0M|000\u00a0M|\u00a0B", bigs: " mil| millones| mil millones| billones",
    long: "segundo|segundos|minuto|minutos|hora|horas|día|días|semana|semanas|mes|meses|trimestre|trimestres|año|años", short: "s|s|min|min|h|h|d|d|sem.|sem.|m|m|trim.|trim.|a|a",
    auto: "|ahora||||este minuto||||esta hora||anteayer|ayer|hoy|mañana|pasado mañana|la semana pasada|esta semana|la próxima semana||el mes pasado|este mes|el próximo mes||el trimestre pasado|este trimestre|el próximo trimestre||el año pasado|este año|el próximo año|",
    money: "EUR€|USDUS$|INR₹|KRW₩|BRLR$|CADCA$",
  },
  pt: {
    dec: ",", grp: ".", min: 1, order: "dmy", sep: "/", pad: true, wd: ", ", at: " às ", on: ", ", of: " de ", yof: " de ", dot: "", pct: "%", cur: "a", or: "ou", and: "e",
    months: "janeiro|fevereiro|março|abril|maio|junho|julho|agosto|setembro|outubro|novembro|dezembro", mon: "jan.|fev.|mar.|abr.|mai.|jun.|jul.|ago.|set.|out.|nov.|dez.", days: "domingo|segunda-feira|terça-feira|quarta-feira|quinta-feira|sexta-feira|sábado", day: "dom.|seg.|ter.|qua.|qui.|sex.|sáb.",
    ago: "há #", in: "em #", big: "\u00a0mil|\u00a0mi|\u00a0bi|\u00a0tri", bigs: " mil| milhões| bilhões| trilhões",
    long: "segundo|segundos|minuto|minutos|hora|horas|dia|dias|semana|semanas|mês|meses|trimestre|trimestres|ano|anos", short: "seg.|seg.|min.|min.|h|h|dia|dias|sem.|sem.|mês|meses|trim.|trim.|ano|anos",
    auto: "|agora||||este minuto||||esta hora||anteontem|ontem|hoje|amanhã|depois de amanhã|semana passada|esta semana|próxima semana||mês passado|este mês|próximo mês||trimestre passado|este trimestre|próximo trimestre||ano passado|este ano|próximo ano|",
    money: "BRLR$|USDUS$|EUR€|GBP£|JPYJP¥|INR₹|KRW₩|CADCA$",
  },
};

// ── Lingue e opzioni ────────────────────────────────────────────────────────────────────────────

const canonical = (l) => {
  if (l === undefined) return [];
  const v = typeof l === "string" || l instanceof Locale ? [l] : [...O(l)], out = [];
  for (const x of v) {
    if (typeof x !== "string" && (typeof x !== "object" || x === null)) throw new T("Incorrect locale information provided");
    const s = `${x}`;
    if (!/^[a-z]{2,8}([-_][a-z0-9]{1,8})*$/i.test(s) && s !== "x-default") throw new R(`Incorrect locale information provided`);
    const t = s.replaceAll("_", "-").split("-").map((p, i) => (i === 0 ? p.toLowerCase() : p.length === 2 && i < 3 ? p.toUpperCase() : p.length === 4 && i === 1 ? p[0].toUpperCase() + p.slice(1).toLowerCase() : p.toLowerCase())).join("-");
    if (!out.includes(t)) out.push(t);
  }
  return out;
};
const pick = (l) => {
  for (const x of canonical(l)) if (LANG[x.split("-")[0]]) return x.split("-u-")[0];
  return "en-US";
};
const words = (l) => LANG[l.split("-")[0]];
const option = (o, k, ok, d) => {
  const v = o[k];
  if (v === undefined) return d;
  const s = `${v}`;
  if (ok && !ok.includes(s)) throw new R(`Value ${s} out of range for Intl options property ${k}`);
  return s;
};
const num = (o, k, lo, hi, d) => {
  const v = o[k];
  if (v === undefined) return d;
  const n = +v;
  if (!(n >= lo && n <= hi)) throw new R(`${k} value is out of range.`);
  return Math.floor(n);
};
const opts = (o) => {
  if (o === null) throw new T("Cannot convert null to object");
  return o === undefined ? {} : O(o);
};

// ── Numeri ──────────────────────────────────────────────────────────────────────────────────────

const join = (p) => p.reduce((s, x) => s + x.value, "");
const cents = (c) => ("JPY KRW VND CLP ISK XAF XOF PYG UGX HUF".includes(c) && c !== "HUF" ? 0 : "KWD BHD JOD OMR TND IQD LYD".includes(c) ? 3 : 2);
const UNITS = { percent: "%", celsius: "°C", fahrenheit: "°F", degree: "°", byte: " byte", kilobyte: " kB", megabyte: " MB", gigabyte: " GB", terabyte: " TB", bit: " bit", kilobit: " kb", megabit: " Mb", kilometer: " km", meter: " m", centimeter: " cm", millimeter: " mm", mile: " mi", foot: " ft", inch: " in", yard: " yd", kilogram: " kg", gram: " g", pound: " lb", ounce: " oz", liter: " L", milliliter: " mL", second: " sec", minute: " min", hour: " hr", day: " day", week: " wk", month: " mth", year: " yr", millisecond: " ms", "kilometer-per-hour": " km/h", "mile-per-hour": " mph", "meter-per-second": " m/s" };
// cifre significative ed esponente del testo più corto che dà quel numero
const digits = (x) => {
  if (typeof x === "bigint") {
    const s = `${x}`;
    return [s, s.length - 1];
  }
  const s = x.toExponential(), i = s.indexOf("e");
  return [s.slice(0, i).replace(".", ""), +s.slice(i + 1)];
};
// tiene `n` cifre, arrotondando la metà in su
const round = ([d, e], n) => {
  if (n >= d.length) return [d, e];
  if (n < 0) return ["0", 0];
  const up = d.charCodeAt(n) >= 53;
  let s = d.slice(0, n), i = n - 1;
  if (!up) return [s || "0", n ? e : 0];
  while (i >= 0 && s[i] === "9") i--;
  return i < 0 ? ["1", e + 1] : [s.slice(0, i) + String.fromCharCode(s.charCodeAt(i) + 1), e];
};
const group = (s, L, on) => {
  if (!on || s.length < 3 + (on === "always" ? 1 : L.min)) return s;
  let r = s.slice(-3);
  for (let i = s.length - 3; i > 0; i -= 3) r = s.slice(Math.max(i - 3, 0), i) + L.grp + r;
  return r;
};
const setup = (l, o) => {
  o = opts(o);
  const style = option(o, "style", ["decimal", "percent", "currency", "unit"], "decimal");
  let currency = option(o, "currency"), unit = option(o, "unit");
  if (currency !== undefined && !/^[a-z]{3}$/i.test(currency)) throw new R(`Invalid currency code : ${currency}`);
  if (style === "currency" && !currency) throw new T("Currency code is required with currency style.");
  if (style === "unit" && !unit) throw new T("Unit is required with unit style.");
  if (style === "unit" && !UNITS[unit]) throw new R(`Invalid unit argument for Intl.NumberFormat() '${unit}'`);
  currency = currency?.toUpperCase();
  const notation = option(o, "notation", ["standard", "scientific", "engineering", "compact"], "standard"), c = style === "currency" && notation === "standard" ? cents(currency) : 0;
  const a = num(o, "minimumFractionDigits", 0, 100), b = num(o, "maximumFractionDigits", 0, 100), sa = num(o, "minimumSignificantDigits", 1, 21), sb = num(o, "maximumSignificantDigits", 1, 21);
  const top = notation === "compact" || style === "percent" ? 0 : style === "currency" ? c : 3;
  const lo = a ?? Math.min(c, b ?? c), hi = b ?? Math.max(lo, top);
  if (lo > hi) throw new R("maximumFractionDigits value is out of range.");
  const g = o.useGrouping;
  return {
    locale: l, L: words(l), style, currency, unit, notation, lo, hi, sig: sa || sb ? [sa ?? 1, sb ?? 21] : null, loose: notation === "compact" && a === undefined && b === undefined, int: num(o, "minimumIntegerDigits", 1, 21, 1),
    display: option(o, "currencyDisplay", ["symbol", "narrowSymbol", "code", "name"], "symbol"), wide: option(o, "unitDisplay", ["short", "narrow", "long"], "short"), sign: option(o, "signDisplay", ["auto", "always", "never", "exceptZero", "negative"], "auto"),
    account: option(o, "currencySign", ["standard", "accounting"], "standard") === "accounting", compact: option(o, "compactDisplay", ["short", "long"], "short"),
    group: g === undefined || g === true || g === "auto" || g === "true" ? "auto" : g === false || g === "false" ? false : g === "always" ? "always" : g === "min2" ? "min2" : "auto",
  };
};
const symbol = (f) => {
  if (f.display === "code") return f.currency;
  const m = list(f.L.money).find((x) => x.startsWith(f.currency)) ?? (f.display === "narrowSymbol" ? list(LANG.en.money).find((x) => x.startsWith(f.currency)) : undefined);
  return m ? m.slice(3) : f.currency;
};
const numParts = (f, x) => {
  const { L } = f, p = [];
  let neg = typeof x === "bigint" ? x < 0n : x < 0 || Object.is(x, -0);
  if (neg) x = -x;
  const body = [];
  let zero = false, one = false;
  if (x !== x) body.push({ type: "nan", value: "NaN" });
  else if (x === Infinity) body.push({ type: "infinity", value: "∞" });
  else {
    let d = digits(x), exp = 0;
    if (f.style === "percent" && d[0] !== "0") d[1] += 2;
    if (f.notation !== "standard" && d[0] !== "0") {
      exp = f.notation === "scientific" ? d[1] : Math.floor(d[1] / 3) * 3;
      if (f.notation === "compact") {
        // l'arrotondamento può far salire di un gradino (999.999 = 1 mln)
        exp = Math.max(0, Math.min(exp, 12));
        if (f.loose && round(d, 3)[1] >= exp + 3 && exp < 12) exp += 3;
        if (exp === 3 && !list(L.big)[0] && f.compact === "short") exp = 0;
      }
      d = [d[0], d[1] - exp];
    }
    // con «compatto» restano due cifre in tutto, se la parte intera è più corta
    const keep = f.sig ? f.sig[1] : d[1] + 1 + (f.loose ? Math.max(0, d[1] < 1 && d[0] !== "0" ? 1 - Math.max(d[1], 0) : 0) : f.hi);
    d = round(d, keep);
    let int = d[1] < 0 ? "0" : d[0].slice(0, d[1] + 1).padEnd(d[1] + 1, "0"), dec = d[1] < 0 ? "0".repeat(-d[1] - 1) + d[0] : d[0].slice(d[1] + 1);
    dec = dec.replace(/0+$/, "");
    if (f.sig) dec = dec.padEnd(Math.max(0, f.sig[0] - (int === "0" ? 0 : int.length)), "0");
    else if (!f.loose) dec = dec.padEnd(f.lo, "0");
    zero = /^0*$/.test(int + dec);
    one = int === "1" && !dec;
    int = group(int.padStart(f.int, "0"), f.group === "min2" || (exp && f.notation === "compact") ? { ...L, min: 2 } : L, f.group);
    for (const [i, s] of int.split(L.grp).entries()) {
      if (i) body.push({ type: "group", value: L.grp });
      body.push({ type: "integer", value: s });
    }
    if (dec) body.push({ type: "decimal", value: L.dec }, { type: "fraction", value: dec });
    if (f.notation === "compact" && exp) {
      const s = list(f.compact === "long" ? L.bigs : L.big)[exp / 3 - 1], m = /^(0*)(\s?)(.*)$/.exec(s);
      if (m[1]) body[0].value += m[1];
      if (m[2]) body.push({ type: "literal", value: m[2] });
      body.push({ type: "compact", value: m[3] });
    } else if (f.notation !== "standard" && f.notation !== "compact") {
      body.push({ type: "exponentSeparator", value: "E" });
      if (exp < 0) body.push({ type: "exponentMinusSign", value: "-" });
      body.push({ type: "exponentInteger", value: `${Math.abs(exp)}` });
    }
  }
  if (zero && f.sign !== "auto" && f.sign !== "always") neg = false;
  const sign = f.sign === "never" ? "" : neg ? "-" : f.sign === "always" || (f.sign === "exceptZero" && !zero && x === x) ? "+" : "", paren = sign === "-" && f.account && f.style === "currency";
  if (paren) p.push({ type: "literal", value: "(" });
  else if (sign) p.push({ type: sign === "-" ? "minusSign" : "plusSign", value: sign });
  if (f.style === "currency" && f.display !== "name") {
    const s = symbol(f);
    if (L.cur) {
      p.push({ type: "currency", value: s });
      if (/[a-z]$/i.test(s) || L === LANG.pt) p.push({ type: "literal", value: "\u00a0" });
      p.push(...body);
    } else p.push(...body, { type: "literal", value: "\u00a0" }, { type: "currency", value: s });
  } else {
    p.push(...body);
    if (f.style === "currency") p.push({ type: "literal", value: " " }, { type: "currency", value: f.currency });
    if (f.style === "percent") {
      if (L.pct.length > 1) p.push({ type: "literal", value: L.pct[0] });
      p.push({ type: "percentSign", value: "%" });
    }
    if (f.style === "unit") {
      const i = NAMES.indexOf(f.unit), s = i >= 0 && f.wide === "long" ? " " + list(L.long)[i * 2 + (one ? 0 : 1)] : f.unit === "day" ? (one ? " day" : " days") : UNITS[f.unit];
      if (s[0] === " " && f.wide !== "narrow") p.push({ type: "literal", value: " " });
      p.push({ type: "unit", value: s.trim() });
    }
  }
  if (paren) p.push({ type: "literal", value: ")" });
  return p;
};
const numeric = (x) => {
  if (typeof x === "bigint") return x;
  if (typeof x === "object" && x !== null) x = x[Symbol.toPrimitive] || typeof x.valueOf() === "object" ? `${x}` : x.valueOf();
  return typeof x === "bigint" ? x : +x;
};

// ── Date ────────────────────────────────────────────────────────────────────────────────────────

// scostamento in minuti e regola dell'ora legale: E Europa, U Stati Uniti, A Australia, N Nuova Zelanda
const ZONES = {};
for (const z of list(
  "UTC:0|GMT:0|Etc/UTC:0|Etc/GMT:0|Europe/London,Dublin,Lisbon:0E|Atlantic/Reykjavik:0|Europe/Rome,Paris,Berlin,Madrid,Vienna,Zurich,Amsterdam,Brussels,Stockholm,Oslo,Copenhagen,Prague,Warsaw,Budapest,Belgrade,Zagreb,Ljubljana,Malta,Monaco,Luxembourg,San_Marino,Vatican:60E|Europe/Athens,Helsinki,Kiev,Kyiv,Bucharest,Sofia,Riga,Tallinn,Vilnius:120E|Europe/Istanbul,Moscow,Minsk:180|America/New_York,Toronto,Detroit:-300U|America/Chicago,Winnipeg:-360U|America/Denver,Edmonton:-420U|America/Phoenix:-420|America/Los_Angeles,Vancouver:-480U|America/Anchorage:-540U|America/Halifax:-240U|America/Mexico_City:-360|America/Bogota,Lima:-300|America/Caracas:-240|America/Sao_Paulo,Buenos_Aires,Argentina/Buenos_Aires,Santiago:-180|Pacific/Honolulu:-600|Asia/Tokyo,Seoul:540|Asia/Shanghai,Hong_Kong,Singapore,Taipei,Manila:480|Australia/Perth:480|Asia/Bangkok,Jakarta,Ho_Chi_Minh,Saigon:420|Asia/Dhaka:360|Asia/Kolkata,Calcutta:330|Asia/Karachi,Tashkent:300|Asia/Dubai:240|Asia/Tehran:210|Asia/Riyadh,Baghdad:180|Asia/Jerusalem:120E|Africa/Cairo,Johannesburg:120|Africa/Lagos,Algiers,Casablanca:60|Africa/Nairobi:180|Australia/Sydney,Melbourne,Hobart:600A|Australia/Brisbane:600|Australia/Adelaide:570A|Pacific/Auckland:720N",
)) {
  const [names, rule] = z.split(":"), i = names.indexOf("/"), area = names.slice(0, i + 1);
  for (const n of names.slice(i + 1).split(",")) ZONES[(area + n).toLowerCase()] = { name: area + n, off: parseInt(rule), dst: rule.replace(/[-\d]/g, "") };
}
// l'`n`-esima domenica del mese (dalla fine se negativa), in millisecondi
const sunday = (y, m, n) => {
  const d = new Date(Date.UTC(y, n < 0 ? m + 1 : m, n < 0 ? 0 : 1)), w = d.getUTCDay();
  return +d + (n < 0 ? -w : ((7 - w) % 7) + (n - 1) * 7) * 864e5;
};
const offset = (z, t) => {
  const y = new Date(t).getUTCFullYear(), H = 36e5, std = z.off * 6e4;
  const on =
    z.dst === "E" ? t >= sunday(y, 2, -1) + H && t < sunday(y, 9, -1) + H :
    z.dst === "U" ? t >= sunday(y, 2, 2) + 2 * H - std && t < sunday(y, 10, 1) + H - std :
    z.dst === "A" ? t < sunday(y, 3, 1) + 2 * H - std || t >= sunday(y, 9, 1) + 2 * H - std :
    z.dst === "N" ? t < sunday(y, 3, 1) + 2 * H - std || t >= sunday(y, 8, -1) + 2 * H - std : false;
  return z.off + (on ? 60 : 0);
};
const HERE = { name: "", dst: "", off: 0, here: true };
const here = () => {
  const m = tz();
  return m === 0 ? "UTC" : m === 60 || m === 120 ? "Europe/Rome" : `Etc/GMT${m > 0 ? "-" : "+"}${Math.abs(m) / 60}`;
};
const zone = (n) => {
  if (n === undefined) return HERE;
  const s = `${n}`, z = ZONES[s.toLowerCase()], m = /^([+-])(\d\d):?(\d\d)?$/.exec(s), e = /^Etc\/GMT([+-])(\d+)$/i.exec(s);
  if (z) return z;
  if (m) return { name: s, off: (m[1] === "-" ? -1 : 1) * (+m[2] * 60 + +(m[3] ?? 0)), dst: "" };
  if (e) return { name: s, off: (e[1] === "-" ? 60 : -60) * +e[2], dst: "" };
  if (/^[a-z]+(\/[a-z_+-]+)+$/i.test(s)) return { name: s, off: 0, dst: "" };
  throw new R(`Invalid time zone specified: ${s}`);
};
const zoneName = (z, off, long) => {
  const us = z.dst === "U" ? ["AST", "EST", "CST", "MST", "PST", "AKST"][-z.off / 60 - 4] : undefined;
  if (us) return off === z.off ? us : us.replace("ST", "DT");
  if (!off) return long && !z.here ? "Coordinated Universal Time" : "UTC";
  const m = Math.abs(off) % 60;
  return `GMT${off < 0 ? "-" : "+"}${Math.floor(Math.abs(off) / 60)}${m ? ":" + m : ""}`;
};
const FIELDS = ["weekday", "era", "year", "month", "day", "dayPeriod", "hour", "minute", "second", "fractionalSecondDigits", "timeZoneName"];
const STYLES = { full: { weekday: "long", year: "numeric", month: "long", day: "numeric" }, long: { year: "numeric", month: "long", day: "numeric" }, medium: { year: "numeric", month: "short", day: "numeric" }, short: { year: "2-digit", month: "numeric", day: "numeric" } };
const two = ["2-digit", "numeric"], three = ["narrow", "short", "long"];
const dateSetup = (l, o, need) => {
  o = opts(o);
  const L = words(l), f = { locale: l, L, z: zone(o.timeZone), L12: undefined }, w = {};
  w.weekday = option(o, "weekday", three);
  w.era = option(o, "era", three);
  w.year = option(o, "year", two);
  w.month = option(o, "month", [...two, ...three]);
  w.day = option(o, "day", two);
  w.dayPeriod = option(o, "dayPeriod", three);
  w.hour = option(o, "hour", two);
  w.minute = option(o, "minute", two);
  w.second = option(o, "second", two);
  w.fractionalSecondDigits = num(o, "fractionalSecondDigits", 1, 3);
  w.timeZoneName = option(o, "timeZoneName", ["short", "long", "shortOffset", "longOffset", "shortGeneric", "longGeneric"]);
  const h12 = o.hour12, hc = option(o, "hourCycle", ["h11", "h12", "h23", "h24"]), ds = option(o, "dateStyle", O.keys(STYLES)), ts = option(o, "timeStyle", O.keys(STYLES));
  f.h12 = h12 !== undefined ? !!h12 : hc ? hc === "h12" || hc === "h11" : !!L.h12;
  if (ds || ts) {
    for (const k of FIELDS) if (w[k] !== undefined) throw new T(`Can't set option ${k} when ${ds ? "dateStyle" : "timeStyle"} is used`);
    if (ds) O.assign(w, STYLES[ds]);
    if (ds === "medium" && L === LANG.de) O.assign(w, { month: "2-digit", day: "2-digit" });
    if (ds === "short" && L === LANG.de) O.assign(w, { month: "2-digit", day: "2-digit" });
    if (ds === "short" && (L === LANG.fr || L === LANG.pt)) w.year = "numeric";
    if (ts) O.assign(w, { hour: "numeric", minute: "2-digit", second: ts === "short" ? undefined : "2-digit", timeZoneName: ts === "full" ? "long" : ts === "long" ? "short" : undefined });
    f.long = ds === "full" || ds === "long";
    f.ds = ds;
    f.ts = ts;
  } else {
    const d = w.weekday || w.year || w.month || w.day, t = w.hour || w.minute || w.second || w.fractionalSecondDigits || w.dayPeriod;
    if ((need !== "t" && !d && !(need !== "d" && t)) || (need === "d" && !d)) O.assign(w, { year: "numeric", month: "numeric", day: "numeric" });
    if ((need === "dt" && !d && !t) || (need === "t" && !t)) O.assign(w, { hour: "numeric", minute: "2-digit", second: "2-digit" });
    f.long = w.month === "long";
  }
  f.w = w;
  return f;
};
const dateParts = (f, t) => {
  if (t !== t) throw new R("Invalid time value");
  const { L, w, z } = f, off = z.here ? tz() : offset(z, t), d = new Date(t + off * 6e4), p = [];
  const lit = (value) => value && p.length && p.push({ type: "literal", value });
  const n2 = (n, on) => (on ? `${n}`.padStart(2, "0") : `${n}`);
  const text = w.month === "long" || w.month === "short" || w.month === "narrow", M = d.getUTCMonth(), Y = d.getUTCFullYear();
  if (w.weekday) p.push({ type: "weekday", value: w.weekday === "long" ? list(L.days)[d.getUTCDay()] : w.weekday === "short" ? list(L.day)[d.getUTCDay()] + (L === LANG.de && w.month ? "." : "") : list(L.days)[d.getUTCDay()][0].toUpperCase() });
  // de, it, es: con il mese in cifre giorno e mese hanno spesso due cifre
  const pad = L.pad && !text && w.month && (w.day || w.year), year = w.year && { type: "year", value: w.year === "2-digit" ? n2(Y % 100, true) : `${Y}` };
  const day = w.day && { type: "day", value: n2(d.getUTCDate(), w.day === "2-digit" || pad) };
  const month = w.month && { type: "month", value: text ? (w.month === "long" ? list(L.months)[M] : w.month === "short" ? list(L.mon)[M] : list(L.months)[M][0].toUpperCase()) : n2(M + 1, w.month === "2-digit" || pad) };
  const date = !!(day || month || year);
  if (w.weekday && date) lit(day || month ? (L.order === "mdy" && !month ? " " : month || L === LANG.de ? L.wd : " ") : " ");
  const start = p.length, of = w.month === "long" ? L.of : " ", yof = w.month === "long" ? L.yof : " ";
  if (text) {
    if (L.order === "mdy") {
      p.push(month);
      if (day) p.push({ type: "literal", value: " " }, day);
      if (year) p.push({ type: "literal", value: day ? ", " : " " }, year);
    } else {
      if (day) p.push(day, { type: "literal", value: L.dot + of });
      p.push(month);
      if (year) p.push({ type: "literal", value: yof }, year);
    }
  } else {
    const sep = L === LANG.de && !day ? "/" : L.sep;
    for (const x of L.order === "mdy" ? [month, day, year] : [day, month, year]) {
      if (!x) continue;
      if (p.length > start) p.push({ type: "literal", value: sep });
      p.push(x);
    }
    if (L === LANG.de && day && !year) p.push({ type: "literal", value: "." });
  }
  if (w.hour || w.minute || w.second || w.fractionalSecondDigits) {
    if (p.length) lit(date ? (f.long && (!f.ds || L !== LANG.es) ? (L === LANG.es ? " a las " : L.at) : text ? ", " : L.on) : L === LANG.en || L === LANG.fr ? " " : ", ");
    const H = d.getUTCHours(), q = [];
    if (w.hour) q.push({ type: "hour", value: n2(f.h12 ? H % 12 || 12 : H, w.hour === "2-digit" || !f.h12) });
    if (w.minute) q.push({ type: "minute", value: n2(d.getUTCMinutes(), w.hour || w.second || w.minute === "2-digit") });
    if (w.second) q.push({ type: "second", value: n2(d.getUTCSeconds(), w.minute || w.second === "2-digit") });
    for (let i = 0; i < q.length; i++) {
      if (i) p.push({ type: "literal", value: ":" });
      p.push(q[i]);
    }
    if (w.fractionalSecondDigits) p.push({ type: "literal", value: L.dec }, { type: "fractionalSecond", value: `${d.getUTCMilliseconds()}`.padStart(3, "0").slice(0, w.fractionalSecondDigits) });
    if (w.hour && f.h12) p.push({ type: "literal", value: " " }, { type: "dayPeriod", value: H < 12 ? "AM" : "PM" });
    else if (w.hour && !w.minute && (L === LANG.de || L === LANG.fr)) p.push({ type: "literal", value: L === LANG.de ? " Uhr" : " h" });
  }
  if (w.timeZoneName) {
    lit(w.hour ? " " : ", ");
    p.push({ type: "timeZoneName", value: zoneName(z, off, w.timeZoneName === "long") });
  }
  return p;
};
const timeOf = (x) => {
  if (x === undefined) return Math.floor(now());
  const t = +x;
  if (!(Math.abs(t) <= 864e13)) throw new R("Invalid time value");
  return Math.trunc(t);
};

// ── Le classi ───────────────────────────────────────────────────────────────────────────────────

const Intl = {}, slots = new WeakMap(), get = WeakMap.prototype.get, set = WeakMap.prototype.set;
const slot = (o, name) => {
  const s = $call(get, slots, o);
  if (!s || s.kind !== name) throw new T(`Method Intl.${name} called on incompatible receiver ${show(o)}`);
  return s;
};
// un formato: si costruisce anche senza `new`; `format` è legata al suo oggetto
const make = (name, init, methods, free) => {
  const C = ctor({ [name]: function (l, o) {
    if (new.target === undefined && !free) throw new T(`Constructor Intl.${name} requires 'new'`);
    const s = init(pick(l), o), self = new.target === undefined || this === undefined ? O.create(C.prototype) : this;
    s.kind = name;
    $call(set, slots, self, s);
    return self;
  } }[name]);
  def(C, { supportedLocalesOf: (l) => canonical(l).filter((x) => LANG[x.split("-")[0]]) });
  def(C.prototype, methods);
  O.defineProperty(C.prototype, Symbol.toStringTag, { value: `Intl.${name}`, configurable: true });
  O.defineProperty(C, "length", { value: 0, configurable: true });
  def(Intl, { [name]: C });
  return C;
};
const bound = (name, key, run) => ({ get [key]() {
  const s = slot(this, name);
  return (s.bound ??= [run(s)][0]);
} });
const range = (a, b) => (join(a) === join(b) ? a : [...a, { type: "literal", value: " – " }, ...b]);

const NF = make("NumberFormat", setup, {
  formatToParts(x) {
    return numParts(slot(this, "NumberFormat"), numeric(x));
  },
  formatRange(a, b) {
    const s = slot(this, "NumberFormat");
    return join(range(numParts(s, numeric(a)), numParts(s, numeric(b))));
  },
  formatRangeToParts(a, b) {
    const s = slot(this, "NumberFormat");
    return range(numParts(s, numeric(a)), numParts(s, numeric(b)));
  },
  resolvedOptions() {
    const s = slot(this, "NumberFormat"), r = { locale: s.locale, numberingSystem: "latn", style: s.style };
    if (s.style === "currency") O.assign(r, { currency: s.currency, currencyDisplay: s.display, currencySign: s.account ? "accounting" : "standard" });
    if (s.style === "unit") O.assign(r, { unit: s.unit, unitDisplay: s.wide });
    O.assign(r, { minimumIntegerDigits: s.int }, s.sig ? { minimumSignificantDigits: s.sig[0], maximumSignificantDigits: s.sig[1] } : { minimumFractionDigits: s.lo, maximumFractionDigits: s.hi });
    return O.assign(r, { useGrouping: s.group, notation: s.notation, signDisplay: s.sign, roundingIncrement: 1, roundingMode: "halfExpand", roundingPriority: "auto", trailingZeroDisplay: "auto" });
  },
}, true);
def(NF.prototype, bound("NumberFormat", "format", (s) => (x) => join(numParts(s, numeric(x)))));

const DF = make("DateTimeFormat", (l, o) => dateSetup(l, o, "dd"), {
  formatToParts(x) {
    return dateParts(slot(this, "DateTimeFormat"), timeOf(x));
  },
  formatRange(a, b) {
    const s = slot(this, "DateTimeFormat");
    return join(range(dateParts(s, timeOf(a)), dateParts(s, timeOf(b))));
  },
  formatRangeToParts(a, b) {
    const s = slot(this, "DateTimeFormat");
    return range(dateParts(s, timeOf(a)), dateParts(s, timeOf(b)));
  },
  resolvedOptions() {
    const s = slot(this, "DateTimeFormat"), r = { locale: s.locale, calendar: "gregory", numberingSystem: "latn", timeZone: s.z.here ? here() : s.z.name };
    if (s.w.hour) O.assign(r, { hourCycle: s.h12 ? "h12" : "h23", hour12: s.h12 });
    if (s.ds || s.ts) {
      if (s.ds) r.dateStyle = s.ds;
      if (s.ts) r.timeStyle = s.ts;
    } else for (const k of FIELDS) if (s.w[k] !== undefined) r[k] = s.w[k];
    return r;
  },
}, true);
def(DF.prototype, bound("DateTimeFormat", "format", (s) => (x) => join(dateParts(s, timeOf(x)))));

const NAMES = list("second|minute|hour|day|week|month|quarter|year");
const relative = (s, v, unit) => {
  v = +v;
  if (!Number.isFinite(v)) throw new R("Invalid time value");
  const i = NAMES.indexOf(`${unit}`.replace(/s$/, ""));
  if (i < 0) throw new R(`Invalid unit argument for format() '${unit}'`);
  const { L } = s;
  // in `auto` ogni unità ha quattro posti: -1, 0, 1 e uno di scarto (per i giorni ci stanno anche -2 e 2)
  if (s.auto && Number.isInteger(v) && Math.abs(v) <= (i === 3 ? 2 : 1)) {
    const word = list(L.auto)[i * 4 + 1 + v];
    if (word) return [{ type: "literal", value: word }];
  }
  const n = numParts(s.n, Math.abs(v)), tight = s.style === "narrow" && L.tight, w = list(tight || (s.style === "long" ? L.long : L.short))[i * 2 + (plural(L, Math.abs(v)) === "one" ? 0 : 1)], [a, b] = (v < 0 || Object.is(v, -0) ? L.ago : L.in).split("#");
  return [...(a ? [{ type: "literal", value: a }] : []), ...n.map((x) => ({ ...x, unit: NAMES[i] })), { type: "literal", value: `${tight ? "" : " "}${w}${b}` }];
};
make("RelativeTimeFormat", (locale, o) => {
  o = opts(o);
  return { locale, L: words(locale), n: setup(locale), auto: option(o, "numeric", ["always", "auto"], "always") === "auto", style: option(o, "style", ["long", "short", "narrow"], "long") };
}, {
  format(v, unit) {
    return join(relative(slot(this, "RelativeTimeFormat"), v, unit));
  },
  formatToParts(v, unit) {
    return relative(slot(this, "RelativeTimeFormat"), v, unit);
  },
  resolvedOptions() {
    const s = slot(this, "RelativeTimeFormat");
    return { locale: s.locale, style: s.style, numeric: s.auto ? "auto" : "always", numberingSystem: "latn" };
  },
});

const plural = (L, n) => (L === LANG.fr || L === LANG.pt ? (n >= 0 && n < 2 ? "one" : "other") : n === 1 ? "one" : "other");
const ordinal = (L, n) => {
  const a = n % 10, b = n % 100;
  if (L === LANG.en) return a === 1 && b !== 11 ? "one" : a === 2 && b !== 12 ? "two" : a === 3 && b !== 13 ? "few" : "other";
  if (L === LANG.it) return [8, 11, 80, 800].includes(n) ? "many" : "other";
  return L === LANG.fr && n === 1 ? "one" : "other";
};
make("PluralRules", (locale, o) => {
  o = opts(o);
  return { locale, L: words(locale), type: option(o, "type", ["cardinal", "ordinal"], "cardinal"), n: setup(locale, o) };
}, {
  select(n) {
    const s = slot(this, "PluralRules");
    n = Math.abs(+n);
    return (s.type === "ordinal" ? ordinal : plural)(s.L, n);
  },
  selectRange(a, b) {
    slot(this, "PluralRules");
    return this.select(b);
  },
  resolvedOptions() {
    const s = slot(this, "PluralRules");
    return { locale: s.locale, type: s.type, minimumIntegerDigits: s.n.int, minimumFractionDigits: s.n.lo, maximumFractionDigits: s.n.hi, pluralCategories: s.type === "ordinal" && s.L === LANG.en ? ["few", "one", "two", "other"] : ["one", "other"] };
  },
});

const items = (s, v) => {
  const a = [];
  for (const x of v) {
    if (typeof x !== "string") throw new T(`Iterable yielded ${show(x)} which is not a string`);
    a.push(x);
  }
  const p = [], w = s.type === "unit" ? "" : s.type === "disjunction" ? s.L.or : s.L.and;
  for (const [i, value] of a.entries()) {
    if (i) p.push({ type: "literal", value: i < a.length - 1 || !w ? (s.type === "unit" && s.style === "narrow" ? " " : ", ") : `${s.L.oxford && a.length > 2 ? "," : ""} ${w} ` });
    p.push({ type: "element", value });
  }
  return p;
};
make("ListFormat", (locale, o) => {
  o = opts(o);
  return { locale, L: words(locale), type: option(o, "type", ["conjunction", "disjunction", "unit"], "conjunction"), style: option(o, "style", ["long", "short", "narrow"], "long") };
}, {
  format(v) {
    return join(items(slot(this, "ListFormat"), v));
  },
  formatToParts(v) {
    return items(slot(this, "ListFormat"), v);
  },
  resolvedOptions() {
    const s = slot(this, "ListFormat");
    return { locale: s.locale, type: s.type, style: s.style };
  },
});

const plain = (s) => s.normalize("NFD").replace(/\p{M}/gu, "");
const compare = (s, a, b) => {
  a = `${a}`;
  b = `${b}`;
  if (s.base === "base" || s.base === "case") [a, b] = [plain(a), plain(b)];
  if (s.base === "base" || s.base === "accent") [a, b] = [a.toLowerCase(), b.toLowerCase()];
  if (!s.numeric) return a.localeCompare(b);
  const re = /\d+|\D+/g, x = a.match(re) ?? [], y = b.match(re) ?? [];
  for (let i = 0; i < x.length && i < y.length; i++) {
    const n = /^\d/.test(x[i]) && /^\d/.test(y[i]) ? Math.sign(x[i] - y[i]) : x[i].localeCompare(y[i]);
    if (n) return n;
  }
  return Math.sign(x.length - y.length);
};
const Coll = make("Collator", (locale, o) => {
  o = opts(o);
  return { locale, numeric: o.numeric === undefined ? /-u-.*kn/.test(locale) : !!o.numeric, base: option(o, "sensitivity", ["base", "accent", "case", "variant"], "variant"), usage: option(o, "usage", ["sort", "search"], "sort") };
}, {
  resolvedOptions() {
    const s = slot(this, "Collator");
    return { locale: s.locale, usage: s.usage, sensitivity: s.base, ignorePunctuation: false, collation: "default", numeric: s.numeric, caseFirst: "false" };
  },
}, true);
def(Coll.prototype, bound("Collator", "compare", (s) => (a, b) => compare(s, a, b)));

const CUTS = { grapheme: /\r\n|\p{RI}\p{RI}|\p{Emoji}(\p{EMod}|\ufe0f\u20e3?)?(\u200d\p{Emoji}(\p{EMod}|\ufe0f)?)*[\u{e0020}-\u{e007f}]*\p{M}*|\P{M}[\p{M}\u200d]*|\p{M}+/gu, word: /[\p{L}\p{N}_\p{M}]+(['’.][\p{L}\p{N}_\p{M}]+)*|\s+|[^\p{L}\p{N}\s]/gu, sentence: /[^.!?]+[.!?]*\s*|[.!?]+\s*/gu };
make("Segmenter", (locale, o) => ({ locale, by: option(opts(o), "granularity", O.keys(CUTS), "grapheme") }), {
  segment(input) {
    const { by } = slot(this, "Segmenter");
    input = `${input}`;
    const all = function* () {
      for (const m of input.matchAll(CUTS[by])) {
        const r = { segment: m[0], index: m.index, input };
        if (by === "word") r.isWordLike = /[\p{L}\p{N}]/u.test(m[0]);
        yield r;
      }
    };
    return { [Symbol.iterator]: all, containing: (i = 0) => [...all()].find((s) => i >= s.index && i < s.index + s.segment.length) };
  },
  resolvedOptions() {
    const s = slot(this, "Segmenter");
    return { locale: s.locale, granularity: s.by };
  },
});

make("DisplayNames", (locale, o) => {
  o = opts(o);
  if (o.type === undefined) throw new T("Required option \"type\" must not be undefined");
  return { locale, type: option(o, "type", ["language", "region", "script", "currency", "calendar", "dateTimeField"]), fallback: option(o, "fallback", ["code", "none"], "code"), style: option(o, "style", ["long", "short", "narrow"], "long") };
}, {
  of(code) {
    const s = slot(this, "DisplayNames");
    return s.fallback === "code" ? `${code}` : undefined;
  },
  resolvedOptions() {
    const { kind, ...s } = slot(this, "DisplayNames");
    return s;
  },
});

class Locale {
  #s;
  #o;
  constructor(l, o) {
    if (typeof l !== "string" && (typeof l !== "object" || l === null)) throw new T("First argument to Intl.Locale constructor can't be empty or missing");
    this.#s = canonical(`${l}`)[0];
    this.#o = { ...opts(o) };
  }
  get baseName() {
    const p = this.#s.split("-u-")[0].split("-"), { language, script, region } = this.#o;
    const s = script ?? (p[1]?.length === 4 ? p[1] : undefined), r = region ?? p.slice(1).find((x) => x.length === 2 || /^\d{3}$/.test(x));
    return [language ?? p[0], s, r].filter(Boolean).join("-");
  }
  get language() {
    return this.baseName.split("-")[0];
  }
  get script() {
    return this.baseName.split("-").find((x) => x.length === 4);
  }
  get region() {
    return this.baseName.split("-").slice(1).find((x) => x.length < 4);
  }
  get calendar() {
    return this.#o.calendar;
  }
  get hourCycle() {
    return this.#o.hourCycle;
  }
  get numberingSystem() {
    return this.#o.numberingSystem;
  }
  maximize() {
    return this;
  }
  minimize() {
    return this;
  }
  getTextInfo() {
    return { direction: /^(ar|he|fa|ur)/.test(this.#s) ? "rtl" : "ltr" };
  }
  toString() {
    return this.baseName;
  }
}
O.defineProperty(Locale.prototype, Symbol.toStringTag, { value: "Intl.Locale", configurable: true });
def(Intl, {
  Locale,
  getCanonicalLocales: (l) => canonical(l),
  supportedValuesOf(k) {
    const v = { calendar: ["gregory"], collation: ["default"], numberingSystem: ["latn"], currency: list(LANG.en.money).map((x) => x.slice(0, 3)).sort(), timeZone: O.values(ZONES).map((z) => z.name).sort(), unit: O.keys(UNITS).sort() }[`${k}`];
    if (!v) throw new R(`Invalid key : ${k}`);
    return v;
  },
});
O.defineProperty(Intl, Symbol.toStringTag, { value: "Intl", configurable: true });

return {
  Intl,
  number: (x, l, o) => join(numParts(setup(pick(l), o), x)),
  date: (t, l, o, need) => {
    const f = dateSetup(pick(l), o, need);
    return t !== t ? "Invalid Date" : join(dateParts(f, t));
  },
};
})
