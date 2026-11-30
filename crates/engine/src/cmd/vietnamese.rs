//! Vietnamese at the command line: a command name typed with a Vietnamese input method still on
//! ("pẻ" is "per" in Telex), typed without its accents, or a Vietnamese command word ("tròn" is
//! CIRCLE, "xóa" ERASE). Commands, aliases, custom commands and LISP commands always come first;
//! this only reads a word nothing else knows.

use super::find_command;

/// Precomposed vowels: the letter, its base letter, its vowel mark (`^` circumflex, `(` breve,
/// `+` horn, ` ` none) and its tone (Telex keys: `s` acute, `f` grave, `r` hook, `x` tilde,
/// `j` dot below, ` ` none).
const VOWELS: &[(char, char, char, char)] = &[
    ('À','A',' ','f'), ('Á','A',' ','s'), ('Â','A','^',' '), ('Ã','A',' ','x'), ('È','E',' ','f'), ('É','E',' ','s'), ('Ê','E','^',' '),
    ('Ì','I',' ','f'), ('Í','I',' ','s'), ('Î','I','^',' '), ('Ò','O',' ','f'), ('Ó','O',' ','s'), ('Ô','O','^',' '), ('Õ','O',' ','x'),
    ('Ù','U',' ','f'), ('Ú','U',' ','s'), ('Û','U','^',' '), ('Ý','Y',' ','s'), ('à','a',' ','f'), ('á','a',' ','s'), ('â','a','^',' '),
    ('ã','a',' ','x'), ('è','e',' ','f'), ('é','e',' ','s'), ('ê','e','^',' '), ('ì','i',' ','f'), ('í','i',' ','s'), ('î','i','^',' '),
    ('ò','o',' ','f'), ('ó','o',' ','s'), ('ô','o','^',' '), ('õ','o',' ','x'), ('ù','u',' ','f'), ('ú','u',' ','s'), ('û','u','^',' '),
    ('ý','y',' ','s'), ('Ă','A','(',' '), ('ă','a','(',' '), ('Ĕ','E','(',' '), ('ĕ','e','(',' '), ('Ĩ','I',' ','x'), ('ĩ','i',' ','x'),
    ('Ĭ','I','(',' '), ('ĭ','i','(',' '), ('Ŏ','O','(',' '), ('ŏ','o','(',' '), ('Ũ','U',' ','x'), ('ũ','u',' ','x'), ('Ŭ','U','(',' '),
    ('ŭ','u','(',' '), ('Ŷ','Y','^',' '), ('ŷ','y','^',' '), ('Ơ','O','+',' '), ('ơ','o','+',' '), ('Ư','U','+',' '), ('ư','u','+',' '),
    ('Ạ','A',' ','j'), ('ạ','a',' ','j'), ('Ả','A',' ','r'), ('ả','a',' ','r'), ('Ấ','A','^','s'), ('ấ','a','^','s'), ('Ầ','A','^','f'),
    ('ầ','a','^','f'), ('Ẩ','A','^','r'), ('ẩ','a','^','r'), ('Ẫ','A','^','x'), ('ẫ','a','^','x'), ('Ậ','A','^','j'), ('ậ','a','^','j'),
    ('Ắ','A','(','s'), ('ắ','a','(','s'), ('Ằ','A','(','f'), ('ằ','a','(','f'), ('Ẳ','A','(','r'), ('ẳ','a','(','r'), ('Ẵ','A','(','x'),
    ('ẵ','a','(','x'), ('Ặ','A','(','j'), ('ặ','a','(','j'), ('Ẹ','E',' ','j'), ('ẹ','e',' ','j'), ('Ẻ','E',' ','r'), ('ẻ','e',' ','r'),
    ('Ẽ','E',' ','x'), ('ẽ','e',' ','x'), ('Ế','E','^','s'), ('ế','e','^','s'), ('Ề','E','^','f'), ('ề','e','^','f'), ('Ể','E','^','r'),
    ('ể','e','^','r'), ('Ễ','E','^','x'), ('ễ','e','^','x'), ('Ệ','E','^','j'), ('ệ','e','^','j'), ('Ỉ','I',' ','r'), ('ỉ','i',' ','r'),
    ('Ị','I',' ','j'), ('ị','i',' ','j'), ('Ọ','O',' ','j'), ('ọ','o',' ','j'), ('Ỏ','O',' ','r'), ('ỏ','o',' ','r'), ('Ố','O','^','s'),
    ('ố','o','^','s'), ('Ồ','O','^','f'), ('ồ','o','^','f'), ('Ổ','O','^','r'), ('ổ','o','^','r'), ('Ỗ','O','^','x'), ('ỗ','o','^','x'),
    ('Ộ','O','^','j'), ('ộ','o','^','j'), ('Ớ','O','+','s'), ('ớ','o','+','s'), ('Ờ','O','+','f'), ('ờ','o','+','f'), ('Ở','O','+','r'),
    ('ở','o','+','r'), ('Ỡ','O','+','x'), ('ỡ','o','+','x'), ('Ợ','O','+','j'), ('ợ','o','+','j'), ('Ụ','U',' ','j'), ('ụ','u',' ','j'),
    ('Ủ','U',' ','r'), ('ủ','u',' ','r'), ('Ứ','U','+','s'), ('ứ','u','+','s'), ('Ừ','U','+','f'), ('ừ','u','+','f'), ('Ử','U','+','r'),
    ('ử','u','+','r'), ('Ữ','U','+','x'), ('ữ','u','+','x'), ('Ự','U','+','j'), ('ự','u','+','j'), ('Ỳ','Y',' ','f'), ('ỳ','y',' ','f'),
    ('Ỵ','Y',' ','j'), ('ỵ','y',' ','j'), ('Ỷ','Y',' ','r'), ('ỷ','y',' ','r'), ('Ỹ','Y',' ','x'), ('ỹ','y',' ','x'),
];

