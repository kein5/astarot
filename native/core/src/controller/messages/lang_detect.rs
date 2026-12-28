//! Offline script + statistical language detector for `core.language_detect`.
//!
//! Zero external crate dependencies:
//! - Non-Latin scripts (Japanese, Korean, Chinese, Russian, Arabic, Greek, Thai) resolve
//!   immediately by Unicode script counts, preserving existing behavior.
//! - Latin-script text is subdivided across major Latin-alphabet languages (English, French,
//!   Spanish, German, Portuguese, Italian, Dutch, Polish, Turkish, Vietnamese, Indonesian)
//!   using a deterministic weighted score over signature diacritics, high-frequency function
//!   words, and word-bounded character trigrams, with safe fallback to `"English"` on short or
//!   ambiguous inputs.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LatinLang {
    English = 0,
    French = 1,
    Spanish = 2,
    German = 3,
    Portuguese = 4,
    Italian = 5,
    Dutch = 6,
    Polish = 7,
    Turkish = 8,
    Vietnamese = 9,
    Indonesian = 10,
}

impl LatinLang {
    const COUNT: usize = 11;

    const ALL: [Self; Self::COUNT] = [
        Self::English,
        Self::French,
        Self::Spanish,
        Self::German,
        Self::Portuguese,
        Self::Italian,
        Self::Dutch,
        Self::Polish,
        Self::Turkish,
        Self::Vietnamese,
        Self::Indonesian,
    ];

    const fn name(self) -> &'static str {
        match self {
            Self::English => "English",
            Self::French => "French",
            Self::Spanish => "Spanish",
            Self::German => "German",
            Self::Portuguese => "Portuguese",
            Self::Italian => "Italian",
            Self::Dutch => "Dutch",
            Self::Polish => "Polish",
            Self::Turkish => "Turkish",
            Self::Vietnamese => "Vietnamese",
            Self::Indonesian => "Indonesian",
        }
    }
}

/// Detects the language of `text` offline, returning ASTAROT's canonical English language name.
pub(crate) fn detect_language(text: &str) -> Option<&'static str> {
    let mut kana = 0usize;
    let mut han = 0usize;
    let mut hangul = 0usize;
    let mut cyrillic = 0usize;
    let mut arabic = 0usize;
    let mut greek = 0usize;
    let mut thai = 0usize;
    let mut latin = 0usize;
    for ch in text.chars() {
        match ch as u32 {
            0x3040..=0x309F | 0x30A0..=0x30FF | 0xFF66..=0xFF9F => kana += 1,
            0x4E00..=0x9FFF | 0x3400..=0x4DBF => han += 1,
            0xAC00..=0xD7AF | 0x1100..=0x11FF | 0x3130..=0x318F => hangul += 1,
            0x0400..=0x04FF => cyrillic += 1,
            0x0600..=0x06FF => arabic += 1,
            0x0370..=0x03FF => greek += 1,
            0x0E00..=0x0E7F => thai += 1,
            _ if is_latin_letter(ch) => latin += 1,
            _ => {}
        }
    }
    if kana > 0 {
        return Some("Japanese");
    }
    if hangul > 0 {
        return Some("Korean");
    }
    if han > 0 {
        return Some("Chinese");
    }
    if cyrillic > 0 {
        return Some("Russian");
    }
    if arabic > 0 {
        return Some("Arabic");
    }
    if greek > 0 {
        return Some("Greek");
    }
    if thai > 0 {
        return Some("Thai");
    }
    if latin > 0 {
        return Some(classify_latin_language(text));
    }
    None
}

fn is_latin_letter(ch: char) -> bool {
    if ch.is_ascii_alphabetic() {
        return true;
    }
    let cp = ch as u32;
    ch.is_alphabetic()
        && (matches!(cp, 0x00C0..=0x024F | 0x1E00..=0x1EFF))
}

