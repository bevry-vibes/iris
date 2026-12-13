//! Is this draft romanized Hindi? The half of the Windows language check that needs no
//! dictionary: what the draft's own words say (`spelling_win` asks Windows' dictionaries for the
//! rest, and sends the answer with each check). Window-free and built everywhere, so its rules
//! are tested on the Mac too.
#![cfg_attr(not(windows), allow(dead_code))]

/// What a draft's own words settle, without a dictionary: `Ok(true)` for a non-Latin script,
/// `Ok(false)` when it's too short, has too few Hindi words, or has none that are only Hindi, and
/// `Err((words, hinglish))` only when the English dictionaries have to decide.
pub fn precheck(text: &str) -> Result<bool, (Vec<String>, f64)> {
    let letters: Vec<char> = text.chars().filter(|c| c.is_alphabetic()).collect();
    if letters.len() < 8 {
        return Ok(false);
    }
    let latin = letters.iter().filter(|c| (**c as u32) < 0x250).count();
    if (latin as f64) / (letters.len() as f64) < 0.6 {
        return Ok(true);
    }
    let words: Vec<String> = text.split(|c: char| !c.is_alphabetic() && c != '\'' && c != '\u{2019}')
        .filter(|w| w.chars().count() > 1 && !w.chars().next().is_some_and(char::is_uppercase))
        .map(|w| w.replace('\u{2019}', "'"))
        .collect();
    if words.len() < 4 {
        return Ok(false);
    }
    let mut hindi = 0usize;
    let mut only_hindi = false;
    for word in &words {
        let lower = word.to_lowercase();
        if HINGLISH.binary_search(&lower.as_str()).is_ok() {
            hindi += 1;
            only_hindi |= ENGLISH_TOO.binary_search(&lower.as_str()).is_err();
        }
    }
    // "hi hello listem nice" is English with a typo, not Hindi: "hi", "log", "ya" and the like are
    // English words too, so they count only beside a word that can't be English. Without this a
    // greeting and one misspelling were enough to translate the draft instead of fixing it.
    if !only_hindi {
        return Ok(false);
    }
    let hinglish = hindi as f64 / words.len() as f64;
    // Neither threshold in `reads_as_hindi` can be met when hinglish < 0.08; skip the
    // dictionaries on plain English drafts.
    if hinglish < 0.08 {
        return Ok(false);
    }
    Err((words, hinglish))
}

/// The dictionaries' half: `hinglish` is the share of the draft's words that are Hindi, `unknown`
/// the share no English dictionary knows.
///
/// Tuned on 3,214 drafts against the Mac's own answers: 99.7% the same. Of the 11 others, six
/// are the Mac's misses (Hinglish it took for English, "fyi im wfh tmrw" taken for Hindi);
/// five are Windows', mostly English with a Hinglish word or two ("accha, so the demo is at
/// 3 tomorrow na?").
pub fn reads_as_hindi(hinglish: f64, unknown: f64) -> bool {
    (hinglish >= 0.2 && unknown >= 0.25) || (hinglish >= 0.08 && unknown >= 0.5)
}

/// Words of romanized Hindi a Hinglish draft can't do without. The most ambiguous ("main", "do",
/// "to", "me", "the") are left out; the ones English also writes are in `ENGLISH_TOO`.
pub const HINGLISH: &[&str] = &[
    "aa", "aaj", "aana", "aap", "aapka", "aapki", "aata", "aate", "aati", "aaya", "aaye", "aayi", "abe",
    "abhi", "accha", "acha", "achha", "agle", "agli", "apna", "apne", "apni", "arre", "aur", "baad", "baar",
    "bahut", "baje", "bas", "bata", "batao", "bataya", "bhai", "bhej", "bheja", "bhejo", "bhi", "bohot", "bol",
    "bola", "bolo", "chahiye", "chalo", "de", "dedo", "dekh", "dekha", "dekho", "dena", "di", "dijiye", "din",
    "diya", "dunga", "dungi", "ek", "fir", "gaya", "gaye", "gayi", "ghar", "h", "haan", "haanji", "hafte",
    "hai", "hain", "hamara", "hamare", "hi", "ho", "hoga", "hogi", "hona", "hoon", "hota", "hote", "hoti",
    "hu", "hua", "hui", "hum", "humare", "humein", "humse", "hun", "isko", "itna", "itni", "jaata", "jaate",
    "jaati", "jaega", "jaldi", "jana", "jao", "jayega", "jayegi", "ji", "ka", "kaafi", "kaam", "kab", "kahan",
    "kaise", "kal", "kam", "kar", "karenge", "karke", "karna", "karo", "karta", "karte", "karti", "karunga",
    "karungi", "kaun", "kb", "ke", "ki", "kijiye", "kitna", "kitne", "kiya", "kiye", "ko", "koi", "kuch",
    "kya", "kyon", "kyu", "kyuki", "kyun", "le", "lekin", "lena", "lijiye", "liya", "liye", "lo", "log",
    "lunga", "lungi", "magar", "mai", "mat", "matlab", "mein", "mera", "mere", "meri", "mil", "mila", "mili",
    "mujhe", "mushkil", "na", "nahi", "nahin", "nai", "nhi", "par", "pata", "paunga", "payega", "pe", "pehle",
    "phir", "raat", "raha", "rahe", "rahi", "ruko", "saath", "sab", "sakta", "sakte", "sakti", "samajh", "se",
    "shaam", "shuru", "sirf", "subah", "suno", "teen", "tera", "tere", "teri", "tha", "theek", "thi", "thik",
    "thoda", "tk", "toh", "tu", "tujhe", "tum", "tumhara", "tumhe", "tumko", "unka", "unki", "unko", "usko",
    "utna", "voh", "wala", "wale", "wali", "wapas", "waqt", "wo", "woh", "ya", "yaar", "ye", "yeh", "zyada",
];