fn vowel(c: char) -> Option<(char, char, char)> {
    VOWELS.iter().find(|v| v.0 == c).map(|v| (v.1, v.2, v.3))
}

/// Whether `word` has letters with Vietnamese accents (or đ).
pub fn has_vietnamese(word: &str) -> bool {
    word.chars().any(|c| matches!(c, 'đ' | 'Đ') || vowel(c).is_some())
}

/// `word` without its accents: "Tròn" → "Tron", "đường" → "duong".
pub fn strip(word: &str) -> String {
    word.chars()
        .map(|c| match c {
            'đ' => 'd',
            'Đ' => 'D',
            c => vowel(c).map_or(c, |v| v.0),
        })
        .collect()
}

/// The keys Telex turns into `word`: "pẻ" → "per", "đường" → "dduwowngf" (the tone key at the
/// word's end, where it is usually typed).
pub fn telex(word: &str) -> String {
    let mut out = String::new();
    let mut tones = String::new();
    for c in word.chars() {
        match c {
            'đ' => out.push_str("dd"),
            'Đ' => out.push_str("DD"),
            c => match vowel(c) {
                Some((b, m, t)) => {
                    out.push(b);
                    match m {
                        '^' => out.push(b),
                        '(' | '+' => out.push(if b.is_uppercase() { 'W' } else { 'w' }),
                        _ => {}
                    }
                    if t != ' ' {
                        tones.push(t);
                    }
                }
                None => out.push(c),
            },
        }
    }
    out.push_str(&tones);
    out
}

/// Vietnamese command words (written without accents, no spaces) and the commands they name.
pub const WORDS: &[(&str, &str)] = &[
    ("duong", "line"),
    ("duongthang", "line"),
    ("doanthang", "line"),
    ("datuyen", "pline"),
    ("duongdagiac", "pline"),
    ("tron", "circle"),
    ("hinhtron", "circle"),
    ("duongtron", "circle"),
    ("cung", "arc"),
    ("cungtron", "arc"),
    ("chunhat", "rectang"),
    ("hinhchunhat", "rectang"),
    ("xoa", "erase"),
    ("dichchuyen", "move"),
    ("dichuyen", "move"),
    ("doi", "move"),
    ("saochep", "copy"),
    ("nhanban", "copy"),
    ("xoay", "rotate"),
    ("tile", "scale"),
    ("guong", "mirror"),
    ("doixung", "mirror"),
    ("cat", "trim"),
    ("catbo", "trim"),
    ("keodai", "extend"),
    ("noidai", "extend"),
    ("nodai", "extend"),
    ("songsong", "offset"),
    ("lech", "offset"),
    ("bogoc", "fillet"),
    ("vatgoc", "chamfer"),
    ("lop", "layer"),
    ("chu", "text"),
    ("vanban", "text"),
    ("chunhieudong", "mtext"),
    ("khoangcach", "dist"),
    ("thuoctinh", "properties"),
    ("hoantac", "undo"),
    ("lamlai", "redo"),
    ("luu", "qsave"),
    ("phongto", "zoom"),
    ("thunho", "zoom"),
    ("thuphong", "zoom"),
    ("keo", "pan"),
    ("tomau", "hatch"),
    ("gachchan", "hatch"),
    ("matcat", "hatch"),
    ("khoi", "block"),
    ("chenkhoi", "insert"),
    ("mang", "array"),
    ("donrac", "overkill"),
    ("lamsach", "overkill"),
    ("dagiac", "polygon"),
    ("canchinh", "align"),
    ("danhsach", "list"),
    ("duongcong", "spline"),
    ("chiadeu", "divide"),
    ("chiadoan", "measure"),
    ("locdoituong", "qselect"),
    ("elip", "ellipse"),
    ("vanhkhan", "donut"),
    ("vanhat", "donut"),
    ("daochieu", "reverse"),
    ("dan", "pasteclip"),
    ("kichthuoc", "dim"),
    ("ghichu", "mleader"),
    ("phatan", "explode"),
    ("noi", "join"),
    ("gian", "stretch"),
    ("dientich", "area"),
    ("diem", "point"),
    ("in", "plot"),
    ("bang", "table"),
];

