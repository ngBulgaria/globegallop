//! Display names chosen by players: one set of rules for the lobby (client)
//! and the server, which checks every name it is sent.

/// Shortest and longest display name, in characters.
pub const NAME_MIN: usize = 2;
pub const NAME_MAX: usize = 16;

/// Word pieces a name may not contain (compared as [`name_key`] does and with
/// digits read as letters, so spacing, punctuation, "4dm1n" or a Cyrillic "а"
/// can't hide them). Also names that pretend to
/// speak for the game. Kept short: substrings also catch innocent words.
const BLOCKED: &[&str] = &[
    "fuck",
    "shit",
    "cunt",
    "nigg",
    "fagg",
    "nazi",
    "hitler",
    "whore",
    "slut",
    "bitch",
    "penis",
    "pussy",
    "admin",
    "moderator",
    "official",
];

/// The name as it will be shown (spaces trimmed and collapsed), or `None`
/// if it breaks the rules: 2-16 characters of letters, digits, spaces and
/// `- _ . '`, at least one letter or digit, nothing from the blocked list.
pub fn clean_name(raw: &str) -> Option<String> {
    let name = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let len = name.chars().count();
    if !(NAME_MIN..=NAME_MAX).contains(&len) {
        return None;
    }
    let allowed = |c: char| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.' | '\'');
    if !name.chars().all(allowed) || !name.chars().any(char::is_alphanumeric) {
        return None;
    }
    let letters: String = name_key(&name)
        .chars()
        .map(|c| match c {
            '3' => 'e',
            '4' => 'a',
            '5' => 's',
            '7' => 't',
            c => c, // `name_key` has done 0 and 1
        })
        .collect();
    if BLOCKED.iter().any(|w| letters.contains(&name_key(w))) {
        return None;
    }
    Some(name)
}

/// The form two names are compared in: names that differ only in case,
/// spacing, punctuation or lookalike letters count as the same name, so
/// nobody can wear a copy of someone's locked name ("Аda" with a Cyrillic
/// "А", "Àda", "AdA", "Ada1" vs "Adal"). See [`fold`].
pub fn name_key(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .flat_map(fold)
        .collect()
}

/// One lowercase letter or digit as the plain Latin letters it looks like.
/// A hand-written table of the common cases (no Unicode tables in the
/// crate): Latin letters with accents, Cyrillic and Greek lookalikes,
/// fullwidth, circled, mathematical and small capital forms, and the digits and letters that share a shape in many
/// fonts (`0`/`o`, `1`/`l`/`i`, `I`/`l` after lowercasing). Anything else
/// stays as it is.
fn fold(c: char) -> impl Iterator<Item = char> {
    // Two letters for one.
    let (plain, extra) = match c {
        'ß' => ('s', Some('s')),
        'æ' => ('a', Some('e')),
        'œ' => ('o', Some('e')),
        c => (fold_one(c), None),
    };
    std::iter::once(plain).chain(extra)
}

/// Letters and digits that Unicode has once more in another style, as the
/// plain ones.
fn unstyled(c: char) -> char {
    const SMALL_CAPITALS: &str = "ᴀʙᴄᴅᴇꜰɢʜɪᴊᴋʟᴍɴᴏᴘꞯʀꜱᴛᴜᴠᴡxʏᴢ";
    let nth = |first: u8, n: u32| char::from(first + n as u8);
    let n = c as u32;
    match n {
        0xff41..=0xff5a => nth(b'a', n - 0xff41), // fullwidth
        0xff10..=0xff19 => nth(b'0', n - 0xff10),
        0x24d0..=0x24e9 => nth(b'a', n - 0x24d0), // circled
        // Mathematical bold, italic, script, ...: capitals and small
        // letters in turn, then digits.
        0x1d400..=0x1d6a3 => nth(b'a', (n - 0x1d400) % 26),
        0x1d7ce..=0x1d7ff => nth(b'0', (n - 0x1d7ce) % 10),
        _ if !c.is_ascii() => {
            (SMALL_CAPITALS.chars().position(|s| s == c)).map_or(c, |k| nth(b'a', k as u32))
        }
        _ => c,
    }
}

