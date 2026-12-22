use super::*;

fn flags(letters: &str) -> Flags {
    Flags { ignore_case: letters.contains('i'), multi_line: letters.contains('m'), dot_all: letters.contains('s') }
}

fn compile(pattern: &str, letters: &str) -> Regex {
    match Regex::with_flags(pattern, flags(letters)) {
        Ok(regex) => regex,
        Err(error) => panic!("{:?} refused: {:?}", pattern, error),
    }
}

fn assert_finds(pattern: &str, letters: &str, text: &str, want: &[Span]) {
    let got = compile(pattern, letters).find_all(text);
    assert_eq!(got, want.to_vec(), "{:?} on {:?}", pattern, text);
}

fn assert_groups(pattern: &str, letters: &str, text: &str, want: &[&[Option<Span>]]) {
    let got = compile(pattern, letters).captures_all(text);
    let want: Vec<Groups> = want.iter().map(|groups| groups.to_vec()).collect();
    assert_eq!(got, want, "{:?} on {:?}", pattern, text);
}

fn assert_refused(pattern: &str) {
    assert!(Regex::new(pattern).is_err(), "{:?} should be refused", pattern);
}

#[test]
fn matches_what_python_regex_finds() {
    assert_finds("abc", "", "xxabcxxabc", &[(2, 5), (7, 10)]);
    assert_finds("a|ab", "", "ab", &[(0, 1)]);
    assert_finds("ab|a", "", "ab", &[(0, 2)]);
    assert_finds("a*", "", "baaac", &[(0, 0), (1, 4), (4, 4), (5, 5)]);
    assert_finds("a*?", "", "aa", &[(0, 0), (0, 1), (1, 1), (1, 2), (2, 2)]);
    assert_finds("a+?b", "", "aaab", &[(0, 4)]);
    assert_finds("\\d*", "", "ab12c", &[(0, 0), (1, 1), (2, 4), (4, 4), (5, 5)]);
    assert_finds("x*", "", "", &[(0, 0)]);
    assert_finds("(a+)+$", "", "aaaab", &[]);
    assert_finds("a{2,3}", "", "aaaaaaa", &[(0, 3), (3, 6)]);
    assert_finds("a{2,3}?", "", "aaaaaaa", &[(0, 2), (2, 4), (4, 6)]);
    assert_finds("a{2}", "", "aaaaa", &[(0, 2), (2, 4)]);
    assert_finds("a{,2}b", "", "aaab", &[(1, 4)]);
    assert_finds("a{2,}", "", "a aa aaaa", &[(2, 4), (5, 9)]);
    assert_finds("x{}y", "", "x{}y", &[(0, 4)]);
    assert_finds("a{1,x}", "", "a{1,x}", &[(0, 6)]);
    assert_finds("[a-c]+", "", "xxabcbaxx", &[(2, 7)]);
    assert_finds("[^a-c]+", "", "xxabcbaxx", &[(0, 2), (7, 9)]);
    assert_finds("[]a]+", "", "a]]b", &[(0, 3)]);
    assert_finds("[a-]+", "", "a--b", &[(0, 3)]);
    assert_finds("[\\d.]+", "", "v1.2.3-x", &[(1, 6)]);
    assert_finds("[\\w-]+", "", "foo-bar baz", &[(0, 7), (8, 11)]);
    assert_finds("\\bfoo\\b", "", "foo foobar xfoo foo.", &[(0, 3), (16, 19)]);
    assert_finds("\\Bo\\B", "", "foo boot", &[(1, 2), (5, 6), (6, 7)]);
    assert_finds("^\\w+", "", "one two\nthree", &[(0, 3)]);
    assert_finds("^\\w+", "m", "one two\nthree", &[(0, 3), (8, 13)]);
    assert_finds("\\w+$", "", "one two\nthree\n", &[(8, 13)]);
    assert_finds("\\w+$", "m", "one two\nthree\nfour", &[(4, 7), (8, 13), (14, 18)]);
    assert_finds("a.c", "", "abc a\nc", &[(0, 3)]);
    assert_finds("a.c", "s", "abc a\nc", &[(0, 3), (4, 7)]);
    assert_finds("ABC", "i", "abc AbC", &[(0, 3), (4, 7)]);
    assert_finds("[A-Z]+", "i", "Hello World", &[(0, 5), (6, 11)]);
    assert_finds("(?i)hello", "", "HeLLo", &[(0, 5)]);
    assert_finds("a(?i:b)c", "", "aBc abC", &[(0, 3)]);
    assert_finds("(?i)a(?-i:b)c", "", "ABC AbC", &[(4, 7)]);
    assert_finds("(?:ab)+", "", "ababab", &[(0, 6)]);
    assert_finds("(a|b)*c", "", "abbac", &[(0, 5)]);
    assert_groups("(a|b)*c", "", "abbac", &[&[Some((0, 5)), Some((3, 4))]]);
    assert_finds("é+", "", "caféé!", &[(3, 7)]);
    assert_finds(".", "", "aé😀", &[(0, 1), (1, 3), (3, 7)]);
    assert_finds("\\w+", "", "naïve café", &[(0, 6), (7, 12)]);
    assert_finds("\\s+", "", "a \t\n b", &[(1, 5)]);
    assert_finds("\\S+", "", "a \t\n b", &[(0, 1), (5, 6)]);
    assert_finds("\\D+", "", "ab12cd", &[(0, 2), (4, 6)]);
    assert_finds("\\W+", "", "ab, cd!", &[(2, 4), (6, 7)]);
    assert_finds("(?<=\\$)\\d+", "", "cost $42 or 17", &[(6, 8)]);
    assert_finds("(?<!\\$)\\b\\d+", "", "cost $42 or 17", &[(12, 14)]);
    assert_finds("\\d+(?=px)", "", "12px 13em 14px", &[(0, 2), (10, 12)]);
    assert_finds("\\d+(?!px)", "", "12px 13em", &[(0, 1), (5, 7)]);
    assert_finds("\\b(?!1\\d{12}(?!\\d))\\d{13}\\b", "", "1234567890123 2234567890123", &[(14, 27)]);
    assert_finds("(?<=\\bclaim(?:\\s*#\\s*|\\s+))\\d{6}", "i", "Claim # 123456 and claim  654321 not xclaim 111111", &[(8, 14), (26, 32)]);
    assert_finds("(?=[A-Z0-9-]{6,20}\\b)(?=[A-Z0-9-]*\\d)[A-Z]{1,5}-?[A-Z0-9]{5,14}\\b", "i", "member ABCDEF-1 and XY12345 zz", &[(7, 13), (20, 27)]);
    assert_finds("\\x41\\u00e9\\t", "", "Aé\t", &[(0, 4)]);
    assert_finds("a\\.b", "", "a.b axb", &[(0, 3)]);
    assert_finds("(?P<year>\\d{4})-(?<m>\\d\\d)", "", "2024-05", &[(0, 7)]);
    assert_groups("(?P<year>\\d{4})-(?<m>\\d\\d)", "", "2024-05", &[&[Some((0, 7)), Some((0, 4)), Some((5, 7))]]);
    assert_finds("(?#note)ab", "", "ab", &[(0, 2)]);
    assert_finds("(com|community)", "", "community", &[(0, 3)]);
    assert_groups("(com|community)", "", "community", &[&[Some((0, 3)), Some((0, 3))]]);
    assert_finds("(?:x|xy|xyz)!", "", "xyz!", &[(0, 4)]);
    assert_finds("(?:ab|a|abc)c", "", "abc", &[(0, 3)]);
    assert_finds("(?:cab|ca|cafe)\\b", "", "cafe ca cab", &[(0, 4), (5, 7), (8, 11)]);
    assert_finds("\\Aab", "", "abab", &[(0, 2)]);
    assert_finds("ab\\Z", "", "abab\n", &[]);
    assert_finds("ab$", "", "abab\n", &[(2, 4)]);
    assert_finds("[\\s\\d]+", "", "a 1 2b", &[(1, 5)]);
    assert_finds("[^\\s\\d]+", "", "a 1 2b", &[(0, 1), (5, 6)]);
    assert_finds("[\\W\\d]+", "", "a1,b", &[(1, 3)]);
    assert_finds("(a)|(b)", "", "ab", &[(0, 1), (1, 2)]);
    assert_groups("(a)|(b)", "", "ab", &[&[Some((0, 1)), Some((0, 1)), None], &[Some((1, 2)), None, Some((1, 2))]]);
    assert_finds("", "", "ab", &[(0, 0), (1, 1), (2, 2)]);
    assert_finds("a|", "", "ab", &[(0, 1), (1, 1), (2, 2)]);
    assert_finds("\\$\\d", "", "$1", &[(0, 2)]);
    assert_finds("[.]", "", "a.b", &[(1, 2)]);
    assert_finds("[\\]]", "", "a]b", &[(1, 2)]);
    assert_finds("[\\b]", "", "a\u{8}b", &[(1, 2)]);
    assert_refused("[z-a]");
    assert_refused("a**");
    assert_refused("*a");
    assert_refused("(ab");
    assert_refused("ab)");
    assert_refused("[ab");
    assert_refused("\\q");
    assert_refused("a{3,2}");
}