fn classify_latin_language(text: &str) -> &'static str {
    let mut scores = [0i32; LatinLang::COUNT];

    // 1. Signature punctuation & diacritic scoring.
    // Weights are kept moderate so a single foreign place name or loanword (such as
    // "I am from São Paulo" or "He lives in Zürich") cannot outweigh function words from the
    // sentence's actual language, while standalone signature words ("Straße" / "STRAẞE") still
    // exceed the confidence threshold.
    for ch in text.chars() {
        match ch {
            '¿' | '¡' | 'ñ' | 'Ñ' => add(&mut scores, LatinLang::Spanish, 8),
            'ß' | 'ẞ' => add(&mut scores, LatinLang::German, 8),
            'ä' | 'Ä' | 'ö' | 'Ö' | 'ü' | 'Ü' => {
                add(&mut scores, LatinLang::German, 5);
                add(&mut scores, LatinLang::Turkish, 3);
            }
            'œ' | 'Œ' => add(&mut scores, LatinLang::French, 8),
            'ç' | 'Ç' => {
                add(&mut scores, LatinLang::French, 4);
                add(&mut scores, LatinLang::Portuguese, 4);
                add(&mut scores, LatinLang::Turkish, 4);
            }
            'ã' | 'Ã' | 'õ' | 'Õ' => add(&mut scores, LatinLang::Portuguese, 6),
            'é' | 'É' => {
                add(&mut scores, LatinLang::French, 3);
                add(&mut scores, LatinLang::Spanish, 2);
                add(&mut scores, LatinLang::Portuguese, 2);
                add(&mut scores, LatinLang::Italian, 2);
            }
            'è' | 'È' | 'à' | 'À' | 'ù' | 'Ù' => {
                add(&mut scores, LatinLang::French, 4);
                add(&mut scores, LatinLang::Italian, 4);
            }
            'ì' | 'Ì' | 'ò' | 'Ò' => add(&mut scores, LatinLang::Italian, 6),
            'ê' | 'Ê' | 'ô' | 'Ô' => {
                add(&mut scores, LatinLang::French, 4);
                add(&mut scores, LatinLang::Portuguese, 4);
                add(&mut scores, LatinLang::Vietnamese, 3);
            }
            'î' | 'Î' | 'û' | 'Û' | 'ï' | 'Ï' | 'ë' | 'Ë' => {
                add(&mut scores, LatinLang::French, 4);
                add(&mut scores, LatinLang::Dutch, 2);
            }
            'á' | 'Á' | 'í' | 'Í' | 'ó' | 'Ó' | 'ú' | 'Ú' => {
                add(&mut scores, LatinLang::Spanish, 3);
                add(&mut scores, LatinLang::Portuguese, 3);
            }
            'ł' | 'Ł' | 'ą' | 'Ą' | 'ę' | 'Ę' | 'ć' | 'Ć' | 'ń' | 'Ń' | 'ś' | 'Ś' | 'ź' | 'Ź'
            | 'ż' | 'Ż' => add(&mut scores, LatinLang::Polish, 8),
            'ğ' | 'Ğ' | 'ş' | 'Ş' | 'ı' | 'İ' => add(&mut scores, LatinLang::Turkish, 8),
            'đ' | 'Đ' | 'ă' | 'Ă' | 'ơ' | 'Ơ' | 'ư' | 'Ư' => {
                add(&mut scores, LatinLang::Vietnamese, 8)
            }
            c if (0x1EA0..=0x1EF9).contains(&(c as u32)) => {
                add(&mut scores, LatinLang::Vietnamese, 8)
            }
            _ => {}
        }
    }

    // 2. Lowercase tokenization for stop-word and word-bounded trigram scoring.
    let lower = text.to_lowercase();
    let mut words: Vec<&str> = Vec::new();
    let mut start: Option<usize> = None;
    for (idx, ch) in lower.char_indices() {
        let in_word = is_latin_letter(ch) || ch == '\'' || ch == '’';
        match (start, in_word) {
            (None, true) => start = Some(idx),
            (Some(s), false) => {
                let w = lower[s..idx].trim_matches(['\'', '’']);
                if !w.is_empty() {
                    words.push(w);
                }
                start = None;
            }
            _ => {}
        }
    }
    if let Some(s) = start {
        let w = lower[s..].trim_matches(['\'', '’']);
        if !w.is_empty() {
            words.push(w);
        }
    }

    // Contraction / elision prefixes strongly signal French / Italian / English.
    for &word in &words {
        if let Some((prefix, rest)) = word.split_once(['\'', '’']) {
            if matches!(prefix, "c" | "j" | "qu" | "n" | "s" | "m" | "t") && !rest.is_empty() {
                add(&mut scores, LatinLang::French, 9);
            } else if matches!(prefix, "l" | "d") && !rest.is_empty() {
                add(&mut scores, LatinLang::French, 5);
                add(&mut scores, LatinLang::Italian, 5);
            } else if matches!(prefix, "dell" | "nell" | "un" | "all") && !rest.is_empty() {
                add(&mut scores, LatinLang::Italian, 8);
            } else if matches!(rest, "t" | "re" | "ve" | "ll" | "m" | "s") && !prefix.is_empty() {
                add(&mut scores, LatinLang::English, 9);
                if EN_WORDS.contains(&prefix) {
                    add(&mut scores, LatinLang::English, 9);
                }
            }
        }
        score_stopword(word, &mut scores);
        score_trigrams(word, &mut scores);
    }

    // Pick unique maximum score; default to English on any tie or weak evidence so ambiguous
    // inputs (such as "con", "quest", "VRChat", or "OK") fall back consistently to English.
    let mut best_lang = LatinLang::English;
    let mut best_score = scores[LatinLang::English as usize];
    let mut tied = false;
    for &lang in &LatinLang::ALL[1..] {
        let s = scores[lang as usize];
        if s > best_score {
            best_score = s;
            best_lang = lang;
            tied = false;
        } else if s == best_score {
            tied = true;
        }
    }
    if best_lang != LatinLang::English && (tied || best_score < 6) {
        return LatinLang::English.name();
    }
    best_lang.name()
}

