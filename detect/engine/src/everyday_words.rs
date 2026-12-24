use hits::Hit;

use crate::known_terms::holds;
use crate::unverified::is_sql_keyword;

const HIGHEST_SCORE_OF_A_DOUBTFUL_GUESS: f64 = 0.6;
const SHORTEST_CAPITALIZED_PART: usize = 2;
const FIRST_YEAR_THAT_HIDES_AN_AGE: &str = "1940";
const LAST_YEAR_THAT_HIDES_AN_AGE: &str = "2099";
const MONTHS: &str = "jan feb mar apr may jun jul aug sep oct nov dec";
const NEVER_NAMES: &str = "absentee account accounts acknowledgement addendum address agreement amount applicant application appointment arial attachment attendee authorization \
    automobile balance ballot bankruptcy beneficiary bidder blockchain boolean borrower buyer calibri cardholder cardio cheque client coborrower \
    complainant confidential confirmation consignee contract county courier credential credentials customer cvv debit december declaration defendant \
    delves department dependent deposit description diagnosis disclosure discount dosage driver ein email employee employer escrow estimate expiration \
    false farmhand fax february fee fees fields form fund funds grantee grantor guarantor helvetica holder hotel html identification insurance insured \
    insurer invoice issuer itinerary janji january json landlord language lender lessee lessor letter licensee licensor lienholder madam manager merchant \
    mieszka mortgage mortgagee mortgagor nationality nominee notary november number occupation october officer order organization outstanding owner \
    pacjent pacjentka paid participant party pasien passenger patient payee payer payment payor pedestrian phone plaintiff policy policyholder polling \
    postcode premium prescription producer professor property provider purchase purchaser quantity recipient reference referral refund religion religious \
    remittance renewal routing seafarer sender september shipment shipper signatory signature signer sincerely sir ssn state statement string student \
    subscriber subtotal supervisor supplier taxpayer telehealth telephone temu tenant tenants termin testator title total trustee undersigned username \
    vendor venue vessel vital voter warehouse warranty waybill website witness wizyta xml почта";
const DRUGS: &str = "acetaminophen acyclovir adalimumab albuterol alendronate allopurinol alprazolam amiodarone amitriptyline amlodipine amoxicillin apixaban aripiprazole \
    aspirin atenolol atorvastatin azithromycin baclofen benazepril bisoprolol budesonide bupropion buspirone captopril carbamazepine carvedilol cefalexin ceftriaxone celecoxib \
    cephalexin cetirizine ciprofloxacin citalopram clindamycin clonazepam clonidine clopidogrel codeine colchicine coumadin cyclobenzaprine dabigatran dexamethasone diazepam \
    diclofenac digoxin diltiazem donepezil doxazosin doxycycline duloxetine eliquis empagliflozin enalapril enoxaparin epinephrine escitalopram esomeprazole eszopiclone \
    ezetimibe famotidine fentanyl finasteride fluconazole fluoxetine fluticasone furosemide gabapentin glipizide glyburide heparin humira hydralazine hydrochlorothiazide \
    hydrocodone hydroxychloroquine hydroxyzine ibuprofen insulin irbesartan januvia jardiance ketorolac lamotrigine lansoprazole levetiracetam levofloxacin levothyroxine \
    linagliptin lipitor liraglutide lisinopril lithium loratadine lorazepam losartan meloxicam metformin methadone methotrexate methylphenidate methylprednisolone metoprolol \
    metronidazole mirtazapine montelukast morphine naloxone naproxen nifedipine nitrofurantoin nitroglycerin norvasc olanzapine olmesartan omeprazole ondansetron oseltamivir \
    oxycodone ozempic pantoprazole paracetamol paroxetine paxlovid penicillin phenytoin pioglitazone plavix pravastatin prednisolone prednisone pregabalin propranolol \
    quetiapine ramipril ranitidine risperidone rivaroxaban rosuvastatin semaglutide sertraline sildenafil simvastatin sitagliptin spironolactone sulfasalazine sumatriptan \
    tadalafil tamoxifen tamsulosin temazepam ticagrelor topiramate torsemide tramadol trazodone triamcinolone valacyclovir valproate valsartan vancomycin venlafaxine verapamil \
    warfarin xarelto zolpidem";
