//! Emoji, kaomoji and symbols, searchable together. Emoji the installed emoji font
//! can't draw are hidden, so the panel never shows empty boxes.
use std::collections::HashSet;
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Emoji,
    Kaomoji,
    Symbol,
}

pub struct Entry {
    pub text: &'static str,
    pub kind: Kind,
    /// Lower-case search words.
    pub keywords: String,
    /// Group index within its kind (emoji group, symbol category, ...).
    pub group: usize,
    pub emoji: Option<&'static emojis::Emoji>,
}

impl Entry {
    /// The text to insert, with the chosen skin tone (1..=5) where the emoji supports one.
    pub fn with_tone(&self, tone: u8) -> &'static str {
        const TONES: [emojis::SkinTone; 5] = [
            emojis::SkinTone::Light,
            emojis::SkinTone::MediumLight,
            emojis::SkinTone::Medium,
            emojis::SkinTone::MediumDark,
            emojis::SkinTone::Dark,
        ];
        match (self.emoji, tone) {
            (Some(e), 1..=5) => e.with_skin_tone(TONES[tone as usize - 1]).map(|e| e.as_str()).unwrap_or(self.text),
            _ => self.text,
        }
    }

    /// Every query word must start one of the keywords ("cat" finds "cat face", not "application").
    pub fn matches(&self, words: &[String]) -> bool {
        words.iter().all(|w| self.keywords.split_whitespace().any(|k| k.starts_with(w.as_str())) || self.text == w)
    }
}

/// (icon, German, English)
pub const EMOJI_GROUPS: [(&str, &str, &str); 9] = [
    ("😀", "Smileys", "Smileys"),
    ("👋", "Menschen", "People"),
    ("🐱", "Tiere & Natur", "Animals & nature"),
    ("🍕", "Essen", "Food"),
    ("✈️", "Reisen", "Travel"),
    ("⚽", "Aktivitäten", "Activities"),
    ("💡", "Objekte", "Objects"),
    ("❤️", "Symbole", "Symbols"),
    ("🏁", "Flaggen", "Flags"),
];

pub const SYMBOL_GROUPS: [(&str, &str); 7] =
    [("Satzzeichen", "Punctuation"), ("Währung", "Currency"), ("Pfeile", "Arrows"), ("Mathe", "Math"), ("Latein", "Latin"), ("Griechisch", "Greek"), ("Sonstige", "Other")];
pub const KAOMOJI_GROUPS: [(&str, &str); 6] =
    [("Fröhlich", "Happy"), ("Liebe", "Love"), ("Traurig", "Sad"), ("Wütend", "Angry"), ("Tiere", "Animals"), ("Sonstige", "Other")];

/// "symbol keywords" per line, grouped by blank-line separated blocks matching SYMBOL_GROUPS.
const SYMBOLS: &str = "\
… ellipsis auslassung dots
– en dash gedankenstrich
— em dash
« guillemet left quote anführung
» guillemet right quote
„ low quote anführungszeichen
“ quote left
” quote right
‚ single low quote
‘ single quote left
’ apostrophe single quote right
• bullet punkt aufzählung
· middle dot
¿ inverted question
¡ inverted exclamation
§ section paragraph
¶ pilcrow absatz
† dagger kreuz
‡ double dagger
※ reference mark
‰ per mille promille
′ prime minute
″ double prime second

€ euro currency währung
$ dollar
£ pound pfund
¥ yen yuan
₹ rupee
₽ ruble rubel
₩ won
₺ lira
₿ bitcoin
¢ cent
₣ franc
₴ hryvnia

→ arrow right pfeil rechts
← arrow left pfeil links
↑ arrow up pfeil hoch
↓ arrow down pfeil runter
↔ arrow left right
↕ arrow up down
⇒ double arrow right implies
⇐ double arrow left
⇔ double arrow iff equivalent
↩ return arrow
↪ hook arrow
⟶ long arrow right
↗ arrow up right
↘ arrow down right
↙ arrow down left
↖ arrow up left
➜ heavy arrow right
⤴ arrow curve up
⤵ arrow curve down

± plus minus
× times multiply mal
÷ divide geteilt
≠ not equal ungleich
≈ approx almost ungefähr
≤ less equal kleiner gleich
≥ greater equal größer gleich
∞ infinity unendlich
√ square root wurzel
∑ sum summe sigma
∏ product produkt
∫ integral
∂ partial
∆ delta increment
∇ nabla
∈ element of
∉ not element
∩ intersection schnitt
∪ union vereinigung
⊂ subset teilmenge
⊆ subset equal
∅ empty set leere menge
∀ for all
∃ exists
¬ not nicht
∧ and und
∨ or oder
° degree grad
µ micro mikro
‰ permille
½ half halb
⅓ third drittel
¼ quarter viertel
¾ three quarters
² squared hoch zwei
³ cubed hoch drei
¹ superscript one
⁰ superscript zero
₀ subscript zero
₁ subscript one
₂ subscript two
π pi