#[inline]
fn add(scores: &mut [i32; LatinLang::COUNT], lang: LatinLang, pts: i32) {
    scores[lang as usize] += pts;
}

fn score_stopword(word: &str, scores: &mut [i32; LatinLang::COUNT]) {
    if EN_WORDS.contains(&word) {
        add(scores, LatinLang::English, 9);
    }
    if FR_WORDS.contains(&word) {
        add(scores, LatinLang::French, 9);
    }
    if ES_WORDS.contains(&word) {
        add(scores, LatinLang::Spanish, 9);
    }
    if DE_WORDS.contains(&word) {
        add(scores, LatinLang::German, 9);
    }
    if PT_WORDS.contains(&word) {
        add(scores, LatinLang::Portuguese, 9);
    }
    if IT_WORDS.contains(&word) {
        add(scores, LatinLang::Italian, 9);
    }
    if NL_WORDS.contains(&word) {
        add(scores, LatinLang::Dutch, 9);
    }
    if PL_WORDS.contains(&word) {
        add(scores, LatinLang::Polish, 9);
    }
    if TR_WORDS.contains(&word) {
        add(scores, LatinLang::Turkish, 9);
    }
    if VI_WORDS.contains(&word) {
        add(scores, LatinLang::Vietnamese, 9);
    }
    if ID_WORDS.contains(&word) {
        add(scores, LatinLang::Indonesian, 9);
    }
}

fn score_trigrams(word: &str, scores: &mut [i32; LatinLang::COUNT]) {
    let mut padded = String::with_capacity(word.len() + 2);
    padded.push('_');
    padded.push_str(word);
    padded.push('_');
    let chars: Vec<char> = padded.chars().collect();
    if chars.len() < 3 {
        return;
    }
    let mut buf = String::with_capacity(12);
    for w in chars.windows(3) {
        buf.clear();
        buf.push(w[0]);
        buf.push(w[1]);
        buf.push(w[2]);
        let tri = buf.as_str();
        for &(lang, table) in TRIGRAM_TABLES {
            if table.contains(&tri) {
                add(scores, lang, 3);
            }
        }
    }
}

const EN_WORDS: &[&str] = &[
    "i", "am", "is", "are", "was", "were", "be", "been", "to", "of", "in", "it", "on", "at",
    "by", "my", "we", "he", "she", "me", "us", "do", "did", "has", "had", "can", "may", "out",
    "our", "her", "him", "its", "the", "and", "you", "that", "have", "for", "not", "with",
    "this", "but", "his", "from", "they", "will", "would", "there", "their", "what", "about",
    "which", "when", "make", "like", "just", "know", "take", "into", "your", "some", "could",
    "them", "other", "than", "then", "now", "only", "hello", "hi", "hey", "yes", "yeah",
    "thanks", "thank", "please", "sorry", "welcome", "world", "today", "good", "morning",
    "night", "here", "where", "how", "why", "who", "going", "went", "live", "lives", "visited",
    "yesterday", "really", "very", "back", "right",
];

const FR_WORDS: &[&str] = &[
    "je", "tu", "il", "elle", "on", "de", "du", "le", "la", "les", "des", "une", "est", "sont",
    "dans", "pour", "pas", "que", "qui", "avec",
    "sur", "mais", "nous", "vous", "ils", "elles", "tout", "tous", "comme", "plus", "bien",
    "très", "tres", "aussi", "cette", "cet", "mon", "ton", "son", "mes", "aux", "chez", "fait",
    "suis", "avoir", "être", "etre", "bonjour", "salut", "merci", "beaucoup", "oui", "aujourd",
    "comment", "allez", "va", "ça", "soir", "demain",
];