fn fold_one(c: char) -> char {
    match unstyled(c) {
        // Latin with accents.
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => 'a',
        'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => 'c',
        'ď' | 'đ' | 'ð' => 'd',
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => 'e',
        'ĝ' | 'ğ' | 'ġ' | 'ģ' => 'g',
        'ĥ' | 'ħ' => 'h',
        'ì' | 'í' | 'î' | 'ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ı' => 'l',
        'ĵ' => 'j',
        'ķ' => 'k',
        'ĺ' | 'ļ' | 'ľ' | 'ŀ' | 'ł' => 'l',
        'ñ' | 'ń' | 'ņ' | 'ň' => 'n',
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ŏ' | 'ő' => 'o',
        'ŕ' | 'ŗ' | 'ř' => 'r',
        'ś' | 'ŝ' | 'ş' | 'š' => 's',
        'ţ' | 'ť' | 'ŧ' => 't',
        'ù' | 'ú' | 'û' | 'ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => 'u',
        'ŵ' => 'w',
        'ý' | 'ÿ' | 'ŷ' => 'y',
        'ź' | 'ż' | 'ž' => 'z',
        // Cyrillic lookalikes.
        'а' => 'a',
        'в' => 'b',
        'е' | 'ё' => 'e',
        'һ' | 'н' => 'h',
        'і' | 'ї' | 'ӏ' => 'l',
        'ј' => 'j',
        'к' => 'k',
        'м' => 'm',
        'о' => 'o',
        'р' => 'p',
        'ԛ' => 'q',
        'с' => 'c',
        'ѕ' => 's',
        'т' => 't',
        'у' => 'y',
        'ԝ' => 'w',
        'х' => 'x',
        'ԁ' => 'd',
        // Greek lookalikes.
        'α' => 'a',
        'β' => 'b',
        'ε' => 'e',
        'η' => 'n',
        'ι' => 'l',
        'κ' => 'k',
        'ν' => 'v',
        'ο' => 'o',
        'ρ' => 'p',
        'τ' => 't',
        'υ' => 'u',
        'χ' => 'x',
        // Same shape in many fonts.
        '0' => 'o',
        '1' | 'i' => 'l',
        c => c,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trims_and_collapses_spaces() {
        assert_eq!(clean_name("  Swift   Rider "), Some("Swift Rider".into()));
        assert_eq!(clean_name("Ada"), Some("Ada".into()));
        assert_eq!(clean_name("Zoë-K."), Some("Zoë-K.".into()));
        assert_eq!(clean_name("O'Hara_99"), Some("O'Hara_99".into()));
    }

    #[test]
    fn length_is_counted_in_characters() {
        assert_eq!(clean_name("A"), None);
        assert_eq!(clean_name(""), None);
        assert_eq!(clean_name("   "), None);
        assert!(clean_name(&"x".repeat(NAME_MAX)).is_some());
        assert_eq!(clean_name(&"x".repeat(NAME_MAX + 1)), None);
        // 16 two-byte characters are fine.
        assert!(clean_name(&"é".repeat(NAME_MAX)).is_some());
    }

    #[test]
    fn rejects_odd_characters() {
        for bad in ["<script>", "a\u{202e}b", "emoji🐎", "--", "a/b", "x@y"] {
            assert_eq!(clean_name(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn players_cant_wear_the_bot_mark() {
        // Bots are shown with ™ after their name (M15 E); no player name can carry it.
        for bad in ["Swift Lark™", "™", "Ada ™", "Ada(TM)"] {
            assert_eq!(clean_name(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn rejects_blocked_words_even_disguised() {
        for bad in ["Admin", "the a.d.m.i.n", "N4zi rider", "sh1t", "Adm1n 7"] {
            assert_eq!(clean_name(bad), None, "{bad:?}");
        }
        // Letters from elsewhere that look the same.
        for bad in [
            "\u{430}dmin",                                   // Cyrillic а
            "\u{e0}dmin",                                    // à
            "off\u{456}cial",                                // Cyrillic і
            "\u{ff21}dm\u{ff49}n",                           // fullwidth Ａ, ｉ
            "\u{1d41a}\u{1d41d}\u{1d426}\u{1d422}\u{1d427}", // mathematical bold
            "ⓐdmin",
            "ᴀᴅᴍɪɴ",
        ] {
            assert_eq!(clean_name(bad), None, "{bad:?}");
        }
        for fine in [
            "Grape Hoof",
            "Надя",
            "Ада Конь",
            "Ελένη",
            "Zoë 1357",
            "小明",
        ] {
            assert!(clean_name(fine).is_some(), "{fine:?}");
        }
    }

    #[test]
    fn keys_ignore_case_and_punctuation() {
        assert_eq!(name_key("Swift Rider"), name_key("swift-rider"));
        assert_ne!(name_key("Swift Rider"), name_key("Swift Riders"));
    }

    #[test]
    fn lookalike_letters_make_the_same_key() {
        let ada = name_key("Ada");
        for copy in [
            "\u{410}da",           // Cyrillic А
            "Ad\u{430}",           // Cyrillic а
            "\u{391}da",           // Greek Α (lowercases to α)
            "Àdá",                 // accents
            "\u{ff21}\u{ff44}a",   // fullwidth Ａｄ
            "\u{1d400}\u{1d41d}a", // mathematical bold 𝐀𝐝
        ] {
            assert!(clean_name(copy).is_some(), "{copy:?} is a valid name");
            assert_eq!(name_key(copy), ada, "{copy:?}");
        }
        // I, l, i and 1 share a shape; so do O and 0.
        assert_eq!(name_key("BilI"), name_key("Bill"));
        assert_eq!(name_key("B1ll"), name_key("Bill"));
        assert_eq!(name_key("B\u{ff49}ll"), name_key("Bill")); // fullwidth ｉ
        assert_eq!(name_key("R0an"), name_key("Roan"));
        assert_eq!(name_key("Straße"), name_key("Strasse"));
        assert_eq!(name_key("Сосо"), name_key("Coco")); // all Cyrillic
        // Different names stay different.
        assert_ne!(name_key("Ada"), name_key("Adam"));
        assert_ne!(name_key("Bill"), name_key("Bell"));
        assert_ne!(name_key("Рёнгу"), name_key("Ada"));
    }
}
