use random::SplitMix64;
use synth::Date;

use crate::labeled_text::{labeled, optionally_labeled, plain, Segment};

const WEEKDAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const SAKAMOTO_MONTH_OFFSETS: [u32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];

#[derive(Clone, Copy)]
pub enum DateFormat {
    Iso,
    Us,
    UsUnpadded,
    DayMonthYearUppercase,
    Long,
    DayMonthYearDashed,
    MonthDayYear,
    Compact,
    DayFirstDotted,
    UsShortYear,
    YearFirstSlashed,
    LongOrdinal,
    IsoAtMidnightUtc,
    MonthDayYearWithComma,
    IsoAtMidnight,
    DayFirstDottedShortYear,
}

pub const DATE_FORMATS: [DateFormat; 16] = [
    DateFormat::Iso,
    DateFormat::Us,
    DateFormat::UsUnpadded,
    DateFormat::DayMonthYearUppercase,
    DateFormat::Long,
    DateFormat::DayMonthYearDashed,
    DateFormat::MonthDayYear,
    DateFormat::Compact,
    DateFormat::DayFirstDotted,
    DateFormat::UsShortYear,
    DateFormat::YearFirstSlashed,
    DateFormat::LongOrdinal,
    DateFormat::IsoAtMidnightUtc,
    DateFormat::MonthDayYearWithComma,
    DateFormat::IsoAtMidnight,
    DateFormat::DayFirstDottedShortYear,
];
pub const DATE_FORMATS_WITH_A_NAMED_MONTH: [DateFormat; 4] =
    [DateFormat::Long, DateFormat::LongOrdinal, DateFormat::DayMonthYearUppercase, DateFormat::MonthDayYearWithComma];

pub fn month_abbreviation(date: Date) -> &'static str {
    &date.month_name()[..3]
}

pub fn weekday_abbreviation(date: Date) -> &'static str {
    let year = if date.month < 3 { date.year - 1 } else { date.year };
    let offset = SAKAMOTO_MONTH_OFFSETS[date.month as usize - 1];
    WEEKDAYS[((year + year / 4 - year / 100 + year / 400 + offset + date.day) % 7) as usize]
}

fn ordinal_day(date: Date) -> String {
    let suffix = match date.day {
        1 | 21 | 31 => "st",
        2 | 22 => "nd",
        3 | 23 => "rd",
        _ => "th",
    };
    format!("{}{suffix}", date.day)
}

pub fn date_segments(date: Date, format: DateFormat) -> Vec<Segment> {
    let Date { year, month, day } = date;
    let text = match format {
        DateFormat::IsoAtMidnightUtc => return vec![labeled(&date.iso(), "DATE_TIME"), plain("T"), optionally_labeled("00:00:00Z", "DATE_TIME")],
        DateFormat::IsoAtMidnight => return vec![labeled(&date.iso(), "DATE_TIME"), plain(" "), optionally_labeled("00:00:00", "DATE_TIME")],
        DateFormat::Iso => date.iso(),
        DateFormat::Us => date.us(),
        DateFormat::UsUnpadded => format!("{month}/{day}/{year}"),
        DateFormat::DayMonthYearUppercase => format!("{day} {} {year}", month_abbreviation(date).to_uppercase()),
        DateFormat::Long => date.long(),
        DateFormat::DayMonthYearDashed => format!("{day:02}-{}-{year}", month_abbreviation(date)),
        DateFormat::MonthDayYear => format!("{} {day} {year}", month_abbreviation(date)),
        DateFormat::Compact => format!("{year}{month:02}{day:02}"),
        DateFormat::DayFirstDotted => format!("{day:02}.{month:02}.{year}"),
        DateFormat::UsShortYear => format!("{month}/{day}/{:02}", year % 100),
        DateFormat::YearFirstSlashed => format!("{year}/{month:02}/{day:02}"),
        DateFormat::LongOrdinal => format!("{} {}, {year}", date.month_name(), ordinal_day(date)),
        DateFormat::MonthDayYearWithComma => format!("{} {day:02}, {year}", month_abbreviation(date)),
        DateFormat::DayFirstDottedShortYear => format!("{day:02}.{month:02}.{:02}", year % 100),
    };
    vec![labeled(&text, "DATE_TIME")]
}

pub fn random_date(random: &mut SplitMix64, first_year: u64, last_year: u64) -> Date {
    Date {
        year: random.between(first_year, last_year) as u32,
        month: random.between(1, 12) as u32,
        day: random.between(1, 28) as u32,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::labeled_text::LabeledText;

    #[test]
    fn a_midnight_time_is_optional() {
        let mut text = LabeledText::default();
        for segment in &date_segments(Date { year: 1984, month: 3, day: 7 }, DateFormat::IsoAtMidnight) {
            text.push(segment);
        }
        assert_eq!(text.text, "1984-03-07 00:00:00");
        assert_eq!((text.spans[0].start, text.spans[0].end, text.spans[0].optional), (0, 10, false));
        assert_eq!((text.spans[1].start, text.spans[1].end, text.spans[1].optional), (11, 19, true));
    }
}