const ES_WORDS: &[&str] = &[
    "yo", "soy", "el", "los", "las", "una", "unos", "unas", "del", "por", "para", "con", "sin",
    "sobre",
    "pero", "como", "cómo", "está", "esta", "están", "estan", "estoy", "eres", "somos", "son",
    "todo", "todos", "muy", "más", "mas", "también", "tambien", "porque", "cuando", "donde",
    "dónde", "qué", "quien", "hola", "gracias", "buenos", "buenas", "días", "dias", "noches",
    "mucho", "aqui", "aquí", "ahora", "siempre", "amigo", "amigos", "quiero", "puedo",
];

const DE_WORDS: &[&str] = &[
    "bin", "der", "die", "das", "den", "dem", "des", "und", "ist", "sind", "war", "nicht", "ich",
    "du",
    "wir", "ihr", "sie", "ein", "eine", "einen", "einem", "einer", "mit", "auf", "für", "fur",
    "von", "zu", "zum", "zur", "bei", "aus", "nach", "über", "aber", "oder", "wenn", "weil",
    "dass", "wie", "was", "wer", "wo", "hier", "heute", "morgen", "gut", "sehr", "hallo",
    "danke", "bitte", "guten", "tag", "abend", "gehen", "kann", "haben",
];

const PT_WORDS: &[&str] = &[
    "é", "os", "as", "um", "uma", "uns", "umas", "do", "da", "dos", "das", "no", "na", "nos",
    "nas",
    "não", "nao", "sim", "com", "sem", "para", "pelo", "pela", "mas", "como", "muito", "muita",
    "você", "voce", "vocês", "eu", "ele", "ela", "nós", "eles", "elas", "está", "estou",
    "estamos", "são", "sao", "foi", "tem", "tenho", "isso", "isto", "aqui", "agora", "hoje",
    "olá", "ola", "oi", "obrigado", "obrigada", "tudo", "bem", "bom", "dia", "noite",
];

const IT_WORDS: &[&str] = &[
    "il", "lo", "gli", "le", "un", "una", "uno", "del", "della", "dello", "dei", "degli",
    "delle", "nel", "nella", "che", "chi", "cui", "per", "con", "tra", "fra", "non", "più",
    "piu", "anche", "come", "dove", "quando", "perché", "perche", "sono", "sei", "siamo",
    "hanno", "questo", "questa", "questi", "quello", "tutto", "tutti", "molto", "bene", "ciao",
    "grazie", "prego", "buongiorno", "buonasera", "oggi", "domani", "qui", "sempre",
];

const NL_WORDS: &[&str] = &[
    "het", "een", "van", "dat", "voor", "met", "niet", "zijn", "ook", "maar", "om", "bij",
    "naar", "uit", "aan", "door", "over", "tot", "als", "dan", "nog", "wel", "kan", "hebben",
    "heeft", "wordt", "worden", "deze", "dit", "die", "ik", "jij", "wij", "jullie", "zij",
    "mijn", "jouw", "ons", "hier", "waar", "hoe", "wat", "wie", "vandaag", "goed", "hallo",
    "dank", "bedankt", "alsjeblieft", "goedenavond", "goedemorgen",
];

const PL_WORDS: &[&str] = &[
    "nie", "jest", "się", "sie", "jak", "ale", "czy", "tak", "już", "juz", "tylko", "może",
    "moze", "bardzo", "wszystko", "tutaj", "teraz", "dzisiaj", "jutro", "dobrze", "cześć",
    "czesc", "dziękuję", "dziekuje", "proszę", "prosze", "dzień", "dzien", "dobry", "przez",
    "przed", "gdzie", "kiedy", "dlaczego", "który", "ktory", "jestem", "jesteś", "mamy",
];

const TR_WORDS: &[&str] = &[
    "ve", "bir", "bu", "için", "icin", "ile", "ama", "çok", "cok", "daha", "gibi", "kadar",
    "sonra", "önce", "once", "olan", "olarak", "değil", "degil", "var", "yok", "ben", "sen",
    "biz", "siz", "onlar", "nasıl", "nasil", "neden", "nerede", "şimdi", "simdi", "bugün",
    "bugun", "merhaba", "selam", "teşekkür", "tesekkur", "teşekkürler", "lütfen", "lutfen",
    "evet", "hayır", "hayir", "güzel", "guzel", "iyi", "günler",
];

