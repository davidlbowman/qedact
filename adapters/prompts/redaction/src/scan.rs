use std::borrow::Cow;

use engine::{Detector, Hit, Policy, Rewritten, Stats, TextOrigin};
use findings::{SENSITIVE_KEY_DETECTOR, SENSITIVE_KEY_ENTITY};

use crate::json_shape::{decode_with_escapes, shape_of, JsonShape, ScalarKind};
use crate::split_numbers::split_numbers;

const LONGEST_PIECE: usize = 1536;
const LONGEST_BARE_ANSWER: usize = 64;
const LONGEST_QUESTION: usize = 160;

#[derive(Clone, Debug)]
pub struct ScannedText {
    pub hits: Vec<Hit>,
    pub shape: Option<JsonShape>,
}

struct Piece<'texts> {
    text: usize,
    start: usize,
    end: usize,
    question: &'texts str,
}

fn question_answered<'question>(previous: Option<&'question str>, answer: &str) -> &'question str {
    let asked = previous.map_or("", str::trim_end);
    if !asked.ends_with(['?', ':', '？', '：']) || answer.len() > LONGEST_BARE_ANSWER || answer.contains('\n') {
        return "";
    }
    let sentence_start = asked.trim_end_matches(['?', ':', '？', '：']).rfind(['.', '!', '?', '\n']).map_or(0, |end| end + 1);
    let question = asked[sentence_start..].trim_start();
    if question.len() > LONGEST_QUESTION { "" } else { question }
}

impl Piece<'_> {
    fn as_read<'read>(&self, text: &'read str) -> Cow<'read, str> {
        let answer = &text[self.start..self.end];
        if self.question.is_empty() { Cow::Borrowed(answer) } else { Cow::Owned(format!("{} {answer}", self.question)) }
    }

    fn in_text(&self, hit: Hit) -> Option<Hit> {
        let lead = if self.question.is_empty() { 0 } else { self.question.len() + 1 };
        let start = hit.start.max(lead) - lead;
        let end = hit.end.max(lead) - lead;
        (start < end).then(|| Hit { start: start + self.start, end: end + self.start, ..hit })
    }
}

fn char_boundary_at_or_before(text: &str, at: usize) -> usize {
    let mut boundary = at.min(text.len());
    while !text.is_char_boundary(boundary) {
        boundary -= 1;
    }
    boundary
}

fn last_break_before(text: &str, start: usize, limit: usize) -> usize {
    let limit = char_boundary_at_or_before(text, limit);
    match text[start..limit].rfind(char::is_whitespace) {
        Some(space) if space > 0 => char_boundary_at_or_before(text, start + space + 1).max(start + 1),
        _ if limit > start => limit,
        _ => start + text[start..].chars().next().map_or(1, char::len_utf8),
    }
}

fn piece_spans(text: &str) -> Vec<(usize, usize)> {
    if text.len() <= LONGEST_PIECE {
        return vec![(0, text.len())];
    }
    let mut spans = Vec::new();
    let mut piece_start = 0;
    let mut line_start = 0;
    for line in text.split_inclusive('\n') {
        let line_end = line_start + line.len();
        if line_end - piece_start > LONGEST_PIECE && line_start > piece_start {
            spans.push((piece_start, line_start));
            piece_start = line_start;
        }
        while line_end - piece_start > LONGEST_PIECE {
            let end = last_break_before(text, piece_start, piece_start + LONGEST_PIECE);
            spans.push((piece_start, end));
            piece_start = end;
        }
        line_start = line_end;
    }
    if piece_start < text.len() {
        spans.push((piece_start, text.len()));
    }
    spans
}

fn overlap(hit: &Hit, start: usize, end: usize) -> usize {
    hit.end.min(end).saturating_sub(hit.start.max(start))
}

fn sensitive_key_hit(start: usize, end: usize, found: &[Hit]) -> Hit {
    let named = found.iter().filter(|hit| overlap(hit, start, end) > 0).max_by_key(|hit| overlap(hit, start, end));
    Hit {
        start,
        end,
        entity: named.map_or_else(|| SENSITIVE_KEY_ENTITY.to_string(), |hit| hit.entity.clone()),
        score: 1.0,
        detector: SENSITIVE_KEY_DETECTOR.to_string(),
    }
}

fn fit_to_shape(hits: Vec<Hit>, shape: &JsonShape) -> Vec<Hit> {
    let mut clamped = Vec::new();
    for hit in hits {
        for (start, end) in shape.clamp(hit.start, hit.end) {
            clamped.push(Hit { start, end, ..hit.clone() });
        }
    }
    let sensitive: Vec<(usize, usize)> = shape
        .scalars
        .iter()
        .filter(|scalar| scalar.under_sensitive_key && scalar.kind != ScalarKind::Key && scalar.start < scalar.end)
        .map(|scalar| (scalar.start, scalar.end))
        .collect();
    let mut fitted: Vec<Hit> = sensitive.iter().map(|&(start, end)| sensitive_key_hit(start, end, &clamped)).collect();
    fitted.extend(clamped.into_iter().filter(|hit| !sensitive.iter().any(|&(start, end)| start <= hit.start && hit.end <= end)));
    engine::merge(fitted)
}

