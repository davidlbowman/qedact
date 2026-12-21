use std::collections::HashMap;
use std::sync::OnceLock;

use regex::Regex;

use super::compile;

const DATA_FILES: [&str; 3] = [include_str!("metadata_0.tsv"), include_str!("metadata_1.tsv"), include_str!("metadata_2.tsv")];
const ABSENT: &str = "-";

pub const NON_GEOGRAPHIC_REGION: &str = "001";

const NUMBER_TYPES: [&str; 11] = [
    "general_desc", "premium_rate", "toll_free", "shared_cost", "voip", "personal_number", "pager", "uan",
    "voicemail", "fixed_line", "mobile",
];
pub const GENERAL: usize = 0;
pub const FIXED_LINE: usize = 9;
pub const MOBILE: usize = 10;

struct NumberTypeSource {
    number_type: usize,
    pattern: Option<&'static str>,
    possible_lengths: Vec<usize>,
    local_only_lengths: Vec<usize>,
}

struct FormatSource {
    pattern: &'static str,
    leading_digits: Option<&'static str>,
    national_prefix_rule: Option<&'static str>,
    national_prefix_optional: bool,
}

struct RegionSource {
    id: &'static str,
    country_code: u32,
    international_prefix: Option<&'static str>,
    national_prefix_for_parsing: Option<&'static str>,
    national_prefix_transform: Option<&'static str>,
    same_mobile_and_fixed_line: bool,
    leading_digits: Option<&'static str>,
    number_types: Vec<NumberTypeSource>,
    formats: Vec<FormatSource>,
}

pub struct NumberPattern {
    pattern: Option<Regex>,
    pub possible_lengths: Vec<usize>,
    pub local_only_lengths: Vec<usize>,
}

impl NumberPattern {
    pub fn matches(&self, number: &str) -> bool {
        let has_possible_length = self.possible_lengths.is_empty() || self.possible_lengths.contains(&number.len());
        has_possible_length && self.matches_pattern(number)
    }

    pub fn matches_pattern(&self, number: &str) -> bool {
        self.pattern.as_ref().map(|pattern| pattern.is_full_match(number)).unwrap_or(false)
    }
}

pub struct Format {
    pub pattern: Regex,
    pub leading_digits: Option<Regex>,
    pub national_prefix_rule: Option<&'static str>,
    pub national_prefix_optional: bool,
}

pub struct Region {
    pub id: &'static str,
    pub country_code: u32,
    pub international_prefix: Option<Regex>,
    pub national_prefix_for_parsing: Option<Regex>,
    pub national_prefix_transform: Option<&'static str>,
    pub same_mobile_and_fixed_line: bool,
    pub leading_digits: Option<Regex>,
    number_types: Vec<Option<NumberPattern>>,
    pub formats: Vec<Format>,
}

impl Region {
    pub fn general(&self) -> Option<&NumberPattern> {
        self.number_type(GENERAL)
    }

    pub fn number_type(&self, number_type: usize) -> Option<&NumberPattern> {
        self.number_types[number_type].as_ref()
    }
}

pub struct Metadata {
    regions_by_country_code: HashMap<u32, Vec<&'static str>>,
    sources: Vec<RegionSource>,
    compiled_regions: Vec<OnceLock<Region>>,
    source_by_region_id: HashMap<&'static str, usize>,
    non_geographic_source_by_country_code: HashMap<u32, usize>,
    pub min_length: usize,
    shortest_by_country_code: HashMap<u32, usize>,
}