const VI_WORDS: &[&str] = &[
    "và", "của", "là", "có", "không", "khong", "được", "duoc", "trong", "cho", "với", "này",
    "những", "các", "một", "người", "tôi", "bạn", "chúng", "anh", "chị", "em", "rất", "nhiều",
    "khi", "nào", "đây", "đó", "tại", "về", "để", "như", "cũng", "đã", "đang", "sẽ", "xin",
    "chào", "chao", "cảm", "ơn", "hôm", "nay", "vui", "lắm",
];

const ID_WORDS: &[&str] = &[
    "yang", "dan", "ini", "itu", "untuk", "dengan", "tidak", "dari", "pada", "adalah", "dalam",
    "bisa", "akan", "sudah", "belum", "juga", "atau", "tapi", "tetapi", "karena", "kalau",
    "jika", "saya", "aku", "kamu", "anda", "kita", "kami", "mereka", "dia", "apa", "siapa",
    "dimana", "kapan", "bagaimana", "kenapa", "halo", "selamat", "pagi", "siang", "malam",
    "terima", "kasih", "tolong", "maaf", "baik", "hari", "sekarang", "semua", "sangat",
];

const TRIGRAM_TABLES: &[(LatinLang, &[&str])] = &[
    (
        LatinLang::English,
        &[
            "_th", "the", "he_", "ing", "ng_", "and", "nd_", "ion", "tio", "for", "you", "tha",
            "hat", "his", "her", "ere", "ver", "igh", "ght", "oul", "_wh", "whi", "wit", "ith",
        ],
    ),
    (
        LatinLang::French,
        &[
            "ent", "nt_", "les", "es_", "des", "que", "ue_", "ion", "ait", "ais", "eux", "eau",
            "our", "ous", "est", "ons", "ez_", "aux", "che", "vou", "nou", "bon", "mer", "tou",
        ],
    ),
    (
        LatinLang::Spanish,
        &[
            "que", "ión", "ado", "ida", "est", "sta", "los", "las", "por", "par", "ara", "con",
            "ent", "nte", "cia", "aci", "ero", "mos", "os_", "as_", "bue", "gra", "hol", "muy",
        ],
    ),
    (
        LatinLang::German,
        &[
            "sch", "ich", "ch_", "ein", "ung", "ng_", "der", "die", "das", "und", "den", "gen",
            "ten", "ver", "ber", "ter", "che", "cht", "hei", "kei", "auf", "aus", "mit", "nic",
        ],
    ),
    (
        LatinLang::Portuguese,
        &[
            "ção", "ões", "nha", "nho", "lha", "lho", "que", "ent", "ado", "dos", "das", "com",
            "par", "est", "voc", "mui", "obr", "tud", "bem", "por", "uma", "iss", "mos", "nte",
        ],
    ),
    (
        LatinLang::Italian,
        &[
            "gli", "che", "zio", "ion", "ell", "lla", "llo", "per", "con", "non", "del", "nel",
            "tti", "tto", "tta", "sta", "sto", "son", "ono", "cia", "gra", "buo", "chi", "ghi",
        ],
    ),
    (
        LatinLang::Dutch,
        &[
            "ijk", "een", "van", "het", "oor", "aar", "aan", "uit", "nie", "iet", "sch", "cht",
            "den", "gen", "ing", "ver", "ter", "ouw", "euv", "oei", "oed", "dan", "bed", "maa",
        ],
    ),
    (
        LatinLang::Polish,
        &[
            "nie", "prz", "rze", "cze", "sze", "dzi", "cie", "kie", "ieg", "ego", "owy", "owa",
            "ści", "jes", "est", "bar", "wsz", "tut", "ter", "dob", "pro", "kto", "gdz", "dla",
        ],
    ),
    (
        LatinLang::Turkish,
        &[
            "lar", "ler", "yor", "iyo", "mak", "mek", "dan", "den", "tan", "ten", "bir", "içi",
            "çin", "gib", "kad", "son", "mer", "rha", "hab", "teş", "şek", "kür", "güz", "nas",
        ],
    ),
    (
        LatinLang::Vietnamese,
        &[
            "ng_", "_ng", "nh_", "_nh", "ch_", "_ch", "tr_", "_tr", "khô", "hôn", "ông", "đượ",
            "ược", "của", "ngư", "ười", "xin", "chà", "hào", "cảm", "hôm", "nay", "bạn", "tôi",
        ],
    ),
    (
        LatinLang::Indonesian,
        &[
            "ang", "ng_", "nya", "ya_", "kan", "an_", "men", "ber", "ter", "per", "yan", "dan",
            "tid", "dak", "unt", "tuk", "den", "gan", "say", "kam", "sel", "lam", "mat", "kas",
        ],
    ),
];

