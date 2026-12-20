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

/// (German, English): the Win+. emoji categories, names as in the German/English Windows panel.
/// Flags have no category on Windows; the last group holds country flags where the font draws them.
pub const EMOJI_GROUPS: [(&str, &str); 7] = [
    ("Smiley-Gesichter und -Tiere", "Smiley faces and animals"),
    ("Menschen", "People"),
    ("Feierlichkeiten und Objekte", "Celebrations and objects"),
    ("Nahrung und Pflanzen", "Food and plants"),
    ("Transport und Orte", "Transportation and places"),
    ("Symbole", "Symbols"),
    ("Flaggen", "Flags"),
];
const FLAGS: usize = 6;
/// Group of emoji that only show up in search results.
pub const SEARCH_ONLY: usize = usize::MAX - 1;

/// Emoji per category in the order of the Windows 11 panel (read from it tile by tile),
/// blocks separated by blank lines, matching EMOJI_GROUPS.
const EMOJI_ORDER: &str = include_str!("emoji_order.txt");

pub const SYMBOL_GROUPS: [(&str, &str); 7] =
    [("Satzzeichen", "Punctuation"), ("Währung", "Currency"), ("Pfeile", "Arrows"), ("Mathe", "Math"), ("Latein", "Latin"), ("Griechisch", "Greek"), ("Sonstige", "Other")];
pub const KAOMOJI_GROUPS: [(&str, &str); 7] = [
    ("Klassische ASCII-Emoticons", "Classic ASCII emoticons"),
    ("Glücklich", "Happy"),
    ("Gruß", "Greeting"),
    ("Niedliches Verhalten", "Acting cute"),
    ("Traurig", "Sad"),
    ("Verärgert", "Angry"),
    ("Überrascht/Sprachlos", "Surprised/Speechless"),
];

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