/// The command a Vietnamese command word names, if it is one (accents and case ignored).
pub fn command_word(word: &str) -> Option<&'static str> {
    let w = strip(word).to_lowercase();
    WORDS.iter().find(|(p, c)| *p == w && find_command(c).is_some()).map(|(_, c)| *c)
}

/// Commands whose Vietnamese command word starts with `prefix` (two letters or more, accents
/// ignored), for AutoComplete: (word, command).
pub fn words_starting(prefix: &str) -> Vec<(&'static str, &'static str)> {
    let p = strip(prefix).to_lowercase();
    if p.chars().count() < 2 {
        return Vec::new();
    }
    WORDS.iter().filter(|(w, c)| w.starts_with(&p) && find_command(c).is_some()).copied().collect()
}

/// What `word` stands for when nothing else knows it: a Vietnamese command word, or a command
/// name typed with Vietnamese accents (as Telex keys, or without the accents). `known` tells
/// whether a spelling names something that runs (a command, an alias).
pub fn resolve(word: &str, known: &dyn Fn(&str) -> bool) -> Option<String> {
    let accents = has_vietnamese(word);
    let plain = strip(word).to_lowercase();
    if !accents && plain.chars().count() < 3 {
        return None;
    }
    if let Some(c) = command_word(word) {
        return Some(c.to_string());
    }
    if accents {
        for cand in [telex(word).to_lowercase(), plain] {
            if known(&cand) {
                return Some(cand);
            }
        }
    }
    None
}

/// How many single-letter edits turn `a` into `b` (Levenshtein), capped at `max + 1`.
pub fn edit_distance(a: &str, b: &str, max: usize) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    if a.len().abs_diff(b.len()) > max {
        return max + 1;
    }
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut cur = vec![i + 1; b.len() + 1];
        for (j, cb) in b.iter().enumerate() {
            let sub = prev[j] + usize::from(ca != cb);
            cur[j + 1] = sub.min(prev[j + 1] + 1).min(cur[j] + 1);
        }
        prev = cur;
    }
    prev[b.len()].min(max + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vietnamese_words_and_telex_reach_commands() {
        assert_eq!(strip("Đường Tròn"), "Duong Tron");
        assert_eq!(telex("pẻ"), "per");
        assert_eq!(telex("đường"), "dduwowngf");
        assert_eq!(command_word("tròn"), Some("circle"));
        assert_eq!(command_word("XÓA"), Some("erase"));
        let known = |w: &str| find_command(w).is_some();
        assert_eq!(resolve("dịch chuyển".replace(' ', "").as_str(), &known).as_deref(), Some("move"));
        // A command name typed with the Vietnamese input method on: "pẻf" is PERF's keys.
        assert_eq!(resolve("lĩne", &known).as_deref(), Some("line"), "accents dropped");
        assert_eq!(resolve("ab", &known), None, "short plain words are left alone");
        assert!(words_starting("tro").iter().any(|(_, c)| *c == "circle"));
        assert_eq!(edit_distance("cirle", "circle", 2), 1);
        assert!(edit_distance("zzzz", "circle", 2) > 2);
    }
}