fn optional(field: &'static str) -> Option<&'static str> {
    if field == ABSENT { None } else { Some(field) }
}

fn lengths(field: &str) -> Vec<usize> {
    field.split(',').filter_map(|length| length.parse().ok()).collect()
}

fn compile_prefix(pattern: &str) -> Regex {
    compile(&format!(r"\A(?:{pattern})"))
}

impl Metadata {
    pub fn new() -> Metadata {
        let mut regions_by_country_code = HashMap::new();
        let mut sources: Vec<RegionSource> = Vec::new();
        for line in DATA_FILES.iter().flat_map(|file| file.lines()) {
            let fields: Vec<&'static str> = line.split('\t').collect();
            match fields[0] {
                "code" => {
                    regions_by_country_code.insert(fields[1].parse().unwrap_or(0), fields[2].split(',').collect());
                }
                "region" => sources.push(RegionSource {
                    id: fields[1],
                    country_code: fields[2].parse().unwrap_or(0),
                    international_prefix: optional(fields[3]),
                    national_prefix_for_parsing: optional(fields[4]),
                    national_prefix_transform: optional(fields[5]),
                    same_mobile_and_fixed_line: fields[6] == "1",
                    leading_digits: optional(fields[7]),
                    number_types: Vec::new(),
                    formats: Vec::new(),
                }),
                "desc" => {
                    let number_type = NUMBER_TYPES.iter().position(|name| *name == fields[1]);
                    if let (Some(source), Some(number_type)) = (sources.last_mut(), number_type) {
                        source.number_types.push(NumberTypeSource {
                            number_type,
                            pattern: optional(fields[2]),
                            possible_lengths: lengths(fields[3]),
                            local_only_lengths: lengths(fields[4]),
                        });
                    }
                }
                "format" => {
                    if let Some(source) = sources.last_mut() {
                        source.formats.push(FormatSource {
                            pattern: fields[1],
                            leading_digits: optional(fields[2]),
                            national_prefix_rule: optional(fields[3]),
                            national_prefix_optional: fields[4] == "1",
                        });
                    }
                }
                _ => {}
            }
        }
        let mut source_by_region_id = HashMap::new();
        let mut non_geographic_source_by_country_code = HashMap::new();
        for (index, source) in sources.iter().enumerate() {
            if source.id == NON_GEOGRAPHIC_REGION {
                non_geographic_source_by_country_code.insert(source.country_code, index);
            } else {
                source_by_region_id.insert(source.id, index);
            }
        }
        let mut shortest_by_country_code: HashMap<u32, usize> = HashMap::new();
        for source in &sources {
            for general in source.number_types.iter().filter(|number_type| number_type.number_type == GENERAL) {
                if let Some(&shortest) = general.possible_lengths.first() {
                    let entry = shortest_by_country_code.entry(source.country_code).or_insert(shortest);
                    *entry = (*entry).min(shortest);
                }
            }
        }
        let min_length = shortest_by_country_code.values().copied().min().unwrap_or(1);
        let compiled_regions = sources.iter().map(|_| OnceLock::new()).collect();
        Metadata {
            regions_by_country_code,
            sources,
            compiled_regions,
            source_by_region_id,
            non_geographic_source_by_country_code,
            min_length,
            shortest_by_country_code,
        }
    }

    pub fn regions_of(&self, country_code: u32) -> Option<&Vec<&'static str>> {
        self.regions_by_country_code.get(&country_code)
    }

    pub fn shortest_length(&self, country_code: u32) -> usize {
        self.shortest_by_country_code.get(&country_code).copied().unwrap_or(0)
    }

    pub fn is_country_code(&self, country_code: u32) -> bool {
        self.regions_by_country_code.contains_key(&country_code)
    }

    pub fn main_region(&self, country_code: u32) -> Option<&'static str> {
        self.regions_by_country_code.get(&country_code).and_then(|regions| regions.first().copied())
    }

    pub fn region(&self, id: &str) -> Option<&Region> {
        self.source_by_region_id.get(id).map(|&index| self.compiled_region(index))
    }

    pub fn region_for(&self, country_code: u32, id: &str) -> Option<&Region> {
        if id == NON_GEOGRAPHIC_REGION {
            self.non_geographic_source_by_country_code.get(&country_code).map(|&index| self.compiled_region(index))
        } else {
            self.region(id)
        }
    }

    fn compiled_region(&self, index: usize) -> &Region {
        self.compiled_regions[index].get_or_init(|| {
            let source = &self.sources[index];
            let mut number_types: Vec<Option<NumberPattern>> = NUMBER_TYPES.iter().map(|_| None).collect();
            for number_type in &source.number_types {
                number_types[number_type.number_type] = Some(NumberPattern {
                    pattern: number_type.pattern.map(compile),
                    possible_lengths: number_type.possible_lengths.clone(),
                    local_only_lengths: number_type.local_only_lengths.clone(),
                });
            }
            Region {
                id: source.id,
                country_code: source.country_code,
                international_prefix: source.international_prefix.map(compile_prefix),
                national_prefix_for_parsing: source.national_prefix_for_parsing.map(compile_prefix),
                national_prefix_transform: source.national_prefix_transform,
                same_mobile_and_fixed_line: source.same_mobile_and_fixed_line,
                leading_digits: source.leading_digits.map(compile_prefix),
                number_types,
                formats: source
                    .formats
                    .iter()
                    .map(|format| Format {
                        pattern: compile(format.pattern),
                        leading_digits: format.leading_digits.map(compile_prefix),
                        national_prefix_rule: format.national_prefix_rule,
                        national_prefix_optional: format.national_prefix_optional,
                    })
                    .collect(),
            }
        })
    }

    #[cfg(test)]
    pub fn format_count_after_compiling_every_region(&self) -> usize {
        (0..self.sources.len()).map(|index| self.compiled_region(index).formats.len()).sum()
    }
}