/// "kaomoji<TAB>keywords" per line, blocks match KAOMOJI_GROUPS. Order and text as in the Windows 11 panel.
const KAOMOJI: &str = "\
;)	classic ascii klassisch
^_~	classic ascii klassisch
;-)	classic ascii klassisch
:)	classic ascii klassisch
^_^	classic ascii klassisch
^_____^	classic ascii klassisch
:-)	classic ascii klassisch
:D	classic ascii klassisch
^0^	classic ascii klassisch
:-D	classic ascii klassisch
:P	classic ascii klassisch
:-P	classic ascii klassisch
;P	classic ascii klassisch
:(	classic ascii klassisch
:-(	classic ascii klassisch
U_U	classic ascii klassisch
:[	classic ascii klassisch
>:(	classic ascii klassisch
>\"<	classic ascii klassisch
):	classic ascii klassisch
:-O	classic ascii klassisch
O.O	classic ascii klassisch
OwO	classic ascii klassisch
UwU	classic ascii klassisch
:-()	classic ascii klassisch
~_~	classic ascii klassisch
^o^	classic ascii klassisch
:-S	classic ascii klassisch
<3	heart herz love liebe classic ascii klassisch
^3^	classic ascii klassisch
:-x	classic ascii klassisch
:/	classic ascii klassisch
X_X	classic ascii klassisch
=/	classic ascii klassisch
;(	classic ascii klassisch
T_T	classic ascii klassisch
;[	classic ascii klassisch
+_+	classic ascii klassisch
O_O	classic ascii klassisch
:O	classic ascii klassisch
¬_¬	classic ascii klassisch
;_;	classic ascii klassisch
=.=	classic ascii klassisch
;]	classic ascii klassisch
^_+	classic ascii klassisch
;O)	classic ascii klassisch
:-]	classic ascii klassisch
^.^	classic ascii klassisch
=)	classic ascii klassisch
:O)	classic ascii klassisch
:-3	classic ascii klassisch
=D	classic ascii klassisch
:|	classic ascii klassisch
-.-	classic ascii klassisch
>_<	classic ascii klassisch
:O(	classic ascii klassisch
*_*	classic ascii klassisch
=[	classic ascii klassisch
8-)	classic ascii klassisch
^^;	classic ascii klassisch
:-*	classic ascii klassisch
B-)	classic ascii klassisch
=_=	classic ascii klassisch
-0-	classic ascii klassisch
:S	classic ascii klassisch
$_$	classic ascii klassisch
:-$	classic ascii klassisch
>.<	classic ascii klassisch
-_-	classic ascii klassisch
> <	classic ascii klassisch
:]	classic ascii klassisch
^^	classic ascii klassisch
=]	classic ascii klassisch
;D	classic ascii klassisch
^_-	classic ascii klassisch
=P	classic ascii klassisch
:'(	classic ascii klassisch
Y.Y	classic ascii klassisch
=(	classic ascii klassisch

ヾ(≧▽≦*)o	happy glücklich froh
φ(*￣0￣)	happy glücklich froh
q(≧▽≦q)	happy glücklich froh
ψ(｀∇´)ψ	happy glücklich froh
（￣︶￣）↗　	happy glücklich froh
*^____^*	happy glücklich froh
(～￣▽￣)～	happy glücklich froh
( •̀ ω •́ )✧	happy glücklich froh
[]~(￣▽￣)~*	happy glücklich froh
φ(゜▽゜*)♪	happy glücklich froh
o(*^＠^*)o	happy glücklich froh
O(∩_∩)O	happy glücklich froh
(✿◡‿◡)	happy glücklich froh
`(*>﹏<*)′	happy glücklich froh
(*^▽^*)	happy glücklich froh
（*＾-＾*）	happy glücklich froh
(*^_^*)	happy glücklich froh
(❁´◡`❁)	happy glücklich froh
(≧∇≦)ﾉ	happy glücklich froh
(´▽`ʃ♡ƪ)	happy glücklich froh
(●ˇ∀ˇ●)	happy glücklich froh
○( ＾皿＾)っ Hehehe…	happy glücklich froh
(￣y▽￣)╭ Ohohoho.....	happy glücklich froh
\\^o^/	happy glücklich froh
(‾◡◝)	happy glücklich froh
╰(*°▽°*)╯	happy glücklich froh
(〃￣︶￣)人(￣︶￣〃)	happy glücklich froh
o(*^▽^*)┛	happy glücklich froh
o(*￣▽￣*)ブ	happy glücklich froh
(^_-)db(-_^)	happy glücklich froh
o(*￣▽￣*)ブ	happy glücklich froh
♪(^∇^*)	happy glücklich froh
(≧∀≦)ゞ	happy glücklich froh
o(*￣︶￣*)o	happy glücklich froh
--<-<-<@	happy glücklich froh
(oﾟvﾟ)ノ	happy glücklich froh
o(*≧▽≦)ツ┏━┓	happy glücklich froh
(/≧▽≦)/	happy glücklich froh
( $ _ $ )	happy glücklich froh
(☆▽☆)	happy glücklich froh
ヾ(＠⌒ー⌒＠)ノ	happy glücklich froh
ㄟ(≧◇≦)ㄏ	happy glücklich froh
o((>ω< ))o	happy glücklich froh
( *︾▽︾)	happy glücklich froh
ヾ(≧ ▽ ≦)ゝ	happy glücklich froh
☆*: .｡. o(≧▽≦)o .｡.:*☆	happy glücklich froh
(((o(*ﾟ▽ﾟ*)o)))	happy glücklich froh
＼(((￣(￣(￣▽￣)￣)￣)))／	happy glücklich froh
♪(´▽｀)	happy glücklich froh
( *^-^)ρ(^0^* )	happy glücklich froh
~~~///(^v^)\\\\\\~~~	happy glücklich froh
(^///^)	happy glücklich froh
(p≧w≦q)	happy glücklich froh
o(*￣▽￣*)o	happy glücklich froh
( •̀ ω •́ )y	happy glücklich froh
(o゜▽゜)o☆	happy glücklich froh
ƪ(˘⌣˘)ʃ	happy glücklich froh

ヾ(•ω•`)o	greeting gruß hallo hello
\\(￣︶￣*\\))	greeting gruß hallo hello
(* ￣3)(ε￣ *)	greeting gruß hallo hello
－O－	greeting gruß hallo hello
(*￣3￣)╭	greeting gruß hallo hello
( ´･･)ﾉ(._.`)	greeting gruß hallo hello
(｡･∀･)ﾉﾞ	greeting gruß hallo hello
o(*￣▽￣*)ブ	greeting gruß hallo hello
(_　_)。゜zｚＺ	greeting gruß hallo hello
(ToT)/~~~	greeting gruß hallo hello
(∪.∪ )...zzz	greeting gruß hallo hello
!(*￣(￣　*)	greeting gruß hallo hello
(￣o￣) . z Z	greeting gruß hallo hello
(づ￣ 3￣)づ	greeting gruß hallo hello
（＾∀＾●）ﾉｼ	greeting gruß hallo hello
（づ￣3￣）づ╭❤️～	greeting gruß hallo hello
\\(@^0^@)/	greeting gruß hallo hello
ヾ(^▽^*)))	greeting gruß hallo hello
(～﹃～)~zZ	greeting gruß hallo hello
☆⌒(*＾-゜)v	greeting gruß hallo hello
(￣o￣) . z Z	greeting gruß hallo hello
(*￣;(￣ *)	greeting gruß hallo hello
||ヽ(*￣▽￣*)ノミ|Ю	greeting gruß hallo hello
☆⌒(*＾-゜)v	greeting gruß hallo hello
(＾Ｕ＾)ノ~ＹＯ	greeting gruß hallo hello
o(*°▽°*)o	greeting gruß hallo hello
ヾ(￣▽￣) Bye~Bye~	greeting gruß hallo hello
( ﾟдﾟ)つ Bye	greeting gruß hallo hello
(๑•̀ㅂ•́)و✧	greeting gruß hallo hello
(o゜▽゜)o☆	greeting gruß hallo hello
(ﾉ◕ヮ◕)ﾉ*:･ﾟ✧	happy magic sparkle party greeting gruß hallo hello
(∩^o^)⊃━☆	greeting gruß hallo hello
✪ ω ✪	greeting gruß hallo hello
d=====(￣▽￣*)b	greeting gruß hallo hello
＜（＾－＾）＞	greeting gruß hallo hello
o(*￣▽￣*)o	greeting gruß hallo hello
o(￣▽￣)ｄ	greeting gruß hallo hello
(╹ڡ╹ )	greeting gruß hallo hello
(u‿ฺu✿ฺ)	greeting gruß hallo hello
♪(´▽｀)	greeting gruß hallo hello
(╯▽╰ )	greeting gruß hallo hello
ヽ(✿ﾟ▽ﾟ)ノ	greeting gruß hallo hello
( •̀ .̫ •́ )✧	greeting gruß hallo hello
(^^ゞ	greeting gruß hallo hello
(＠＾０＾)	greeting gruß hallo hello
（。＾▽＾）	greeting gruß hallo hello
Ψ(￣∀￣)Ψ	greeting gruß hallo hello
*★,°*:.☆(￣▽￣)/$:*.°★* 。	greeting gruß hallo hello
o(≧∀≦)o	greeting gruß hallo hello
(。・∀・)ノ	greeting gruß hallo hello
~\\(≧▽≦)/~	greeting gruß hallo hello
b(￣▽￣)d	greeting gruß hallo hello
o(^▽^)o	greeting gruß hallo hello
(👉ﾟヮﾟ)👉	greeting gruß hallo hello
👈(ﾟヮﾟ👈)	greeting gruß hallo hello
👈(⌒▽⌒)👉	greeting gruß hallo hello
(¬‿¬)	smirk sly greeting gruß hallo hello
(•_•)	greeting gruß hallo hello
( •_•)>⌐■-■	greeting gruß hallo hello
(⌐■_■)	cool sunglasses deal greeting gruß hallo hello
ヾ(⌐■_■)ノ♪	greeting gruß hallo hello
(▀̿Ĺ̯▀̿ ̿)	greeting gruß hallo hello
＼(ﾟｰﾟ＼)	penguin dance greeting gruß hallo hello
( ﾉ ﾟｰﾟ)ﾉ	greeting gruß hallo hello

(￣y▽,￣)╭ 	cute niedlich süß
(o|o) 	cute niedlich süß
(^人^)	cute niedlich süß
§(*￣▽￣*)§	cute niedlich süß
ψ(._. )>	cute niedlich süß
(/▽＼)	cute niedlich süß
(o′┏▽┓｀o) 	cute niedlich süß
(*≧︶≦))(￣▽￣* )ゞ	cute niedlich süß
(　o=^•ェ•)o　┏━┓	cute niedlich süß
◑﹏◐	cute niedlich süß
(○｀ 3′○)	cute niedlich süß
(ಥ _ ಥ)	cute niedlich süß
(⓿_⓿)	cute niedlich süß
(❤️´艸｀❤️)	cute niedlich süß
(ง •_•)ง	cute niedlich süß
ผ(•̀_•́ผ)	cute niedlich süß
（〃｀ 3′〃）	cute niedlich süß
(●'◡'●)	cute niedlich süß
(. ❛ ᴗ ❛.)	cute niedlich süß
ლ(╹◡╹ლ)	cute niedlich süß
o(〃＾▽＾〃)o	cute niedlich süß
(。・ω・。)	cute niedlich süß
(>'-'<)	cute niedlich süß
(✿◠‿◠)	happy flower cute cute niedlich süß
(ﾉ*ФωФ)ﾉ	cute niedlich süß
ˋ( ° ▽、° ) 	cute niedlich süß
(*/ω＼*)	cute niedlich süß
=￣ω￣=	cute niedlich süß
ο(=•ω＜=)ρ⌒☆	cute niedlich süß
(✿◕‿◕✿)	cute niedlich süß
✍️(◔◡◔)	cute niedlich süß
(★‿★)	cute niedlich süß
╰(￣ω￣ｏ)	cute niedlich süß
~(￣▽￣)~*	cute niedlich süß
〜(￣▽￣〜)	cute niedlich süß
(〜￣▽￣)〜	cute niedlich süß
(～o￣3￣)～	cute niedlich süß
(っ´Ι`)っ	cute niedlich süß
ԅ(¯﹃¯ԅ)	cute niedlich süß
(￣﹃￣)	cute niedlich süß
༼ つ ◕_◕ ༽つ	cute niedlich süß
o(*////▽////*)q	cute niedlich süß
(^///^)	cute niedlich süß
(/ω＼*)……… (/ω•＼*)	cute niedlich süß
(o゜▽゜)o☆	cute niedlich süß
( ‵▽′)ψ	cute niedlich süß
( ﹁ ﹁ ) ~→	cute niedlich süß
(❤️ ω ❤️)	heart herz love liebe cute niedlich süß
(★ ω ★)	cute niedlich süß
ヽ(￣ω￣(￣ω￣〃)ゝ	cute niedlich süß
*(੭*ˊᵕˋ)੭*ଘ	cute niedlich süß
┏ (゜ω゜)=👉	cute niedlich süß
U•ェ•*U	dog hund animal tier cute niedlich süß
（￣。。￣）	cute niedlich süß
(°°)～	cute niedlich süß
m( =∩王∩= )m	cute niedlich süß
o(=•ェ•=)m	cute niedlich süß
(‧‧)nnn	cute niedlich süß
\\(0^◇^0)/	cute niedlich süß
~o( =∩ω∩= )m	cute niedlich süß
--\\(˙<>˙)/--	cute niedlich süß
( ఠൠఠ )ﾉ	cute niedlich süß
≡[。。]≡	cute niedlich süß
(:≡	cute niedlich süß
．<{=．．．．	cute niedlich süß
ฅʕ•̫͡•ʔฅ	cute niedlich süß
( ◍•㉦•◍ )	cute niedlich süß
(◉Θ◉)	bird vogel animal tier cute niedlich süß
ϵ( ‘Θ’ )϶	bird vogel animal tier cute niedlich süß
( ⓛ ω ⓛ *)	cute niedlich süß
(*✧×✧*)	cute niedlich süß
(^◕.◕^)	cat katze animal tier cute niedlich süß
ᓚᘏᗢ	cat katze animal tier cute niedlich süß
~(=^‥^)ノ	cat katze animal tier cute niedlich süß
/ᐠ｡ꞈ｡ᐟ\\	cat katze animal tier cute niedlich süß
(^._.^)ﾉ	cat katze animal tier cute niedlich süß
(^・ω・^ )	cat katze animal tier cute niedlich süß
(ʘᴥʘ)	cute niedlich süß
( ¯(∞)¯ )	cute niedlich süß
(￣(工)￣)	bear bär animal tier cute niedlich süß
<。)#)))≦	fish fisch animal tier cute niedlich süß
(:◎)≡	cute niedlich süß
^(*￣(oo)￣)^	pig schwein animal tier cute niedlich süß
(ʘ ʖ̯ ʘ)	cute niedlich süß
(ʘ ͟ʖ ʘ)	cute niedlich süß
(ʘ ͜ʖ ʘ)	cute niedlich süß
( ͡• ͜ʖ ͡• )	cute niedlich süß
( ͠° ͟ʖ ͡°)	cute niedlich süß
( ͡° ͜ʖ ͡°)	lenny lenny face smirk cute niedlich süß
( ͡~ ͜ʖ ͡°)	cute niedlich süß
( ͡ಠ ʖ̯ ͡ಠ)	cute niedlich süß
( ఠ ͟ʖ ఠ)	cute niedlich süß
( ͡°( ͡° ͜ʖ( ͡° ͜ʖ ͡°)ʖ ͡°) ͡°)	cute niedlich süß
¯\\_( ͡° ͜ʖ ͡°)_/¯	shrug lenny cute niedlich süß
¯\\_(ツ)_/¯	shrug achselzucken cute niedlich süß

/_ \\	sad traurig
（；´д｀）ゞ	sad traurig
＞﹏＜	sad traurig
(っ °Д °;)っ	sad traurig
(￣ ‘i ￣;)	sad traurig
( *^-^)ρ(*╯^╰)	sad traurig
＞︿＜	sad traurig
o(￣┰￣*)ゞ	sad traurig
(ノへ￣、)	sad traurig
<(＿　＿)>	sad traurig
(#｀-_ゝ-)	sad traurig
（＞人＜；）	sad traurig
{{{(>_<)}}}	sad traurig
~(>_<。)＼	sad traurig
≡(▔﹏▔)≡	sad traurig
.·´¯`(>▂<)´¯`·. 	sad traurig
(#_<-)	sad traurig
⊙﹏⊙∥	sad traurig
ヽ(*。>Д<)o゜	sad traurig
/(ㄒoㄒ)/~~	sad traurig
(;´༎ຶД༎ຶ`)	cry sob sad traurig
::>_<::	sad traurig
╯︿╰	sad traurig
இ௰இ	sad traurig
(┬┬﹏┬┬)	sad traurig
(´。＿。｀)	sad traurig
(˘･_･˘)	sad traurig
(；′⌒`)	sad traurig
≧ ﹏ ≦	sad traurig
〒▽〒	sad traurig
━((*′д｀)爻(′д｀*))━!!!!	sad traurig
(T_T)	cry sad sad traurig
(≧﹏ ≦)	sad traurig
(′д｀ )…彡…彡	sad traurig
<( _ _ )>	sad traurig
o(TヘTo)	sad traurig
~~>_<~~	sad traurig
┗( T﹏T )┛	sad traurig
(。﹏。*)	sad traurig
X﹏X	sad traurig
ಥ_ಥ	sad traurig

o((>ω< ))o	angry verärgert wütend
╰（‵□′）╯	angry verärgert wütend
(～￣(OO)￣)ブ	angry verärgert wütend
o(≧口≦)o	angry verärgert wütend
(╬▔皿▔)╯	angry verärgert wütend
(⊙x⊙;)	angry verärgert wütend
￣へ￣	angry verärgert wütend
（︶^︶）	angry verärgert wütend
( ˘︹˘ )	angry verärgert wütend
(* ￣︿￣)	angry verärgert wütend
ヽ（≧□≦）ノ	angry verärgert wütend
╚(•⌂•)╝	angry verärgert wütend
╰(艹皿艹 )	angry verärgert wütend
___*( ￣皿￣)/#____	angry verärgert wütend
(￣ε(#￣)☆╰╮o(￣皿￣///)	angry verärgert wütend
<( ￣^￣)(θ(θ☆( >_<	angry verärgert wütend
(￣ε(#￣)	angry verärgert wütend
╰（‵□′）╯	angry verärgert wütend
(°ロ°)	angry verärgert wütend
(ﾟДﾟ*)ﾉ	angry verärgert wütend
○|￣|_ =3	angry verärgert wütend
┗|｀O′|┛	angry verärgert wütend
(′д｀σ)σ	angry verärgert wütend
(ノ｀Д)ノ	angry verärgert wütend
(￢︿̫̿￢☆)	angry verärgert wütend
～(　TロT)σ	angry verärgert wütend
(〃＞目＜)	angry verärgert wütend
(///￣皿￣)○～	angry verärgert wütend
<( ‵□′)>───Ｃε(┬﹏┬)3	angry verärgert wütend
<( ‵□′)───C＜─___-)||	angry verärgert wütend
ε=( o｀ω′)ノ	angry verärgert wütend
(ｏ ‵-′)ノ”(ノ﹏<。)	angry verärgert wütend
ヾ(≧へ≦)〃	angry verärgert wütend
(╯▔皿▔)╯	angry verärgert wütend
щ(゜ロ゜щ)	angry verärgert wütend
(σ｀д′)σ	angry verärgert wütend
(►__◄)	angry verärgert wütend
ᕦ(ò_óˇ)ᕤ	strong flex muscle stark angry verärgert wütend
ヽ(゜▽゜　)－C<(/;◇;)/~	angry verärgert wütend
(╯‵□′)╯︵┻━┻	angry verärgert wütend
┳━┳ ノ( ゜-゜ノ)	angry verärgert wütend
(╯°□°）╯︵ ┻━┻	angry table flip wütend tisch angry verärgert wütend
(ヘ･_･)ヘ┳━┳	angry verärgert wütend
┻━┻ ︵ ＼( °□° )／ ︵ ┻━┻	angry verärgert wütend
┻━┻ ︵ヽ(`Д´)ﾉ︵ ┻━┻	angry verärgert wütend
o(一︿一+)o	angry verärgert wütend
(￣﹏￣；)	angry verärgert wütend
(ㆆ_ㆆ)	angry verärgert wütend
ಠ_ಠ	angry verärgert wütend
┌( ಠ_ಠ)┘	angry verärgert wütend
ಠಿ_ಠ	angry verärgert wütend
ಠ﹏ಠ	angry verärgert wütend
ಠ╭╮ಠ	angry verärgert wütend
ಠ_ರೃ	angry verärgert wütend
ಠ▃ಠ	angry verärgert wütend
(>ლ)	angry verärgert wütend
눈_눈	angry verärgert wütend
(¬_¬ )	angry verärgert wütend
(¬_¬\")	angry verärgert wütend

w(ﾟДﾟ)w	surprised speechless überrascht sprachlos
┗|｀O′|┛	surprised speechless überrascht sprachlos
（⊙ｏ⊙）	surprised speechless überrascht sprachlos
(＃°Д°)	surprised speechless überrascht sprachlos
（*゜ー゜*）	surprised speechless überrascht sprachlos
(。_。)	surprised speechless überrascht sprachlos
...(*￣０￣)ノ	surprised speechless überrascht sprachlos
＼（〇_ｏ）／	surprised speechless überrascht sprachlos
o((⊙﹏⊙))o.	surprised speechless überrascht sprachlos
(⊙ˍ⊙)	surprised speechless überrascht sprachlos
(⊙_⊙)？	surprised speechless überrascht sprachlos
(⊙_⊙;)	surprised speechless überrascht sprachlos
(⊙_(⊙_⊙)_⊙)	surprised speechless überrascht sprachlos
(⊙o⊙)	surprised speechless überrascht sprachlos
⊙.☉	surprised speechless überrascht sprachlos
¯\\(°_o)/¯	shrug surprised speechless überrascht sprachlos
(´･ω･`)?	surprised speechless überrascht sprachlos
(￣┰￣*)	surprised speechless überrascht sprachlos
o(><；)oo	surprised speechless überrascht sprachlos
Σ(っ °Д °;)っ	surprised speechless überrascht sprachlos
∑( 口 ||	surprised speechless überrascht sprachlos
┌(。Д。)┐	surprised speechless überrascht sprachlos
(°ー°〃)	surprised speechless überrascht sprachlos
ε=ε=ε=(~￣▽￣)~	surprised speechless überrascht sprachlos
(￣m￣）	surprised speechless überrascht sprachlos
(ノω<。)ノ))☆.。	surprised speechless überrascht sprachlos
(ﾉ*･ω･)ﾉ	surprised speechless überrascht sprachlos
(#`O′)	surprised speechless überrascht sprachlos
щ(ʘ╻ʘ)щ	surprised speechless überrascht sprachlos
（o´・ェ・｀o）	surprised speechless überrascht sprachlos
(*Φ皿Φ*)	surprised speechless überrascht sprachlos
(・∀・(・∀・(・∀・*)	surprised speechless überrascht sprachlos
(○´･д･)ﾉ	surprised speechless überrascht sprachlos
┬┴┬┴┤(･_├┬┴┬┴	surprised speechless überrascht sprachlos
(o_ _)ﾉ	surprised speechless überrascht sprachlos
(＠_＠;)	surprised speechless überrascht sprachlos
ㄟ( ▔, ▔ )ㄏ	shrug surprised speechless überrascht sprachlos
(￣_,￣ )	surprised speechless überrascht sprachlos
(+_+)?	surprised speechless überrascht sprachlos
(。>︿<)_θ	surprised speechless überrascht sprachlos
<(￣ c￣)y▂ξ	surprised speechless überrascht sprachlos
(๐॔˃̶ᗜ˂̶๐॓)	surprised speechless überrascht sprachlos
o_o	surprised speechless überrascht sprachlos
.______.	surprised speechless überrascht sprachlos
━┳━ ━┳━	surprised speechless überrascht sprachlos
━━(￣ー￣*|||━━	surprised speechless überrascht sprachlos
……]((o_ _)'彡☆	surprised speechless überrascht sprachlos
(。﹏。)	surprised speechless überrascht sprachlos
(⊙﹏⊙)	surprised speechless überrascht sprachlos
...( ＿ ＿)ノ｜	surprised speechless überrascht sprachlos
,,ԾㅂԾ,,	surprised speechless überrascht sprachlos
m( _ _ )m	surprised speechless überrascht sprachlos
(lll￢ω￢)	surprised speechless überrascht sprachlos
╮(╯-╰)╭	shrug surprised speechless überrascht sprachlos
(￣▽￣)\"	surprised speechless überrascht sprachlos
(￣_￣|||)	surprised speechless überrascht sprachlos
_〆(´Д｀ )	surprised speechless überrascht sprachlos
(x_x)	surprised speechless überrascht sprachlos
( ╯□╰ )	surprised speechless überrascht sprachlos
⊙﹏⊙∥	surprised speechless überrascht sprachlos
┌( ´_ゝ` )┐	surprised speechless überrascht sprachlos
－_－b	surprised speechless überrascht sprachlos
(ˉ﹃ˉ)	surprised speechless überrascht sprachlos
╮（╯＿╰）╭	shrug surprised speechless überrascht sprachlos
(￣_,￣ )	surprised speechless überrascht sprachlos
○|￣|_	surprised speechless überrascht sprachlos
(ˉ▽￣～)	surprised speechless überrascht sprachlos
(´ｰ∀ｰ`)	surprised speechless überrascht sprachlos
(。・・)ノ	surprised speechless überrascht sprachlos
_(:з)∠)_	surprised speechless überrascht sprachlos
┑(￣Д ￣)┍	shrug surprised speechless überrascht sprachlos
ε=ε=ε=┏(゜ロ゜;)┛	surprised speechless überrascht sprachlos
(*￣rǒ￣)	surprised speechless überrascht sprachlos
つ﹏⊂	surprised speechless überrascht sprachlos
(￣、￣)	surprised speechless überrascht sprachlos
╮(╯▽╰)╭	shrug surprised speechless überrascht sprachlos
(☆-ｖ-)	surprised speechless überrascht sprachlos
(ˉ▽ˉ；)...	surprised speechless überrascht sprachlos
(◎﹏◎)	surprised speechless überrascht sprachlos
(((φ(◎ロ◎;)φ)))	surprised speechless überrascht sprachlos
<@_@>	surprised speechless überrascht sprachlos
→_→	surprised speechless überrascht sprachlos
←_←	surprised speechless überrascht sprachlos
♨︎_♨︎	surprised speechless überrascht sprachlos
◉_◉	surprised speechless überrascht sprachlos
(●__●)	surprised speechless überrascht sprachlos
(⊙_◎)	surprised speechless überrascht sprachlos
⚆_⚆	surprised speechless überrascht sprachlos
(•ˋ _ ˊ•)	surprised speechless überrascht sprachlos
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

/// Emoji names from Unicode CLDR: "emoji<TAB>de<TAB>en<TAB>cs<TAB>fr<TAB>it<TAB>ja", keys without U+FE0F.
const EMOJI_NAMES: &str = include_str!("emoji_names.tsv");

/// The emoji's name in the UI language (shown as tooltip, like Win+.).
pub fn name(text: &str) -> Option<&'static str> {
    static NAMES: OnceLock<std::collections::HashMap<&'static str, Vec<&'static str>>> = OnceLock::new();
    let names = NAMES.get_or_init(|| {
        EMOJI_NAMES
            .lines()
            .filter_map(|l| {
                let mut f = l.split('\t');
                Some((f.next()?, f.collect()))
            })
            .collect()
    });
    let lang = crate::i18n::CODES.iter().position(|c| *c == crate::i18n::code()).unwrap_or(1);
    let key: String = text.chars().filter(|c| *c != '\u{FE0F}').collect();
    names.get(key.as_str()).and_then(|v| v.get(lang)).copied()
}

fn keywords(e: Option<&emojis::Emoji>) -> String {
    let Some(e) = e else { return String::new() };
    let mut k = e.name().to_lowercase();
    for s in e.shortcodes() {
        k.push(' ');
        k.push_str(&s.replace('_', " "));
    }
    k
}

fn build() -> Catalog {
    let cov = Coverage::detect();
    let emoji_font = cov.family.clone().map(|f| &*Box::leak(f.into_boxed_str()));
    let mut entries = Vec::with_capacity(2200);
    let mut seen = HashSet::new();
    for (group, block) in EMOJI_ORDER.split("\n\n").enumerate() {
        for text in block.lines() {
            let e = emojis::get(text).or_else(|| emojis::get(text.trim_end_matches('\u{FE0F}')));
            seen.insert(e.map_or(text, |e| e.as_str()));
            if cov.can_draw(text, e) {
                entries.push(Entry { text, kind: Kind::Emoji, keywords: keywords(e), group, emoji: e });
            }
        }
    }
    // Emoji the Windows panel doesn't list: country flags get their own tab, the rest is found by search only.
    for e in emojis::iter().filter(|e| !seen.contains(e.as_str())) {
        let flag = e.group() == emojis::Group::Flags;
        if !cov.can_draw(e.as_str(), Some(e)) {
            continue;
        }
        let group = if flag { FLAGS } else { SEARCH_ONLY };
        entries.push(Entry { text: e.as_str(), kind: Kind::Emoji, keywords: keywords(Some(e)), group, emoji: Some(e) });
    }
    parse_blocks(KAOMOJI, '\t', Kind::Kaomoji, &mut entries);
    parse_blocks(SYMBOLS, ' ', Kind::Symbol, &mut entries);
    Catalog { entries, emoji_font }
}

/// Which emoji the system emoji font can render.
struct Coverage {
    codepoints: HashSet<u32>,
    max_version: (u32, u32),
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
        Coverage { codepoints, max_version, family }
    }

    fn can_draw(&self, text: &str, e: Option<&emojis::Emoji>) -> bool {
        if self.codepoints.is_empty() {
            return true;
        }
        if let Some(v) = e.map(|e| e.unicode_version()) {
            if (v.major(), v.minor()) > self.max_version {
                return false;
            }
        }
        text.chars().all(|c| matches!(c as u32, 0x200D | 0xFE0F | 0x20E3) || self.codepoints.contains(&(c as u32)) || (c as u32) < 0x80)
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

#[cfg(test)]
mod order_tests {
    #[test]
    fn windows_order_blocks_match_groups() {
        let blocks: Vec<_> = super::EMOJI_ORDER.split("\n\n").collect();
        assert_eq!(blocks.len(), super::EMOJI_GROUPS.len() - 1);
        assert_eq!(blocks[0].lines().next(), Some("😀"));
        assert_eq!(blocks[5].lines().last(), Some("🕧"));
        let c = super::build();
        let first = c.entries.iter().find(|e| e.kind == super::Kind::Emoji && e.group == 1).map(|e| e.text);
        assert_eq!(first, Some("👩"));
        crate::i18n::set("de");
        assert_eq!(super::name("😀"), Some("grinsendes Gesicht"));
        assert_eq!(super::name("❤️"), Some("rotes Herz"));
        crate::i18n::set("en");
        let order = super::EMOJI_ORDER.lines().filter(|l| !l.is_empty());
        assert!(order.clone().all(|e| super::name(e).is_some()), "{:?}", order.filter(|e| super::name(e).is_none()).collect::<Vec<_>>());
    }
}