é e acute
è e grave
ê e circumflex
ë e diaeresis
á a acute
à a grave
â a circumflex
å a ring
æ ae ligature
ç c cedilla
í i acute
ñ n tilde
ó o acute
ô o circumflex
ø o slash
œ oe ligature
ú u acute
ù u grave
û u circumflex
ß sharp s eszett
ä a umlaut
ö o umlaut
ü u umlaut
Ä a umlaut capital
Ö o umlaut capital
Ü u umlaut capital
ẞ capital sharp s
č c caron
š s caron
ž z caron
ł l stroke
ğ g breve
ı dotless i

α alpha
β beta
γ gamma
δ delta
ε epsilon
ζ zeta
η eta
θ theta
λ lambda
μ mu
ξ xi
ρ rho
σ sigma
τ tau
φ phi
χ chi
ψ psi
ω omega
Ω omega capital ohm
Δ delta capital
Σ sigma capital
Φ phi capital
Ψ psi capital
Λ lambda capital
Γ gamma capital
Θ theta capital

© copyright
® registered
™ trademark
℃ celsius
℉ fahrenheit
№ numero number nummer
✓ check mark haken
✔ heavy check
✗ cross mark kreuz
✘ heavy cross
★ star stern
☆ star outline
♥ heart herz
♦ diamond karo
♣ club kreuz
♠ spade pik
♪ music note
♫ music notes
☀ sun sonne
☁ cloud wolke
☂ umbrella schirm
☎ phone telefon
✉ envelope mail brief
✂ scissors schere
⌘ command
⌥ option
⇧ shift
⌫ backspace
⏎ enter return
␣ space leerzeichen
■ square quadrat
□ square outline
▲ triangle up dreieck
▼ triangle down
● circle kreis
○ circle outline
◆ diamond raute
◇ diamond outline
";

/// "kaomoji|keywords" per line, blocks match KAOMOJI_GROUPS.
const KAOMOJI: &str = "\
(＾▽＾)|happy smile froh
(◕‿◕)|happy smile cute
(≧▽≦)|happy excited
ヽ(•‿•)ノ|happy cheer yay
(*^‿^*)|happy blush
＼(＾▽＾)／|happy celebrate party
(ﾉ◕ヮ◕)ﾉ*:･ﾟ✧|happy magic sparkle party
(•̀ᴗ•́)و|determined yes fight
(^_^)v|peace victory
(✿◠‿◠)|happy flower cute
٩(◕‿◕)۶|happy dance