struct FlatView {
    text: String,
    segments: Vec<Segment>,
}

struct Segment {
    view_start: usize,
    original_start: usize,
    literal: Rewritten,
    is_key: bool,
}

fn flattened(text: &str, shape: &JsonShape) -> FlatView {
    let mut view = FlatView { text: String::with_capacity(text.len()), segments: Vec::with_capacity(shape.scalars.len()) };
    for (index, scalar) in shape.scalars.iter().enumerate() {
        let is_key = scalar.kind == ScalarKind::Key;
        let holds_a_scalar = shape.scalars.get(index + 1).is_some_and(|next| next.kind != ScalarKind::Key);
        let literal = decode_with_escapes(&text[scalar.start..scalar.end]);
        let view_start = view.text.len();
        view.text.push_str(&literal.text);
        view.segments.push(Segment { view_start, original_start: scalar.start, literal, is_key });
        view.text.push_str(if is_key && holds_a_scalar { ": " } else { "\n" });
    }
    view
}

impl FlatView {
    fn to_original(&self, hits: Vec<Hit>) -> Vec<Hit> {
        let mut mapped = Vec::new();
        for hit in hits {
            for segment in &self.segments {
                let segment_end = segment.view_start + segment.literal.text.len();
                if segment.is_key && (hit.start < segment.view_start || segment_end < hit.end) {
                    continue;
                }
                let start = hit.start.max(segment.view_start);
                let end = hit.end.min(segment_end);
                if start < end {
                    let (start, end) = segment.literal.to_original(start - segment.view_start, end - segment.view_start);
                    mapped.push(Hit { start: segment.original_start + start, end: segment.original_start + end, ..hit.clone() });
                }
            }
        }
        mapped
    }
}

fn cover_whole(scanned: &mut ScannedText, hit: Hit) {
    if scanned.shape.is_none() {
        scanned.hits.retain(|found| found.end <= hit.start || hit.end <= found.start);
        scanned.hits.push(hit);
        scanned.hits.sort_by_key(|found| found.start);
    }
}

fn pieces_of<'texts, Text: AsRef<str>>(texts: &'texts [Text], read: &[&str]) -> Vec<Piece<'texts>> {
    let mut pieces = Vec::new();
    for (index, text) in read.iter().enumerate() {
        let question = question_answered(index.checked_sub(1).map(|previous| texts[previous].as_ref()), text);
        pieces.extend(piece_spans(text).into_iter().map(|(start, end)| Piece { text: index, start, end, question }));
    }
    pieces
}