const CLINICAL_ABBREVIATIONS: &str = "ACE ADHD AFib AKI ALS ARDS BMI BPH CABG CAD CBC CHF CKD COPD CPR CT CVA DM DVT ED EGFR EKG ECG ESRD GERD HF HIV HTN IBD IBS ICU LVEF MI MRI MS NPI NSTEMI \
    OSA PCI PCM PE PPI PTSD RA SLE STEMI STD T2DM TB THA TIA TKA TSH UTI yo YO F M w/ s/p hx tx dx pt";
const AGE_SUFFIXES: [&str; 4] = ["yo", "YO", "y/o", "yom"];
const FIRST_AGE_THAT_IDENTIFIES: u32 = 90;
const RARELY_NAMES: &str = "a absolutely action admin agree air airport any api applicable april august awards aware bank before best beverage bic bill bind blank block blood \
    branch brand breast business button campaign card cardholder's carrier case cash charity cheers chemistry city clause code cognitive comma company \
    contact corn country curls daughter day days dear delivery design details dial digital dining dizzy do drugs drumroll eia either english ensure err \
    exterior fan feel female field filter fiscal font food free full further general given good goods grace group gwei hang harvest hash hassle he health \
    hi history holiday home household i icao icd id image in increase indicate information initial injuries injury international is it item jersey join \
    jquery kafka kerberos key kg kitchen leave legal length liability light lights line list loan location logout long lookup love male man marker market \
    marketing matched math max may meal medical menu merkle merry message method middle min minor mission name nation necessary netflix new noon note \
    notes npi of official oil omg ongoing oomkilled our overhead pad pads pain painting pallet pending pid pin place planting please plural poor prefix \
    press price print product project public python quality race range rate regular renew report review roast roi root rule sale sales salvage schedule \
    science sea seating section seller sent seo service set she ship shipping shop short size skills skincare sort sports squat staff step steps stock \
    store stories street success suffix sum summer support swift sworn system tab tail team tech temp terms the their they third this ticket to toe tort \
    tourniquets toyota train trained training transaction travel true twitter type unit update urban usa usd user value variation very vision visitor \
    visitors volunteers walking warm we weather web whether windshield winter with woman wordy work wound year yes you your z";
const NOT_VALUES_OF_IDENTIFIERS: &str = "account bic card code cvv dob ein iban id itin license medical mrn national number numbers passport pin policy routing security social ssn swift tax tc tin";

fn words(guessed: &str) -> impl Iterator<Item = &str> {
    guessed.split(|character: char| !(character.is_alphanumeric() || character == '\'')).filter(|word| !word.is_empty())
}

fn all_words(guessed: &str, belongs: impl Fn(&str) -> bool) -> bool {
    let mut found = words(guessed).peekable();
    found.peek().is_some() && found.all(belongs)
}

fn is_clinical_shorthand(guessed: &str) -> bool {
    let is_an_age = || AGE_SUFFIXES.iter().find_map(|suffix| guessed.strip_suffix(suffix)).is_some_and(|age| age.trim_end().parse::<u32>().is_ok_and(|years| years < FIRST_AGE_THAT_IDENTIFIES));
    is_an_age() || guessed.split_whitespace().all(|word| holds(CLINICAL_ABBREVIATIONS, word))
}

fn is_a_tag_or_key(text: &str, hit: &Hit) -> bool {
    let (before, after) = (&text[..hit.start], &text[hit.end..]);
    let is_one_word = text[hit.start..hit.end].chars().all(|character| character.is_alphanumeric() || character == '_');
    is_one_word && (before.ends_with('<') || before.ends_with("</") || after.starts_with("\":") || after.starts_with("\" :"))
}

fn has_random_capitals(word: &str) -> bool {
    let word_starts: Vec<usize> = word.char_indices().filter(|(_, character)| character.is_ascii_uppercase()).map(|(at, _)| at).collect();
    let turns_upper = word.as_bytes().windows(2).any(|pair| pair[0].is_ascii_lowercase() && pair[1].is_ascii_uppercase());
    let part_is_short = |(index, &start): (usize, &usize)| word_starts.get(index + 1).copied().unwrap_or(word.len()) - start < SHORTEST_CAPITALIZED_PART;
    turns_upper && word.bytes().all(|byte| byte.is_ascii_alphanumeric()) && word_starts.iter().enumerate().any(part_is_short)
}

