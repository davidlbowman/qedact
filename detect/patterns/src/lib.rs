mod address;
mod bitcoin;
mod context;
mod custom;
mod generic;
mod iban;
mod ip_address;
mod keyed;
mod phone;
mod public_suffixes;
mod recognizer;
mod text_facts;
mod timestamps;
mod us;
mod usernames;

pub use context::stop_words;
pub use keyed::{keyed_values, KeyedValue, Separator};
pub use timestamps::EventTimes;
pub use usernames::is_shared_account;

use recognizer::Recognizer;

#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub start: usize,
    pub end: usize,
    pub entity: &'static str,
    pub score: f64,
    pub recognizer: &'static str,
}

pub struct Recognizers {
    pattern_recognizers: Vec<Recognizer>,
    iban: iban::IbanRecognizer,
    phone: phone::PhoneRecognizer,
    public_suffixes: public_suffixes::PublicSuffixes,
    context: context::ContextEnhancer,
}

impl Recognizers {
    pub fn new() -> Recognizers {
        let mut recognizers = Recognizers::presidio_only();
        recognizers.pattern_recognizers.extend([
            address::street_address(),
            address::zip_code_after_state_name(),
            usernames::usernames(),
            usernames::directory_common_names(),
            timestamps::iso_date_times(),
        ]);
        recognizers
    }

    pub fn presidio_only() -> Recognizers {
        let pattern_recognizers = vec![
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
            custom::medical_record_number(),
            custom::us_zip_code(),
        ];
        Recognizers {
            pattern_recognizers,
            iban: iban::IbanRecognizer::new(),
            phone: phone::PhoneRecognizer::new(),
            public_suffixes: public_suffixes::PublicSuffixes::new(),
            context: context::ContextEnhancer::new(),
        }
    }

    pub fn scan(&self, text: &str) -> Vec<Hit> {
        let facts = text_facts::TextFacts::of(text);
        let mut hits = Vec::new();
        let mut context_words_of_hits: Vec<&'static [&'static str]> = Vec::new();
        for recognizer in &self.pattern_recognizers {
            recognizer.analyze(text, &facts, &self.public_suffixes, &mut hits);
            context_words_of_hits.resize(hits.len(), recognizer.context_words);
        }
        if facts.has_digit {
            self.iban.analyze(text, &mut hits);
            context_words_of_hits.resize(hits.len(), iban::CONTEXT_WORDS);
            self.phone.analyze(text, &mut hits);
            context_words_of_hits.resize(hits.len(), phone::CONTEXT_WORDS);
        }
        self.context.enhance(text, &mut hits, &context_words_of_hits);
        hits.sort_by(|left, right| {
            left.start.cmp(&right.start).then(left.end.cmp(&right.end)).then(left.entity.cmp(right.entity))
        });
        hits
    }

    pub fn entities(&self) -> Vec<&'static str> {
        let mut entities: Vec<&'static str> = Vec::new();
        let all = self
            .pattern_recognizers
            .iter()
            .map(|recognizer| recognizer.entity)
            .chain([iban::ENTITY, phone::ENTITY]);
        for entity in all {
            if !entities.contains(&entity) {
                entities.push(entity);
            }
        }
        entities
    }
}

#[cfg(test)]
mod tests;