#[cfg(test)]
mod tests {
    use super::detect_language;

    #[test]
    fn preserves_non_latin_script_detection() {
        assert_eq!(detect_language("こんにちは世界"), Some("Japanese"));
        assert_eq!(detect_language("안녕하세요 반갑습니다"), Some("Korean"));
        assert_eq!(detect_language("你好世界今天天气很好"), Some("Chinese"));
        assert_eq!(detect_language("Привет, как дела?"), Some("Russian"));
        assert_eq!(detect_language("مرحبا بالعالم"), Some("Arabic"));
        assert_eq!(detect_language("Γειά σου κόσμε"), Some("Greek"));
        assert_eq!(detect_language("สวัสดีครับ"), Some("Thai"));
        assert_eq!(detect_language("12345 !!!"), None);
    }

    #[test]
    fn classifies_latin_languages_statistically_with_and_without_diacritics() {
        let cases = [
            ("Hello world, how are you doing today?", "English"),
            ("Thanks for joining the world, I'll be right back.", "English"),
            ("Bonjour tout le monde, comment allez-vous aujourd'hui ?", "French"),
            ("Salut, merci beaucoup pour cette soirée avec nous.", "French"),
            ("Hola amigos, ¿cómo están todos hoy? Muchas gracias.", "Spanish"),
            ("Hola, gracias por venir con nosotros para jugar hoy.", "Spanish"),
            ("Hallo zusammen, wie geht es euch heute? Danke schön!", "German"),
            ("Ich bin heute hier und wir spielen zusammen mit Freunden.", "German"),
            ("Olá pessoal, tudo bem com vocês hoje? Muito obrigado!", "Portuguese"),
            ("Oi amigos, estou muito bem hoje, obrigado por tudo.", "Portuguese"),
            ("Ciao a tutti, come state oggi? Grazie mille per questo!", "Italian"),
            ("Buongiorno, sono molto contento di essere qui con voi.", "Italian"),
            ("Hallo allemaal, hoe gaat het vandaag met jullie? Bedankt!", "Dutch"),
            ("Cześć wszystkim, jak się dzisiaj macie? Bardzo dziękuję!", "Polish"),
            ("Merhaba arkadaşlar, bugün nasılsınız? Çok teşekkürler!", "Turkish"),
            ("Xin chào các bạn, hôm nay các bạn có vui không?", "Vietnamese"),
            ("Halo semuanya, terima kasih banyak sudah datang hari ini!", "Indonesian"),
        ];
        for (sample, expected) in cases {
            assert_eq!(
                detect_language(sample),
                Some(expected),
                "misclassified sample: {sample}"
            );
        }
    }

    #[test]
    fn short_ambiguous_ascii_falls_back_to_english() {
        assert_eq!(detect_language("Hello world"), Some("English"));
        assert_eq!(detect_language("VRChat"), Some("English"));
        assert_eq!(detect_language("OK"), Some("English"));
        // Exact score ties between non-English languages must fall back to English.
        assert_eq!(detect_language("con"), Some("English"));
        assert_eq!(detect_language("quest"), Some("English"));
    }

    #[test]
    fn handles_uppercase_german_eszett_and_english_sentences_with_foreign_place_names() {
        assert_eq!(detect_language("Straße"), Some("German"));
        assert_eq!(detect_language("STRAẞE"), Some("German"));

        // English sentences containing accented foreign place names stay English.
        assert_eq!(detect_language("I am from São Paulo"), Some("English"));
        assert_eq!(detect_language("I'm from São Paulo"), Some("English"));
        assert_eq!(detect_language("He lives in Zürich and visited München"), Some("English"));
        assert_eq!(detect_language("We met at a café in Paris"), Some("English"));

        // Non-English sentences containing foreign place names still classify accurately.
        assert_eq!(detect_language("São Paulo é muito bonito hoje"), Some("Portuguese"));
        assert_eq!(detect_language("Ich bin aus São Paulo"), Some("German"));
        assert_eq!(detect_language("Je viens de São Paulo"), Some("French"));
        assert_eq!(detect_language("Yo soy de São Paulo"), Some("Spanish"));
    }
}
