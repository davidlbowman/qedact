const MEDIA_TYPES: [(&str, Format); 3] = [("application/json", Format::Json), ("application/x-ndjson", Format::JsonLines), ("text/plain", Format::Text)];
const USAGE: &str = "the options are replace=labels or replace=stand-ins, and return=document or return=findings";

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Options {
    pub stand_ins: bool,
    pub findings_only: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Format {
    Json,
    JsonLines,
    Text,
}

impl Options {
    pub fn parse(target: &str) -> Result<Options, &'static str> {
        let mut options = Options::default();
        for (name, value) in http::query_pairs(target).ok_or(USAGE)? {
            match (name.as_str(), value.as_str()) {
                ("replace", "labels") => options.stand_ins = false,
                ("replace", "stand-ins") => options.stand_ins = true,
                ("return", "document") => options.findings_only = false,
                ("return", "findings") => options.findings_only = true,
                _ => return Err(USAGE),
            }
        }
        Ok(options)
    }
}

impl Format {
    pub fn of(content_type: Option<&str>) -> Option<Format> {
        let media_type = content_type?.split(';').next()?.trim();
        MEDIA_TYPES.iter().find(|(name, _)| media_type.eq_ignore_ascii_case(name)).map(|&(_, format)| format)
    }

    pub fn of_answer(self) -> &'static str {
        match self {
            Format::JsonLines => "application/x-ndjson",
            Format::Json | Format::Text => "application/json",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_options_and_refuses_what_it_does_not_know() {
        assert_eq!(Options::parse("/v1/scan"), Ok(Options { stand_ins: false, findings_only: false }));
        assert_eq!(Options::parse("/v1/scan?replace=stand-ins&return=findings"), Ok(Options { stand_ins: true, findings_only: true }));
        for wrong in ["/v1/scan?replace=nothing", "/v1/scan?mode=flag", "/v1/scan?replace=%"] {
            assert!(Options::parse(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn reads_the_content_type_without_its_parameters() {
        assert_eq!(Format::of(Some("Application/JSON; charset=utf-8")), Some(Format::Json));
        assert_eq!(Format::of(Some("application/x-ndjson")), Some(Format::JsonLines));
        assert!(Format::of(Some("application/xml")).is_none() && Format::of(None).is_none());
    }
}