#[test]
fn finds_from_an_offset() {
    let word_start = Regex::new(r"\bab").unwrap();
    assert_eq!(word_start.find_at("ab ab", 1), Some((3, 5)));
    assert_eq!(word_start.find_at("xab", 1), None);
    assert_eq!(word_start.find_at("ab", 3), None);
    let after_letter = Regex::new(r"(?<=x)y").unwrap();
    assert_eq!(after_letter.find_at("xy", 1), Some((1, 2)));
}

#[test]
fn matches_whole_texts() {
    let either = Regex::new(r"a|ab").unwrap();
    assert!(either.is_full_match("ab"));
    assert!(either.is_full_match("a"));
    assert!(!either.is_full_match("abc"));
    assert!(either.is_match("xxab"));
    assert!(!Regex::new("^b").unwrap().is_match("ab"));
    let user_id = compile("user_?id", "i");
    assert!(user_id.is_full_match("User_ID"));
    assert!(!user_id.is_full_match("username"));
}

#[test]
fn tests_sets_of_patterns() {
    let set = RegexSet::new(&["pass(word)?", r"api[-_]?key", "token"]).unwrap();
    assert!(set.is_full_match_any("password"));
    assert!(set.is_full_match_any("api-key"));
    assert!(!set.is_full_match_any("tokens"));
    assert!(!RegexSet::new(&[]).unwrap().is_full_match_any(""));
    let error = RegexSet::new(&["ok", "(bad"]).err().unwrap();
    assert!(error.reason.starts_with("pattern 1"));
}

