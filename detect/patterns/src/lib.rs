mod address;
mod bitcoin;
mod chinese_names;
mod context;
mod generic;
mod grouped;
mod iban;
mod ip_address;
mod keyed;
mod phone;
mod public_suffixes;
mod recognizer;
mod records;
mod secrets;
mod text_facts;
mod timestamps;
mod type_definition;
mod us;
mod usernames;
mod word_list;

pub use context::stop_words;
pub use keyed::{keyed_values, KeyedValue};
pub use secrets::stands_for_a_secret;
pub use timestamps::EventTimes;
pub use type_definition::{TypeDefinition, TypePattern, POLICY_RECOGNIZER};
pub use usernames::is_shared_account;

use context::ContextEnhancer;
use public_suffixes::PublicSuffixes;
use recognizer::{Found, Recognizer};
use text_facts::TextFacts;

#[derive(Clone, Debug, PartialEq)]
pub struct Hit<'recognizers> {
    pub start: usize,
    pub end: usize,
    pub entity: &'recognizers str,
    pub score: f64,
    pub recognizer: &'recognizers str,
}

pub struct Recognizers {
    recognizers: Vec<Recognizer>,
    public_suffixes: PublicSuffixes,
    context: ContextEnhancer,
}

impl Recognizers {
    pub fn new() -> Recognizers {
        let mut built_in = Recognizers::presidio_only();
        built_in.recognizers.extend([
            address::street_address(),
            address::zip_code_after_state_name(),
            usernames::usernames(),
            usernames::directory_common_names(),
            timestamps::iso_date_times(),
            records::lettered_or_hyphenated_record_number(),
            us::member_id_near_coverage(),
            chinese_names::chinese_name(),
            grouped::grouped_card_number(),
            grouped::grouped_bank_account(),
            grouped::british_national_insurance_number(),
            grouped::canadian_social_insurance_number(),
            grouped::british_postcode(),
            grouped::canadian_postal_code(),
            grouped::hyphenated_plan_number(),
            grouped::labelled_postcode(),
            grouped::spaced_mac_address(),
            grouped::phone_number_with_extension(),
            address::labelled_address(),
            address::military_address(),
            address::county(),
            generic::url_with_scheme(),
            grouped::dotted_date_starting_with_the_year(),
            secrets::issued_key(),
            secrets::private_key(),
            secrets::web_token(),
            secrets::authorization_header(),
            secrets::login_in_url(),
            secrets::labelled_secret(),
        ]);
        built_in
    }

    pub fn presidio_only() -> Recognizers {
        let recognizers = vec![
            generic::email_address(),
            generic::ip_address(),
            generic::url(),
            generic::date_time(),
            generic::mac_address(),
            generic::uuid(),
            generic::crypto_wallet(),
            generic::credit_card(),
            us::ssn(),
            us::itin(),
            us::driver_license(),
            us::passport(),
            us::bank_number(),
            us::medicare_beneficiary_id(),
            us::health_insurance_member_id(),
            us::claim_number(),
            us::prescription_number(),
            us::prior_authorization_number(),
            us::referral_number(),
            us::medical_license(),
            records::medical_record_number(),
            records::us_zip_code(),
            iban::iban(),
            phone::phone_number(),
        ];
        Recognizers { recognizers, public_suffixes: PublicSuffixes::new(), context: ContextEnhancer::new() }
    }

    pub fn define(&mut self, definition: &TypeDefinition) -> Result<(), String> {
        let context_words: Vec<String> = definition.context_words.iter().flat_map(|word| self.context.forms_to_match(word)).collect();
        definition.apply_to(&mut self.recognizers, &context_words)
    }

    pub fn remove(&mut self, entity: &str) {
        self.recognizers.retain(|recognizer| recognizer.entity != entity);
    }

    pub fn scan(&self, text: &str) -> Vec<Hit<'_>> {
        let facts = TextFacts::of(text);
        let mut hits = Vec::new();
        let mut context_words_of_hits: Vec<&[String]> = Vec::new();
        for recognizer in &self.recognizers {
            for Found { start, end, score } in recognizer.find(text, &facts, &self.public_suffixes) {
                hits.push(Hit { start, end, entity: &recognizer.entity, score, recognizer: &recognizer.name });
                context_words_of_hits.push(&recognizer.context_words);
            }
        }
        self.context.enhance(text, &mut hits, &context_words_of_hits);
        hits.sort_by(|left, right| left.start.cmp(&right.start).then(left.end.cmp(&right.end)).then(left.entity.cmp(right.entity)));
        hits
    }

    pub fn is_context_word(&self, word: &str) -> bool {
        let word = word.to_lowercase();
        self.recognizers.iter().any(|recognizer| recognizer.context_words.contains(&word))
    }

    pub fn entities(&self) -> Vec<&str> {
        let mut entities: Vec<&str> = Vec::new();
        for recognizer in &self.recognizers {
            if !entities.contains(&recognizer.entity.as_str()) {
                entities.push(&recognizer.entity);
            }
        }
        entities
    }
}

#[cfg(test)]
mod tests;