(♥ω♥)|love heart liebe
(´｡• ᵕ •｡`) ♡|love cute heart
(づ｡◕‿‿◕｡)づ|hug love umarmung
(っ˘з(˘⌣˘ )|kiss love kuss
(≧◡≦) ♡|love happy
♡(ˆ⌣ˆԅ)|love heart
(*˘︶˘*).｡*♡|love dreamy

(╥﹏╥)|sad cry traurig weinen
(ಥ﹏ಥ)|sad cry
(;´༎ຶД༎ຶ`)|cry sob
(｡•́︿•̀｡)|sad pout
(´；ω；`)|sad tears
(T_T)|cry sad
(._.)|sad awkward

(╯°□°）╯︵ ┻━┻|angry table flip wütend tisch
(ノಠ益ಠ)ノ彡┻━┻|angry rage table flip
┬─┬ノ( º _ ºノ)|table put back calm
(ಠ_ಠ)|disapproval look stare
(¬_¬)|annoyed side eye
(╬ Ò﹏Ó)|angry mad
ლ(ಠ益ಠლ)|angry why

(=^･ω･^=)|cat katze
ฅ^•ﻌ•^ฅ|cat paws katze
ʕ•ᴥ•ʔ|bear bär
ʕ •̀ ω •́ ʔ|bear
(•ㅅ•)|bunny hase
∪･ω･∪|dog hund
＼(ﾟｰﾟ＼)|penguin dance

¯\\_(ツ)_/¯|shrug egal whatever
( ͡° ͜ʖ ͡°)|lenny face smirk
(☞ﾟヮﾟ)☞|point you
(⌐■_■)|cool sunglasses deal
ᕦ(ò_óˇ)ᕤ|strong flex muscle stark
(¬‿¬)|smirk sly
(°ロ°) !|surprised shock
(⊙_⊙)|shock stare
(-_-) zzZ|sleep schlafen tired
(っ˘ڡ˘ς)|yummy food lecker
";

pub struct Catalog {
    pub entries: Vec<Entry>,
    /// Family of the system emoji font, used explicitly so text fonts with monochrome
    /// emoji glyphs (DejaVu, ...) don't win the fallback.
    pub emoji_font: Option<&'static str>,
}

static CATALOG: OnceLock<Catalog> = OnceLock::new();

pub fn get() -> &'static Catalog {
    CATALOG.get_or_init(build)
}

/// Builds the catalogue off the UI thread so the first panel opens instantly.
pub fn preload() {
    std::thread::spawn(|| {
        get();
    });
}

fn parse_blocks(src: &'static str, sep: char, kind: Kind, out: &mut Vec<Entry>) {
    for (group, block) in src.split("\n\n").enumerate() {
        for line in block.lines().filter(|l| !l.trim().is_empty()) {
            let (text, kw) = line.split_once(sep).unwrap_or((line, ""));
            out.push(Entry { text, kind, keywords: kw.to_lowercase(), group, emoji: None });
        }
    }
}

fn build() -> Catalog {
    let cov = Coverage::detect();
    let emoji_font = cov.family.clone().map(|f| &*Box::leak(f.into_boxed_str()));
    let mut entries = Vec::with_capacity(2200);
    for e in emojis::iter() {
        let group = emojis::Group::iter().position(|g| g == e.group()).unwrap_or(0);
        if !cov.can_draw(e, group) {
            continue;
        }
        let mut keywords = e.name().to_lowercase();
        for s in e.shortcodes() {
            keywords.push(' ');
            keywords.push_str(&s.replace('_', " "));
        }
        entries.push(Entry { text: e.as_str(), kind: Kind::Emoji, keywords, group, emoji: Some(e) });
    }
    parse_blocks(KAOMOJI, '|', Kind::Kaomoji, &mut entries);
    parse_blocks(SYMBOLS, ' ', Kind::Symbol, &mut entries);
    Catalog { entries, emoji_font }
}

/// Which emoji the system emoji font can render.
struct Coverage {
    codepoints: HashSet<u32>,
    max_version: (u32, u32),
    flags: bool,
    family: Option<String>,
}

impl Coverage {
    fn detect() -> Self {
        const FAMILIES: [&str; 6] = ["Noto Color Emoji", "Segoe UI Emoji", "Twemoji", "JoyPixels", "Apple Color Emoji", "Noto Emoji"];
        let mut db = fontdb::Database::new();
        db.load_system_fonts();
        let mut codepoints = HashSet::new();
        let mut family = None;
        for face in db.faces() {
            let Some(name) = face.families.iter().map(|(n, _)| n.as_str()).find(|n| FAMILIES.contains(n)) else { continue };
            family.get_or_insert(name.to_string());
            db.with_face_data(face.id, |data, index| {
                if let Ok(f) = ttf_parser::Face::parse(data, index) {
                    for sub in f.tables().cmap.into_iter().flat_map(|c| c.subtables) {
                        if sub.is_unicode() {
                            sub.codepoints(|cp| {
                                codepoints.insert(cp);
                            });
                        }
                    }
                }
            });
        }
        // Newest single-codepoint emoji per Unicode version: the newest one present
        // tells us how up to date the font is (ZWJ sequences of that version included).
        const PROBES: [((u32, u32), u32); 5] =
            [((16, 0), 0x1FAE9), ((15, 1), 0x1FAE8), ((15, 0), 0x1FAE8), ((14, 0), 0x1FAE0), ((13, 0), 0x1F972)];
        let max_version = if codepoints.is_empty() {
            (u32::MAX, 0) // no emoji font found: can't tell, show everything
        } else {
            PROBES.iter().find(|(_, cp)| codepoints.contains(cp)).map(|(v, _)| *v).unwrap_or((12, 1))
        };
        // Windows' Segoe UI Emoji draws flags as two letters; Windows hides them too.
        let flags = family.as_deref() != Some("Segoe UI Emoji");
        Coverage { codepoints, max_version, flags, family }
    }

    fn can_draw(&self, e: &emojis::Emoji, group: usize) -> bool {
        if group == 8 && !self.flags {
            return false;
        }
        if self.codepoints.is_empty() {
            return true;
        }
        let v = e.unicode_version();
        if (v.major(), v.minor()) > self.max_version {
            return false;
        }
        e.as_str().chars().all(|c| matches!(c as u32, 0x200D | 0xFE0F | 0x20E3) || self.codepoints.contains(&(c as u32)) || (c as u32) < 0x80)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn catalog_has_all_kinds_and_search_works() {
        let c = super::build();
        let words = vec!["cat".to_string()];
        let kinds: std::collections::HashSet<_> = c.entries.iter().filter(|e| e.matches(&words)).map(|e| e.kind).collect();
        assert!(kinds.contains(&super::Kind::Kaomoji));
        assert!(c.entries.iter().any(|e| e.text == "→"));
        assert!(c.entries.iter().any(|e| e.text == "¯\\_(ツ)_/¯"));
        let wave = c.entries.iter().find(|e| e.text == "👋");
        if let Some(w) = wave {
            assert_ne!(w.with_tone(3), "👋");
        }
    }
}
