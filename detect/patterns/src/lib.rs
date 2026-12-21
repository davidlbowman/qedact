//! A port of the Presidio pattern recognizers that the old deployment ran: the same entities,
//! patterns, scores, context words and checks, with Presidio's context enhancement.
//!
//! [`Recognizers::scan`] runs each recognizer as Presidio's `AnalyzerEngine` would, through its
//! own checks and its own removal of contained duplicates, then raises scores by context
//! ([`context`]). Hits of different recognizers may still overlap; merging them is left to the
//! caller, as is any score threshold.
//!
//! Where this differs from Presidio:
//! - spaCy's tokenizer is followed in its rules, and its lemmas are guessed without its tagger
//!   ([`context`]). Only a context word that a lemma can lose tells: `billing`, which spaCy makes
//!   `bill` when it takes it for a verb (as before a code), and keeps otherwise; here it is
//!   always `bill`, so "billing" never supports a claim number.
//! - Phone numbers are found by a port of the parts of libphonenumber that Presidio's
//!   `PhoneRecognizer` uses, cut down as [`phone`] says.
//! - Regexes fold case in ASCII only, and `\d` takes any numeric character past ASCII.

mod context;
mod crypto;
mod custom;
mod domain;
mod generic;
mod iban;
mod phone;
mod recognizer;
mod text;
mod us;
mod validate;

use recognizer::Recognizer;

/// A span of text that a recognizer found, in bytes.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub start: usize,
    pub end: usize,
    pub entity: &'static str,
    pub score: f64,
    pub recognizer: &'static str,
}

/// The built-in recognizers, compiled once. They hold no state between scans, so one set can be
/// shared by many threads.
pub struct Recognizers {
    recognizers: Vec<Recognizer>,
    iban: iban::Iban,
    phone: phone::Phone,
    suffixes: domain::Suffixes,
    context: context::Context,
}

impl Recognizers {
    pub fn new() -> Recognizers {
        let recognizers = vec![
            generic::email(),
            generic::ip(),
            generic::url(),
            generic::date(),
            generic::mac(),
            generic::uuid(),
            generic::crypto(),
            generic::credit_card(),
            us::ssn(),
            us::itin(),
            us::driver_license(),
            us::passport(),
            us::bank(),
            us::mbi(),
            us::health_insurance_member_id(),
            us::claim(),
            us::prescription(),
            us::prior_authorization(),
            us::referral(),
            us::medical_license(),
            custom::mrn(),
            custom::us_zip(),
        ];
        Recognizers {
            recognizers,
            iban: iban::Iban::new(),
            phone: phone::Phone::new(),
            suffixes: domain::Suffixes::new(),
            context: context::Context::new(),
        }
    }

    /// Every hit in `text`, after each recognizer's checks and context enhancement, sorted by
    /// start, then end, then entity.
    pub fn scan(&self, text: &str) -> Vec<Hit> {
        let facts = text::Facts::of(text);
        let mut hits = Vec::new();
        let mut words: Vec<&'static [&'static str]> = Vec::new();
        for r in &self.recognizers {
            r.analyze(text, &facts, &self.suffixes, &mut hits);
            words.resize(hits.len(), r.context);
        }
        if facts.has_digit {
            self.iban.analyze(text, &mut hits);
            words.resize(hits.len(), iban::CONTEXT);
            self.phone.analyze(text, &mut hits);
            words.resize(hits.len(), phone::CONTEXT);
        }
        self.context.enhance(text, &mut hits, &words);
        hits.sort_by(|a, b| a.start.cmp(&b.start).then(a.end.cmp(&b.end)).then(a.entity.cmp(b.entity)));
        hits
    }

    /// The entities that the recognizers find.
    pub fn entities(&self) -> Vec<&'static str> {
        let mut out: Vec<&'static str> = Vec::new();
        let all = self.recognizers.iter().map(|r| r.entity).chain(["IBAN_CODE", "PHONE_NUMBER"]);
        for e in all {
            if !out.contains(&e) {
                out.push(e);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests;
