use hits::Hit;

const MEDICAL_EPONYMS: &str = "Achilles Addison Alport Alzheimer Apgar Asperger Babinski Baker Barrett Bartter Basedow Batten Becker Behcet Behçet Bell Bernard-Soulier \
    Bowen Broca Brown-Séquard Brown-Sequard Brugada Budd-Chiari Buerger Burkitt Castleman Charcot Charcot-Marie-Tooth Chiari Chagas Churg-Strauss Colles Conn \
    Creutzfeldt-Jakob Crohn Cushing Darier DiGeorge Down Dravet Duchenne Dupuytren Ebstein Edwards Ehlers-Danlos Epstein-Barr Ewing Fabry Fanconi Felty Friedreich \
    Gaucher Gilbert Glasgow Goodpasture Graves Guillain-Barre Guillain-Barré Hashimoto Henoch-Schonlein Henoch-Schönlein Hirschsprung Hodgkin Holter Homan \
    Horner Huntington Kaposi Kawasaki Klinefelter Korsakoff Legg-Calve-Perthes Lennox-Gastaut Lewy Lou-Gehrig Lyme Lynch Mallory-Weiss Marfan McBurney \
    Ménière Meniere Merkel Morton Munchausen Murphy Osgood-Schlatter Paget Parkinson Peyronie Pick Pott Prader-Willi Prinzmetal Raynaud Reiter Rett Reye Reynaud \
    Romberg Rorschach Schatzki Sjogren Sjögren Stevens-Johnson Sydenham Takayasu Tay-Sachs Tourette Turner Volkmann Waldenstrom Waldenström Wegener Wernicke Whipple Wilms \
    Wilson Wolff-Parkinson-White Zollinger-Ellison";
const WHAT_EPONYMS_NAME: &str = "anemia angina ataxia carcinoma chorea contracture cyst disease diverticulum encephalopathy esophagus fracture gangrene granulomatosis \
    lymphoma monitor neuroma palsy phenomenon point psychosis purpura ring sarcoma score sign spot syndrome test thyroiditis triad tumor ulcer virus";
const CHART_WORDS: &str = "afib aflutter angina anemia apnea arrhythmia arthralgia asthma ataxia biopsy bradycardia bronchitis cellulitis cholecystitis cirrhosis colitis copd \
    dementia dermatitis diabetes diaphoresis diplopia diverticulitis dysphagia dyspnea dysuria eczema edema emesis emphysema endometriosis epistaxis erythema fibrillation \
    fibromyalgia gastritis gerd hematemesis hematuria hemoptysis hepatitis hyperlipidemia hypertension hyperthyroidism hypoglycemia hypotension hypothyroidism hypoxia ileus \
    insomnia jaundice lethargy leukocytosis lymphadenopathy melena metastasis migraine myalgia nausea nephropathy neuropathy neutropenia nystagmus oliguria orthopnea osteoarthritis \
    osteoporosis palpitations palsy pancreatitis paresthesia pharyngitis pleurisy pneumonia polyuria proteinuria pruritus psoriasis pyelonephritis pyrexia rhinitis sciatica scoliosis \
    seizure sepsis sinusitis stenosis syncope tachycardia thrombocytopenia thrombosis thyroiditis tinnitus tonsillitis urticaria vertigo vitals vomiting";
const SOFTWARE_WORDS: &str = "ansible apache2 bazel bearer containerd cron dbus dockerd elasticsearch etcd fluentd gunicorn haproxy httpd kubelet kubernetes logrotate memcached mongodb mysql \
    nginx nodejs npm opensearch postgres postgresql prometheus rabbitmq redis sqlite sshd sudo systemd terraform uvicorn varnish zookeeper";
const WEEKDAYS: &str = "Monday Tuesday Wednesday Thursday Friday Saturday Sunday";
const POSSESSIVES: [&str; 2] = ["'s", "’s"];

fn holds(list: &str, word: &str) -> bool {
    list.split_whitespace().any(|known| known == word)
}

fn next_word(text: &str) -> &str {
    let text = text.trim_start_matches([' ', '-']);
    &text[..text.find(|character: char| !character.is_alphabetic()).unwrap_or(text.len())]
}

fn without_possessive(text: &str) -> &str {
    POSSESSIVES.iter().find_map(|possessive| text.strip_suffix(possessive)).unwrap_or(text)
}

fn names_a_condition(text: &str, hit: &Hit) -> bool {
    let guessed = &text[hit.start..hit.end];
    let after = &text[hit.end..];
    let after = POSSESSIVES.iter().find_map(|possessive| after.strip_prefix(possessive)).unwrap_or(after);
    holds(MEDICAL_EPONYMS, without_possessive(guessed)) && holds(WHAT_EPONYMS_NAME, &next_word(after).to_lowercase())
}

pub fn is_a_known_term(text: &str, hit: &Hit) -> bool {
    let guessed = &text[hit.start..hit.end];
    let is_whole_word = !text[..hit.start].ends_with(char::is_alphanumeric) && !text[hit.end..].starts_with(char::is_alphanumeric);
    matches!(hit.entity.as_str(), "PERSON" | "LOCATION") && is_whole_word && (names_a_condition(text, hit) || holds(CHART_WORDS, guessed) || holds(SOFTWARE_WORDS, guessed) || holds(WEEKDAYS, guessed))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is_known(text: &str, guessed: &str) -> bool {
        let start = text.find(guessed).unwrap();
        is_a_known_term(text, &Hit { start, end: start + guessed.len(), entity: "PERSON".to_string(), score: 0.9, detector: "model".to_string() })
    }

    #[test]
    fn a_condition_named_after_someone_is_not_a_patient() {
        for (text, guessed) in [("hx Crohn's disease", "Crohn"), ("hx Bell's palsy", "Bell's"), ("Hodgkin lymphoma", "Hodgkin"), ("Guillain-Barré Syndrome", "Guillain-Barré"), ("Graves’s disease", "Graves"), ("a Holter monitor", "Holter")] {
            assert!(is_known(text, guessed), "{text}");
        }
    }

    #[test]
    fn a_patient_with_the_same_name_still_counts() {
        for (text, guessed) in [("Bell's daughter called", "Bell"), ("Mr. Graves has a cough", "Graves"), ("Ada Parkinson's disease", "Ada Parkinson"), ("Okafor's disease progressed", "Okafor"), ("seen by Wilson, disease stable", "Wilson")] {
            assert!(!is_known(text, guessed), "{text}");
        }
    }

    #[test]
    fn chart_and_software_words_count_only_whole_and_as_written() {
        assert!(is_known("w/ hx afib, HTN", "afib") && is_known("this nginx log line", "nginx") && is_known("by Tuesday", "Tuesday"));
        assert!(!is_known("Afib Rahman", "Afib") && !is_known("asthmatic", "asthma") && !is_known("afib okafor", "afib okafor"));
    }
}
