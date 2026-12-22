#[derive(Clone)]
pub struct Person {
    pub first: String,
    pub last: String,
    pub middle_initial: char,
    pub origin: &'static str,
    pub family_name_first: bool,
}

impl Person {
    pub fn full_name(&self) -> String {
        if self.family_name_first {
            format!("{} {}", self.last, self.first)
        } else {
            format!("{} {}", self.first, self.last)
        }
    }
}

#[derive(Clone, Copy)]
pub enum PersonKind {
    Plain,
    Apostrophe,
    Hyphenated,
}

pub fn fold_to_ascii(name: &str) -> String {
    let mut folded = String::new();
    for character in name.chars() {
        let replacement = match character {
            'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' | 'ą' | 'Á' | 'Å' => "a",
            'é' | 'è' | 'ê' | 'ë' | 'ę' | 'ě' | 'É' => "e",
            'í' | 'ì' | 'î' | 'ï' | 'ı' | 'Í' => "i",
            'ó' | 'ò' | 'ô' | 'ö' | 'õ' | 'ø' | 'Ó' | 'Ö' => "o",
            'ú' | 'ù' | 'û' | 'ü' | 'ů' | 'Ú' | 'Ü' => "u",
            'ñ' | 'ń' | 'Ñ' => "n",
            'ç' | 'ć' | 'č' | 'Ç' | 'Č' => "c",
            'ł' | 'Ł' => "l",
            'ś' | 'š' | 'ş' | 'Ś' | 'Š' | 'Ş' => "s",
            'ż' | 'ź' | 'ž' | 'Ż' | 'Ž' => "z",
            'ř' => "r",
            'ý' => "y",
            'ğ' => "g",
            'đ' | 'ð' | 'Đ' => "d",
            'æ' | 'Æ' => "ae",
            'þ' | 'Þ' => "th",
            ' ' | '\'' | '-' | '.' => "",
            letter if letter.is_ascii_alphanumeric() => {
                folded.push(letter.to_ascii_lowercase());
                continue;
            }
            _ => "",
        };
        folded.push_str(replacement);
    }
    folded
}

pub fn fold_to_capitalized_ascii(name: &str) -> String {
    let folded = fold_to_ascii(name);
    initial(&folded).to_ascii_uppercase() + folded.get(1..).unwrap_or_default()
}

pub fn initial(name: &str) -> String {
    name.chars().next().map(|character| character.to_string()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_fold_to_ascii() {
        assert_eq!(fold_to_ascii("Łukasz"), "lukasz");
        assert_eq!(fold_to_ascii("O'Donnell"), "odonnell");
        assert_eq!(fold_to_ascii("de la Cruz"), "delacruz");
        assert_eq!(fold_to_ascii("Núñez"), "nunez");
    }
}
