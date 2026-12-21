#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Verdict {
    Valid,
    Invalid,
    Acceptable,
}

pub(crate) struct Case {
    pub(crate) verdict: Verdict,
    pub(crate) fields: Vec<Vec<u8>>,
}

pub(crate) struct Group {
    pub(crate) fields: Vec<Vec<u8>>,
    pub(crate) cases: Vec<Case>,
}

fn field_bytes(field: &str) -> Vec<u8> {
    if field == "-" {
        Vec::new()
    } else {
        hex::decode(field).unwrap_or_default()
    }
}

fn verdict(code: &str) -> Verdict {
    match code {
        "v" => Verdict::Valid,
        "i" => Verdict::Invalid,
        _ => Verdict::Acceptable,
    }
}

pub(crate) fn groups(parts: &[&str]) -> Vec<Group> {
    let mut groups: Vec<Group> = Vec::new();
    for part in parts {
        for line in part.lines() {
            let mut fields = line.split(' ');
            let kind = fields.next().unwrap();
            let rest: Vec<&str> = fields.collect();
            if kind == "G" {
                groups.push(Group { fields: rest.iter().map(|field| field_bytes(field)).collect(), cases: Vec::new() });
            } else {
                let case = Case { verdict: verdict(rest[0]), fields: rest[1..].iter().map(|field| field_bytes(field)).collect() };
                groups.last_mut().unwrap().cases.push(case);
            }
        }
    }
    groups
}

pub(crate) fn check_all(parts: &[&str], expected_cases: usize, mut check: impl FnMut(&Group, &Case)) {
    let mut cases = 0;
    for group in groups(parts) {
        for case in &group.cases {
            check(&group, case);
            cases += 1;
        }
    }
    assert_eq!(cases, expected_cases);
}

pub(crate) fn assert_verdict(verdict: Verdict, accepted: bool, scheme: &str) {
    match verdict {
        Verdict::Valid => assert!(accepted, "{scheme} refused a valid case"),
        Verdict::Invalid => assert!(!accepted, "{scheme} accepted an invalid case"),
        Verdict::Acceptable => {}
    }
}