pub fn analyze<Text: AsRef<str>>(policy: &Policy, detector: &Detector, texts: &[Text], origins: &[TextOrigin]) -> (Vec<ScannedText>, Stats) {
    let shapes: Vec<Option<JsonShape>> = texts.iter().map(|text| shape_of(text.as_ref(), &|key| policy.redacts_key(key))).collect();
    let views: Vec<Option<FlatView>> = texts.iter().zip(&shapes).map(|(text, shape)| shape.as_ref().map(|shape| flattened(text.as_ref(), shape))).collect();
    let read: Vec<&str> = texts.iter().zip(&views).map(|(text, view)| view.as_ref().map_or(text.as_ref(), |view| view.text.as_str())).collect();
    let pieces = pieces_of(texts, &read);
    let splits = split_numbers(texts);
    let mut piece_texts: Vec<Cow<str>> = pieces.iter().map(|piece| piece.as_read(read[piece.text])).collect();
    piece_texts.extend(splits.iter().map(|split| Cow::Borrowed(split.joined.as_str())));
    let mut piece_origins: Vec<TextOrigin> = pieces.iter().map(|piece| origins.get(piece.text).cloned().unwrap_or_default()).collect();
    piece_origins.resize(piece_texts.len(), TextOrigin::default());
    let (mut piece_hits, stats) = detector.analyze_from(&piece_texts, &piece_origins, policy);
    let split_hits = piece_hits.split_off(pieces.len());
    let mut hits_by_text: Vec<Vec<Hit>> = vec![Vec::new(); texts.len()];
    for (piece, hits) in pieces.iter().zip(piece_hits) {
        hits_by_text[piece.text].extend(hits.into_iter().filter_map(|hit| piece.in_text(hit)));
    }
    let mut scanned: Vec<ScannedText> = shapes
        .into_iter()
        .zip(views)
        .zip(hits_by_text)
        .map(|((shape, view), hits)| match (shape, view) {
            (Some(shape), Some(view)) => ScannedText { hits: fit_to_shape(view.to_original(hits), &shape), shape: Some(shape) },
            _ => ScannedText { hits: engine::merge(hits), shape: None },
        })
        .collect();
    for (text, hit) in splits.iter().zip(&split_hits).flat_map(|(split, hits)| split.hits_by_text(hits)) {
        cover_whole(&mut scanned[text], hit);
    }
    (scanned, stats)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_long_texts_at_lines_and_spaces_and_covers_every_byte() {
        let line = "word ".repeat(100) + "\n";
        let text = line.repeat(10) + &"x".repeat(4000);
        let spans = piece_spans(&text);
        assert!(spans.iter().all(|&(start, end)| start < end && end - start <= LONGEST_PIECE));
        assert_eq!(spans.first().unwrap().0, 0);
        assert_eq!(spans.last().unwrap().1, text.len());
        assert!(spans.windows(2).all(|pair| pair[0].1 == pair[1].0));
        assert!(spans.iter().take(3).all(|&(_, end)| text[..end].ends_with('\n') || text[..end].ends_with(' ')));
        assert_eq!(piece_spans("short"), vec![(0, 5)]);
    }

    #[test]
    fn reads_a_bare_answer_with_the_question_before_it() {
        let detector = Detector::patterns_only(100);
        let policy = Policy::parse("").unwrap();
        let answers = |question: &str, answer: &str| {
            let (scanned, _) = analyze(&policy, &detector, &[question.to_string(), answer.to_string()], &[]);
            assert!(scanned[0].hits.is_empty());
            scanned[1].hits.iter().map(|hit| answer[hit.start..hit.end].to_string()).collect::<Vec<_>>()
        };
        assert_eq!(answers("Thanks. What is the patient's SSN?", "536228814"), vec!["536228814"]);
        assert_eq!(answers("What is the order total?", "536228814"), Vec::<String>::new());
        assert_eq!(question_answered(Some("Hi! Your SSN？ "), "1"), "Your SSN？");
        assert_eq!(question_answered(Some("I noted your SSN."), "1"), "");
    }

    #[test]
    fn redacts_every_piece_of_a_number_cut_across_texts() {
        let detector = Detector::patterns_only(100);
        let policy = Policy::parse("").unwrap();
        let texts = ["The patient's SSN is 536-22", "go on", "8814"].map(String::from);
        let (scanned, _) = analyze(&policy, &detector, &texts, &[]);
        let found: Vec<&str> = scanned.iter().zip(&texts).flat_map(|(scanned, text)| scanned.hits.iter().map(move |hit| &text[hit.start..hit.end])).collect();
        assert_eq!(found, vec!["536-22", "8814"]);
        let counts = ["We sold 1204", "go on", "50300 more"].map(String::from);
        assert!(analyze(&policy, &detector, &counts, &[]).0.iter().all(|scanned| scanned.hits.is_empty()));
    }

    #[test]
    fn reads_escaped_json_as_the_text_it_stands_for() {
        let detector = Detector::patterns_only(100);
        let policy = Policy::parse("").unwrap();
        let text = r#"{"note": "caf\u00e9 \ud83d\ude00\nada.okafor\u0040example.org\tnow"}"#.to_string();
        let (scanned, _) = analyze(&policy, &detector, &[text.clone()], &[]);
        let found: Vec<&str> = scanned[0].hits.iter().map(|hit| &text[hit.start..hit.end]).collect();
        assert_eq!(found, vec!["ada.okafor\\u0040example.org"]);
    }

    #[test]
    fn finds_values_in_json_and_redacts_whole_values_under_sensitive_keys() {
        let detector = Detector::patterns_only(100);
        let policy = Policy::parse("[keys]\nredact = ['patient']\n").unwrap();
        let texts = vec![
            r#"{"patient": {"id": 48213977, "note": "fine", "mail": "ada.okafor@example.org"}, "contact": "ada.okafor@example.org", "status": "ok"}"#.to_string(),
            "mail ada.okafor@example.org today".to_string(),
        ];
        let (scanned, _) = analyze(&policy, &detector, &texts, &[]);
        let found = |index: usize| scanned[index].hits.iter().map(|hit| (&texts[index][hit.start..hit.end], hit.entity.as_str())).collect::<Vec<_>>();
        assert_eq!(found(0), vec![("48213977", "MEDICAL_RECORD_NUMBER"), ("fine", SENSITIVE_KEY_ENTITY), ("ada.okafor@example.org", "EMAIL_ADDRESS"), ("ada.okafor@example.org", "EMAIL_ADDRESS")]);
        assert!(scanned[0].shape.is_some() && scanned[1].shape.is_none());
        assert_eq!(found(1), vec![("ada.okafor@example.org", "EMAIL_ADDRESS")]);
    }
}
