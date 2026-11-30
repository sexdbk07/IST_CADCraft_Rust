//! Commands are English. This only catches what a Vietnamese input method does to an English
//! command name typed while it is still on: Telex turns keys into accents as they are typed
//! (`circle` comes out as "cỉcle", `explode` as "ẽplode"), so the name nothing knows is read back
//! as the keys that made it. Commands, aliases, custom commands and LISP commands always come
//! first; a word without Vietnamese letters is never changed.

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

/// Most spellings tried for one word.
const MAX_CANDIDATES: usize = 64;

/// The key sequences Telex could have turned into `word`, lower case: each vowel mark as its keys
/// (â → aa, ă/ơ/ư → aw/ow/uw, đ → dd) and each tone key (s f r x j) typed anywhere from just after
/// its vowel to the end of the word ("cỉcle" → "circle", "cicrle", "ciclre", …), then the word
/// without its accents. Empty for a word without Vietnamese letters.
pub fn telex_spellings(word: &str) -> Vec<String> {
    if !has_vietnamese(word) {
        return Vec::new();
    }
    // The letters with their marks spelled out, and where each tone key could go.
    let mut base: Vec<char> = Vec::new();
    let mut tones: Vec<(usize, char)> = Vec::new();
    for c in word.to_lowercase().chars() {
        match c {
            'đ' => base.extend(['d', 'd']),
            c => match vowel(c) {
                Some((b, m, t)) => {
                    base.push(b);
                    match m {
                        '^' => base.push(b),
                        '(' | '+' => base.push('w'),
                        _ => {}
                    }
                    if t != ' ' {
                        tones.push((base.len(), t));
                    }
                }
                None => base.push(c),
            },
        }
    }
    let mut out: Vec<String> = Vec::new();
    match tones.as_slice() {
        [] => out.push(base.iter().collect()),
        // One tone (the usual case): its key at every place from its vowel to the end.
        [(from, t)] => {
            for at in *from..=base.len() {
                let mut v = base.clone();
                v.insert(at, *t);
                out.push(v.into_iter().collect());
            }
        }
        // Several: each key right after its vowel, and all at the end.
        many => {
            let mut v = base.clone();
            for (k, (at, t)) in many.iter().enumerate() {
                v.insert(at + k, *t);
            }
            out.push(v.into_iter().collect());
            let mut end: String = base.iter().collect();
            end.extend(many.iter().map(|(_, t)| *t));
            out.push(end);
        }
    }
    out.push(strip(&word.to_lowercase()));
    out.dedup();
    out.truncate(MAX_CANDIDATES);
    out
}

/// The command name an English name typed with a Vietnamese input method on stands for: the
/// first of its [`telex_spellings`] that `known` says runs. `None` for a word without Vietnamese
/// letters, which is never changed.
pub fn resolve(word: &str, known: &dyn Fn(&str) -> bool) -> Option<String> {
    telex_spellings(word).into_iter().find(|w| known(w))
}

/// Command names starting with one of the [`telex_spellings`] of `prefix` (for AutoComplete).
pub fn commands_starting(prefix: &str) -> Vec<&'static str> {
    let forms = telex_spellings(prefix);
    let mut out: Vec<&'static str> = super::command_specs()
        .iter()
        .filter(|c| !c.id.contains('.') && forms.iter().any(|f| c.id.starts_with(f.as_str()) || c.aliases.iter().any(|a| a.eq_ignore_ascii_case(f))))
        .map(|c| c.id)
        .collect();
    out.sort_by_key(|id| (id.len(), *id));
    out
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
    fn vietnamese_input_method_slips_are_read_as_their_keys() {
        let known = |w: &str| find_command(w).is_some();
        // English names typed with Telex still on.
        assert_eq!(resolve("cỉcle", &known).as_deref(), Some("circle"));
        assert_eq!(resolve("ẽplode", &known).as_deref(), Some("explode"));
        assert_eq!(resolve("lĩne", &known).as_deref(), Some("line"), "or just the accents dropped");
        assert_eq!(resolve("đimlinear", &known).as_deref(), Some("dimlinear"), "dd typed for d");
        // Vietnamese words are not commands, and plain words are never changed.
        assert_eq!(resolve("tròn", &known), None);
        assert_eq!(resolve("tron", &known), None);
        assert!(telex_spellings("circle").is_empty());
        assert!(commands_starting("cỉc").contains(&"circle"));
        assert_eq!(strip("Đường Tròn"), "Duong Tron");
        assert_eq!(edit_distance("cirle", "circle", 2), 1);
        assert!(edit_distance("zzzz", "circle", 2) > 2);
    }
}
