//! libphonenumber's metadata, as python-phonenumbers 9.0 holds it, for every region: dumped into
//! `metadata_*.tsv`, read at start-up, and compiled region by region when first needed.
//!
//! The file has a `code` line for each country calling code, listing its regions main one first,
//! then for each region a `region` line, its `desc` lines (one per number type) and its `format`
//! lines. A field of `-` is absent.

use std::collections::HashMap;
use std::sync::OnceLock;

use regex::Regex;

use super::compile;

/// The metadata, in parts small enough for Rattle's constants.
const DATA: [&str; 3] = [include_str!("metadata_0.tsv"), include_str!("metadata_1.tsv"), include_str!("metadata_2.tsv")];

/// The region code of numbers that belong to no country, such as international toll-free ones.
pub const NON_GEO: &str = "001";

/// Number types in the order that `_number_type_helper` tries them, the general one first.
const TYPES: [&str; 11] = [
    "general_desc", "premium_rate", "toll_free", "shared_cost", "voip", "personal_number", "pager", "uan",
    "voicemail", "fixed_line", "mobile",
];
pub const FIXED_LINE: usize = 9;
pub const MOBILE: usize = 10;

/// A region's metadata as text.
struct Source {
    id: &'static str,
    country_code: u32,
    international_prefix: Option<&'static str>,
    national_prefix_for_parsing: Option<&'static str>,
    transform: Option<&'static str>,
    same_mobile_and_fixed_line: bool,
    leading_digits: Option<&'static str>,
    descs: Vec<(usize, Option<&'static str>, Vec<usize>, Vec<usize>)>,
    formats: Vec<(&'static str, Option<&'static str>, Option<&'static str>, bool)>,
}

/// A number type's description: which national numbers are of the type.
pub struct Desc {
    pattern: Option<Regex>,
    pub possible_lengths: Vec<usize>,
    pub local_only_lengths: Vec<usize>,
}

impl Desc {
    /// `_is_number_matching_desc`.
    pub fn matches(&self, number: &str) -> bool {
        let n = number.len();
        if !self.possible_lengths.is_empty() && !self.possible_lengths.contains(&n) {
            return false;
        }
        self.matches_pattern(number)
    }

    /// `_match_national_number`: whether the pattern takes the whole number.
    pub fn matches_pattern(&self, number: &str) -> bool {
        self.pattern.as_ref().map(|p| p.is_full_match(number)).unwrap_or(false)
    }
}

/// A way of formatting national numbers, as far as the national prefix check needs it.
pub struct Format {
    pub pattern: Regex,
    pub leading_digits: Option<Regex>,
    pub national_prefix_rule: Option<&'static str>,
    pub national_prefix_optional: bool,
}

/// A region's compiled metadata.
pub struct Region {
    pub id: &'static str,
    pub country_code: u32,
    pub international_prefix: Option<Regex>,
    pub national_prefix_for_parsing: Option<Regex>,
    pub transform: Option<&'static str>,
    pub same_mobile_and_fixed_line: bool,
    pub leading_digits: Option<Regex>,
    /// Indexed as `TYPES`; `None` where the region lacks the type.
    pub descs: Vec<Option<Desc>>,
    pub formats: Vec<Format>,
}

impl Region {
    pub fn general(&self) -> Option<&Desc> {
        self.descs[0].as_ref()
    }

    pub fn desc(&self, kind: usize) -> Option<&Desc> {
        self.descs[kind].as_ref()
    }
}

pub struct Metadata {
    /// Each country calling code's regions, main one first.
    codes: HashMap<u32, Vec<&'static str>>,
    sources: Vec<Source>,
    regions: Vec<OnceLock<Region>>,
    /// Where each region is in `sources`, by its code; non-geographic ones by their calling code.
    by_id: HashMap<&'static str, usize>,
    non_geo: HashMap<u32, usize>,
    /// The fewest digits that any valid national number has.
    pub min_length: usize,
    /// The same, for each calling code.
    shortest: HashMap<u32, usize>,
}

fn field(s: &'static str) -> Option<&'static str> {
    if s == "-" { None } else { Some(s) }
}

fn lengths(s: &str) -> Vec<usize> {
    s.split(',').filter_map(|n| n.parse().ok()).collect()
}

/// Compiles a pattern to be matched only at the start of a text, as `re.match` does.
pub fn compile_prefix(pattern: &str) -> Regex {
    compile(&format!(r"\A(?:{})", pattern))
}

impl Metadata {
    pub fn new() -> Metadata {
        let mut codes = HashMap::new();
        let mut sources: Vec<Source> = Vec::new();
        for line in DATA.iter().flat_map(|part| part.lines()) {
            let f: Vec<&'static str> = line.split('\t').collect();
            match f[0] {
                "code" => {
                    codes.insert(f[1].parse().unwrap_or(0), f[2].split(',').collect());
                }
                "region" => sources.push(Source {
                    id: f[1],
                    country_code: f[2].parse().unwrap_or(0),
                    international_prefix: field(f[3]),
                    national_prefix_for_parsing: field(f[4]),
                    transform: field(f[5]),
                    same_mobile_and_fixed_line: f[6] == "1",
                    leading_digits: field(f[7]),
                    descs: Vec::new(),
                    formats: Vec::new(),
                }),
                "desc" => {
                    if let (Some(s), Some(kind)) = (sources.last_mut(), TYPES.iter().position(|t| *t == f[1])) {
                        s.descs.push((kind, field(f[2]), lengths(f[3]), lengths(f[4])));
                    }
                }
                "format" => {
                    if let Some(s) = sources.last_mut() {
                        s.formats.push((f[1], field(f[2]), field(f[3]), f[4] == "1"));
                    }
                }
                _ => {}
            }
        }
        let mut by_id = HashMap::new();
        let mut non_geo = HashMap::new();
        for (i, s) in sources.iter().enumerate() {
            if s.id == NON_GEO {
                non_geo.insert(s.country_code, i);
            } else {
                by_id.insert(s.id, i);
            }
        }
        let mut shortest: HashMap<u32, usize> = HashMap::new();
        for s in &sources {
            for d in s.descs.iter().filter(|d| d.0 == 0) {
                if let Some(&n) = d.2.first() {
                    let entry = shortest.entry(s.country_code).or_insert(n);
                    *entry = (*entry).min(n);
                }
            }
        }
        let min_length = shortest.values().copied().min().unwrap_or(1);
        let regions = sources.iter().map(|_| OnceLock::new()).collect();
        Metadata { codes, sources, regions, by_id, non_geo, min_length, shortest }
    }

    /// The regions of a country calling code, main one first.
    pub fn regions_of(&self, code: u32) -> Option<&Vec<&'static str>> {
        self.codes.get(&code)
    }

    /// The fewest digits of a valid national number of a calling code.
    pub fn shortest(&self, code: u32) -> usize {
        self.shortest.get(&code).copied().unwrap_or(0)
    }

    pub fn is_code(&self, code: u32) -> bool {
        self.codes.contains_key(&code)
    }

    /// `region_code_for_country_code`: the main region of a calling code.
    pub fn main_region(&self, code: u32) -> Option<&'static str> {
        self.codes.get(&code).and_then(|r| r.first().copied())
    }

    /// `metadata_for_region`.
    pub fn region(&self, id: &str) -> Option<&Region> {
        self.by_id.get(id).map(|&i| self.get(i))
    }

    /// `metadata_for_region_or_calling_code`.
    pub fn region_or_code(&self, code: u32, id: &str) -> Option<&Region> {
        if id == NON_GEO { self.non_geo.get(&code).map(|&i| self.get(i)) } else { self.region(id) }
    }

    fn get(&self, i: usize) -> &Region {
        self.regions[i].get_or_init(|| {
            let s = &self.sources[i];
            let mut descs: Vec<Option<Desc>> = TYPES.iter().map(|_| None).collect();
            for (kind, pattern, possible, local) in &s.descs {
                descs[*kind] = Some(Desc {
                    pattern: pattern.map(compile),
                    possible_lengths: possible.clone(),
                    local_only_lengths: local.clone(),
                });
            }
            Region {
                id: s.id,
                country_code: s.country_code,
                international_prefix: s.international_prefix.map(compile_prefix),
                national_prefix_for_parsing: s.national_prefix_for_parsing.map(compile_prefix),
                transform: s.transform,
                same_mobile_and_fixed_line: s.same_mobile_and_fixed_line,
                leading_digits: s.leading_digits.map(compile_prefix),
                descs,
                formats: s
                    .formats
                    .iter()
                    .map(|(pattern, leading, rule, optional)| Format {
                        pattern: compile(pattern),
                        leading_digits: leading.map(compile_prefix),
                        national_prefix_rule: *rule,
                        national_prefix_optional: *optional,
                    })
                    .collect(),
            }
        })
    }

    /// Compiles every region, to show that all their patterns compile.
    #[cfg(test)]
    pub fn compile_all(&self) -> usize {
        (0..self.sources.len()).map(|i| self.get(i).formats.len()).sum()
    }
}
