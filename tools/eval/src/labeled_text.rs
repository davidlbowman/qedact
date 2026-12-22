#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
    pub entity: String,
    pub name_origin: String,
    pub optional: bool,
}

impl Span {
    pub fn new(start: usize, end: usize, entity: &str) -> Span {
        Span { start, end, entity: entity.to_string(), name_origin: String::new(), optional: false }
    }

    pub fn overlaps(&self, start: usize, end: usize) -> bool {
        start < self.end && self.start < end
    }
}

#[derive(Clone)]
struct Label {
    entity: &'static str,
    name_origin: String,
    optional: bool,
}

#[derive(Clone)]
pub struct Segment {
    text: String,
    label: Option<Label>,
}

pub fn plain(text: &str) -> Segment {
    Segment { text: text.to_string(), label: None }
}

fn with_label(text: &str, entity: &'static str, name_origin: &str, optional: bool) -> Segment {
    Segment { text: text.to_string(), label: Some(Label { entity, name_origin: name_origin.to_string(), optional }) }
}

pub fn labeled(text: &str, entity: &'static str) -> Segment {
    with_label(text, entity, "", false)
}

pub fn optionally_labeled(text: &str, entity: &'static str) -> Segment {
    with_label(text, entity, "", true)
}

pub fn person_name(text: &str, name_origin: &str) -> Segment {
    with_label(text, "PERSON", name_origin, false)
}

#[derive(Default)]
pub struct LabeledText {
    pub text: String,
    pub spans: Vec<Span>,
}

impl LabeledText {
    pub fn push(&mut self, segment: &Segment) {
        let start = self.text.len();
        self.text.push_str(&segment.text);
        if let Some(label) = &segment.label {
            self.spans.push(Span {
                start,
                end: self.text.len(),
                entity: label.entity.to_string(),
                name_origin: label.name_origin.clone(),
                optional: label.optional,
            });
        }
    }
}

pub fn one_line(text: &str) -> String {
    text.replace('\n', "⏎").replace('\t', " ")
}
