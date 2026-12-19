//! Heuristic language check, a dependency-free port of Iris `Sources/IrisSpelling/LanguageCheck.swift`.
//!
//! Fix translates a draft instead of proofreading it when the draft is mostly not English.
//! Script detection handles Devanagari, Arabic, CJK, and other non-Latin scripts. A small
//! function-word list handles common Latin-script phrases such as Hinglish and Spanish.

fn is_latin_letter(c: char) -> bool {
	c.is_alphabetic() && (c as u32) < 0x250
}

fn is_latin_extended_mark(c: char) -> bool {
	(c as u32) >= 0x300 && (c as u32) <= 0x36F
}

const HINGLISH_WORDS: &[&str] = &[
	"hai",
	"hain",
	"hoon",
	"hun",
	"kya",
	"kyun",
	"kyu",
	"kaise",
	"kaisa",
	"kaisi",
	"nahi",
	"nahin",
	"bhai",
	"bhaiya",
	"karo",
	"karna",
	"kro",
	"krna",
	"kijiye",
	"diya",
	"dijiye",
	"bhej",
	"bhejna",
	"bhejdo",
	"bhejdena",
	"bhejdunga",
	"aayega",
	"aayegi",
	"jayega",
	"jayegi",
	"hoga",
	"hogi",
	"hua",
	"hui",
	"raha",
	"rahi",
	"rahe",
	"gaya",
	"gayi",
	"liye",
	"wala",
	"wali",
	"wale",
	"karta",
	"karti",
	"karte",
	"chahiye",
	"zaroorat",
	"jarurat",
	"samajh",
	"matlab",
	"accha",
	"acha",
	"theek",
	"thik",
	"chal",
	"chalo",
	"bahut",
	"bohot",
	"thoda",
	"aaj",
	"abhi",
	"baad",
	"pehle",
	"phir",
	"fir",
	"kab",
	"kahan",
	"kaha",
	"kitna",
	"kitne",
	"kaun",
	"kyunki",
	"lekin",
	"tum",
	"aap",
	"hum",
	"ham",
	"mera",
	"meri",
	"mere",
	"tera",
	"teri",
	"apna",
	"apne",
	"apni",
	"yeh",
	"woh",
	"kuch",
	"koi",
	"sab",
	"log",
	"baat",
	"kaam",
	"waqt",
	"paise",
	"paisa",
	"milte",
	"mile",
	"dena",
	"dega",
	"degi",
	"denge",
	"padega",
	"padenge",
	"sakta",
	"sakte",
	"sakti",
	"dekho",
	"batao",
	"suno",
	"maine",
	"tumne",
	"usne",
	"humne",
	"aapne",
	"kripya",
	"dhanyavad",
	"shukriya",
	"namaste",
	"kaam",
	"jaldi",
	"der",
	"time",
	"baje",
	"baje",
	"wala",
	"walo",
];

const SPANISH_WORDS: &[&str] = &[
	"el", "la", "los", "las", "que", "por", "para", "con", "una", "uno", "es", "estoy", "eres", "somos", "necesito",
	"gracias", "hola", "como", "pero", "muy", "bien", "tengo", "tiene", "hacer", "puedes", "puede", "quiero", "donde",
	"cuando", "porque", "tambien", "también", "mañana", "manana", "hoy", "ayer", "nosotros", "ustedes", "ellos",
	"ellas", "mi", "mis", "tu", "tus", "su", "sus", "esta", "este", "esto", "estos", "estas",
];

const FRENCH_WORDS: &[&str] = &[
	"le",
	"la",
	"les",
	"des",
	"une",
	"un",
	"que",
	"qui",
	"pour",
	"avec",
	"est",
	"sont",
	"je",
	"tu",
	"nous",
	"vous",
	"il",
	"elle",
	"ils",
	"elles",
	"pas",
	"mais",
	"très",
	"tres",
	"merci",
	"bonjour",
	"aujourd'hui",
	"demain",
	"hier",
	"besoin",
	"peux",
	"peut",
	"voudrais",
	"voudrait",
	"où",
	"ou",
	"quand",
	"parce",
	"aussi",
	"dans",
	"sur",
];