fn is_a_plain_year(text: &str, hit: &Hit) -> bool {
    let guessed = &text[hit.start..hit.end];
    let is_a_year = guessed.len() == FIRST_YEAR_THAT_HIDES_AN_AGE.len()
        && guessed.bytes().all(|byte| byte.is_ascii_digit())
        && (FIRST_YEAR_THAT_HIDES_AN_AGE..=LAST_YEAR_THAT_HIDES_AN_AGE).contains(&guessed);
    if !is_a_year {
        return false;
    }
    let is_joined = |mark: char| " ,_./-'’".contains(mark);
    let word_before = text[..hit.start].trim_end_matches(is_joined).rsplit(|character: char| !character.is_alphanumeric()).next().unwrap_or("").to_lowercase();
    let is_month_or_day = word_before.ends_with(|last: char| last.is_ascii_digit()) || MONTHS.split_whitespace().any(|month| word_before.starts_with(month));
    let goes_on = text[hit.end..].trim_start_matches(|mark: char| "./-_".contains(mark)).starts_with(|next: char| next.is_ascii_digit());
    !is_month_or_day && !goes_on
}

pub fn is_everyday_language(text: &str, hit: &Hit) -> bool {
    let guessed = &text[hit.start..hit.end];
    let is_doubtful = hit.score <= HIGHEST_SCORE_OF_A_DOUBTFUL_GUESS;
    let is_never_a_name = |word: &str| {
        let lowercase = word.to_lowercase();
        holds(NEVER_NAMES, &lowercase) || holds(DRUGS, &lowercase)
    };
    let is_rarely_a_name = |word: &str| {
        let lowercase = word.to_lowercase();
        holds(RARELY_NAMES, &lowercase) || holds(NEVER_NAMES, &lowercase) || is_sql_keyword(word)
    };
    let is_not_a_value = |word: &str| holds(NOT_VALUES_OF_IDENTIFIERS, &word.to_lowercase());
    match hit.entity.as_str() {
        "PERSON" | "LOCATION" => {
            all_words(guessed, is_never_a_name)
                || hit.entity == "PERSON" && is_clinical_shorthand(guessed)
                || is_doubtful && (all_words(guessed, is_rarely_a_name) || all_words(guessed, has_random_capitals) || is_a_tag_or_key(text, hit))
        }
        "DATE_TIME" => is_a_plain_year(text, hit) || all_words(guessed, is_not_a_value),
        "ID" => all_words(guessed, is_not_a_value),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::hit_on;

    fn is_everyday(text: &str, guessed: &str, entity: &str, score: f64) -> bool {
        is_everyday_language(text, &hit_on(text, guessed, entity, score))
    }

    #[test]
    fn form_words_tags_and_years_are_nobody() {
        for (text, guessed, entity, score) in [
            ("Dear Sir,", "Sir", "PERSON", 0.99),
            ("**Bank Routing:** 12", "Bank Routing", "PERSON", 0.5),
            ("I, the undersigned", "I,", "PERSON", 0.5),
            ("CASE WHEN x THEN y", "CASE WHEN", "PERSON", 0.5),
            ("<gainer>3</gainer>", "gainer", "PERSON", 0.5),
            ("{\"Marker\": 3}", "Marker", "PERSON", 0.5),
            ("id mqwUEKk ok", "mqwUEKk", "PERSON", 0.5),
            ("since 2021", "2021", "DATE_TIME", 0.9),
            ("vs. Coumadin in", "Coumadin", "PERSON", 1.0),
            ("hx of CAD & DM", "CAD", "PERSON", 0.9),
            ("a 45yo male", "45yo", "PERSON", 0.5),
            ("the SSN is", "SSN", "ID", 0.8),
        ] {
            assert!(is_everyday(text, guessed, entity, score), "{text}");
        }
    }

    #[test]
    fn people_who_share_a_word_with_a_form_still_count() {
        for (text, guessed, entity, score) in [
            ("Ada Street called", "Ada Street", "PERSON", 0.5),
            ("seen by Grace", "Grace", "PERSON", 0.9),
            ("Okafor: hello", "Okafor", "PERSON", 0.5),
            ("login AdaOkafor", "AdaOkafor", "PERSON", 0.5),
            ("Ian McDonald", "McDonald", "PERSON", 0.5),
            ("on April 2023", "2023", "DATE_TIME", 0.9),
            ("born May_25,_1984", "1984", "DATE_TIME", 0.9),
            ("a 93yo male", "93yo", "PERSON", 0.5),
            ("in Flint, MI", "MI", "LOCATION", 0.9),
            ("born in 1931", "1931", "DATE_TIME", 0.9),
            ("the SSN 4821", "SSN 4821", "ID", 0.8),
        ] {
            assert!(!is_everyday(text, guessed, entity, score), "{text}");
        }
    }
}