#[test]
fn runs_in_linear_time() {
    let text = "a".repeat(10_000);
    let nested_plus = Regex::new("(a+)+$").unwrap();
    assert_eq!(nested_plus.find_all(&(text.clone() + "b")), vec![]);
    assert_eq!(nested_plus.find_all(&text), vec![(0, 10_000)]);
    assert!(!Regex::new("(a|a)*b").unwrap().is_match(&text));
    assert!(!Regex::new("(x+x+)+y").unwrap().is_match(&"x".repeat(10_000)));
    let lookahead = Regex::new(r"(?=[a-z]*\d)[a-z]+").unwrap();
    assert_eq!(lookahead.find_all(&text), vec![]);
}

#[test]
fn refuses_what_it_lacks() {
    assert_refused(r"(\w)\1");
    assert_refused(r"(?P=name)");
    assert_refused(r"a*+");
    assert_refused(r"(?x)a b");
    assert_refused(r"(?(1)a|b)");
    assert_refused(&"(".repeat(200));
    assert!(Regex::new(r"(((a{1000}){1000}){1000})").is_err());
    let error = Regex::new("ab(cd").err().unwrap();
    assert_eq!(error.at, 5);
}

#[test]
fn shares_the_thread_cache_across_patterns() {
    let big = Regex::new(r"\w{1,200}@\w+").unwrap();
    let small = Regex::new(r"\d+").unwrap();
    assert_eq!(big.find_all("me@host"), vec![(0, 7)]);
    assert_eq!(small.find_all("a1b22"), vec![(1, 2), (3, 5)]);
    assert_eq!(big.find_all("x y@z"), vec![(2, 5)]);
}

#[test]
fn agrees_whether_or_not_the_dfa_decides_lookarounds() {
    assert_finds(r"\b(?=\w*\d)[a-z]+\d*\b", "", "alpha beta gamma1 delta 9x", &[(11, 17)]);
    assert_finds(r"(?<![\w:])\d+\.\d+", "", "v1.2 a:3.4 5.6 x7.8 9.0", &[(11, 14), (20, 23)]);
    assert_finds(r"(?<!\d)\d{3}(?!\d)", "", "1234 567 89 012 3456 789", &[(5, 8), (12, 15), (21, 24)]);
    assert_finds(r"\d+$", "", "a1\nb22\n", &[(4, 6)]);
    assert_finds(r"^\w+$", "m", "one\ntwo three\nfour\n", &[(0, 3), (14, 18)]);
    assert_finds(r"\bé\w*", "", "café élan été", &[(6, 11), (12, 17)]);
    assert_finds(r"x*", "", "axxb", &[(0, 0), (1, 3), (3, 3), (4, 4)]);
    assert_finds(r"[a-c]+", "i", "xxABCxxabca", &[(2, 5), (7, 11)]);
}

#[test]
fn falls_back_to_the_pike_vm_when_dfa_states_exceed_the_limit() {
    let mut xorshift: u32 = 2463534242;
    let mut text = String::new();
    for _ in 0..3000 {
        xorshift ^= xorshift << 13;
        xorshift ^= xorshift >> 17;
        xorshift ^= xorshift << 5;
        text.push(if xorshift & 1 == 0 { 'a' } else { 'b' });
    }
    text.replace_range(2986..2987, "a");
    text.push('c');
    assert_finds(r"a[ab]{13}c", "", &text, &[(2986, 3001)]);
}

#[test]
fn a_dropped_regex_leaves_no_table_of_states_behind() {
    let cached = || with_thread_cache(|cache| cache.dfas_by_regex.len());
    let kept = Regex::new("kept").unwrap();
    assert!(kept.is_match("kept"));
    let before = cached();
    for _ in 0..10 {
        assert!(Regex::new("dropped").unwrap().is_match("dropped"));
    }
    assert!(kept.is_match("kept"));
    assert!(cached() <= before + 1);
}