const GERMAN_WORDS: &[&str] = &[
	"der", "die", "das", "den", "dem", "des", "ein", "eine", "einen", "und", "ist", "sind", "ich", "du", "wir", "ihr",
	"sie", "nicht", "aber", "mit", "für", "fur", "auf", "von", "zu", "bitte", "danke", "hallo", "guten", "morgen",
	"heute", "gestern", "brauche", "kann", "kannst", "möchte", "mochte", "wann", "wo", "weil", "auch", "noch",
];

const PORTUGUESE_WORDS: &[&str] = &[
	"o", "a", "os", "as", "que", "por", "para", "com", "uma", "um", "é", "sou", "estou", "preciso", "obrigado",
	"obrigada", "olá", "ola", "como", "mas", "muito", "bem", "tenho", "tem", "fazer", "pode", "podes", "quero", "onde",
	"quando", "porque", "também", "tambem", "amanhã", "amanha", "hoje", "ontem", "nós", "nos", "você", "voce", "eles",
];

fn latin_word_hits(tokens: &[String], words: &[&str]) -> usize {
	let set: std::collections::HashSet<&str> = words.iter().copied().collect();
	tokens.iter().filter(|token| set.contains(token.as_str())).count()
}

/// Returns true when the text is mostly not English and should be translated before checking.
pub fn looks_non_english(text: &str) -> bool {
	let mut latin_letters = 0usize;
	let mut non_latin = 0usize;
	let mut non_latin_marks = 0usize;
	let mut letters = 0usize;
	let mut ascii_lower = false;
	for c in text.chars() {
		if c.is_ascii_alphabetic() {
			letters += 1;
			latin_letters += 1;
			if c.is_ascii_lowercase() {
				ascii_lower = true;
			}
		} else if c.is_alphabetic() {
			letters += 1;
			if is_latin_letter(c) {
				latin_letters += 1;
				if c.is_lowercase() {
					ascii_lower = true;
				}
			} else {
				non_latin += 1;
			}
		} else if is_latin_extended_mark(c) && (c as u32) >= 0x300 {
			// Combining marks on non-Latin scripts count with their script.
			if (c as u32) >= 0x300 && (c as u32) <= 0x36F {
				non_latin_marks += 1;
			}
		}
	}
	let total_script = letters + non_latin_marks;
	if total_script >= 6 && (non_latin as f64) / (total_script as f64) > 0.4 {
		return true;
	}
	if letters < 8 {
		return false;
	}
	if (latin_letters as f64) / (letters as f64) < 0.6 {
		return true;
	}
	// Latin-script languages: compare distinctive function words against English signals.
	let lower = if ascii_lower {
		text.to_lowercase()
	} else {
		text.to_lowercase()
	};
	let tokens: Vec<String> = lower
		.split(|c: char| !(c.is_alphabetic() || c == '\''))
		.filter(|token| token.chars().count() > 1)
		.map(|token| token.to_string())
		.collect();
	if tokens.len() < 3 {
		return false;
	}
	let hinglish = latin_word_hits(&tokens, HINGLISH_WORDS);
	if hinglish >= 2 && (hinglish as f64) / (tokens.len() as f64) >= 0.2 {
		return true;
	}
	if hinglish >= 1 && tokens.len() <= 4 {
		return true;
	}
	for dictionary in [SPANISH_WORDS, FRENCH_WORDS, GERMAN_WORDS, PORTUGUESE_WORDS] {
		let hits = latin_word_hits(&tokens, dictionary);
		if hits >= 2 && (hits as f64) / (tokens.len() as f64) >= 0.3 {
			return true;
		}
	}
	false
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn detects_hinglish_and_devanagari() {
		assert!(looks_non_english(
			"maine invoice bhej diya hai, kal tak payment aa jayega"
		));
		assert!(looks_non_english("bhai kal meeting hai, report bhej dena"));
		assert!(looks_non_english("नमस्ते टीम, कल मीटिंग है"));
	}

	#[test]
	fn detects_other_latin_languages() {
		assert!(looks_non_english("hola, necesito el informe para mañana por favor"));
		assert!(looks_non_english("bonjour, je voudrais une table pour demain"));
	}

	#[test]
	fn keeps_english_drafts_out() {
		assert!(!looks_non_english(
			"hey team, i has a error in the deploy script and it dont work"
		));
		assert!(!looks_non_english("make me better english"));
		assert!(!looks_non_english("Please send the report tomorrow morning"));
	}
}