/// The `HINGLISH` words English writes too ("hi", "log in", "ya", "teen", "par"): they add to a
/// Hindi draft's count, and never make a draft Hindi on their own.
pub const ENGLISH_TOO: &[&str] = &[
    "de", "di", "din", "fir", "hi", "ho", "hum", "hun", "kb", "koi", "le", "lo", "log", "mat", "mil", "na",
    "par", "pe", "teen", "tk", "ya", "ye",
];

#[cfg(test)]
mod tests {
    use super::*;

    /// The whole check, with a list of misspellings standing in for the dictionaries.
    fn translates(text: &str, misspelled: &[&str]) -> bool {
        match precheck(text) {
            Ok(settled) => settled,
            Err((words, hinglish)) => {
                let unknown = words.iter().filter(|w| misspelled.contains(&w.to_lowercase().as_str())).count();
                reads_as_hindi(hinglish, unknown as f64 / words.len() as f64)
            }
        }
    }

    #[test]
    fn precheck_skips_dictionaries_for_english_short_and_non_latin() {
        assert_eq!(precheck("hi there"), Ok(false));
        assert_eq!(precheck("Please send the updated deck before Friday afternoon."), Ok(false));
        assert_eq!(precheck("कल सुबह मीटिंग का समय बदल गया है।"), Ok(true));
        assert!(
            precheck("kal subah meeting ka time badal gaya hai yaar").is_err(),
            "Hinglish with density >= 0.08 must defer to dictionary check"
        );
        // Single stray Hinglish token in a long English paragraph stays below 0.08 -> no dictionaries.
        assert_eq!(
            precheck(
                "Please review the quarterly roadmap document and share comments with engineering product design legal finance operations marketing yaar"
            ),
            Ok(false)
        );
        // Curly apostrophes from Word/Teams/Outlook stay intact and normalize to ASCII `'`.
        let Err((words, _)) = precheck("yaar didn\u{2019}t isn\u{2019}t working bhai") else {
            panic!("expected dictionary defer");
        };
        assert!(words.iter().any(|w| w == "didn't"));
        assert!(words.iter().any(|w| w == "isn't"));
    }

    #[test]
    fn word_lists_are_sorted_and_english_too_is_part_of_hinglish() {
        // Both are searched with `binary_search`.
        assert!(HINGLISH.windows(2).all(|w| w[0] < w[1]));
        assert!(ENGLISH_TOO.windows(2).all(|w| w[0] < w[1]));
        assert!(ENGLISH_TOO.iter().all(|w| HINGLISH.binary_search(w).is_ok()));
    }

    #[test]
    fn english_with_a_greeting_and_typos_is_fixed_not_translated() {
        // The draft from the report: "hi" is Hindi's ही too, and "listem" is in no dictionary.
        assert_eq!(precheck("hi hello listem nice"), Ok(false));
        assert!(!translates("hi hello listem nice", &["listem"]));
        // The same shape: a word English shares with Hindi, beside misspellings.
        assert!(!translates("hi wats up, hw r u doing tday", &["wats", "hw", "tday"]));
        assert!(!translates("hi gud mornin evry one", &["gud", "mornin", "evry"]));
        assert!(!translates("ho ho ho mery chrismas evryone", &["mery", "chrismas", "evryone"]));
        assert!(!translates("log in and chek ur accnt", &["chek", "ur", "accnt"]));
        assert!(!translates("ya i no rite, lets meet tmrw at teen club", &["tmrw"]));
        // Settled before any dictionary is asked, so the check goes out without waiting on one.
        for draft in ["hi wats up, hw r u doing tday", "log in and chek ur accnt", "hi gud mornin evry one"] {
            assert_eq!(precheck(draft), Ok(false), "{draft}");
        }
    }

    #[test]
    fn hinglish_is_still_translated() {
        assert!(translates(
            "kal subah meeting ka time badal gaya hai yaar",
            &["kal", "subah", "ka", "badal", "gaya", "hai", "yaar"]
        ));
        assert!(translates("main kal aa raha hu", &["kal", "aa", "raha", "hu"]));
        // The shared words count once a word that is only Hindi stands beside them.
        assert!(translates("hi kya haal hai", &["kya", "haal", "hai"]));
        assert!(translates("ye log kab aayenge", &["kab", "aayenge"]));
        assert!(translates("wo log nahi aaye", &["nahi", "aaye"]));
        // English with a Hindi word or two stays English.
        assert!(!translates("accha, so the demo is at 3 tomorrow and everyone should join on time", &["accha"]));
    }
}
