//! Wyrażenia cron (5 pól: minuta godzina dzień-miesiąca miesiąc dzień-tygodnia) liczone w czasie Europe/Warsaw.
//!
//! Obsługa: `*`, liczba, zakres `a-b`, lista `a,b,c`, krok `*/n`, `a-b/n`, `a/n`; nazwy miesięcy (`jan`…`dec`) i dni (`mon`…`sun`).
//! Dzień tygodnia: 0–7 (0 i 7 to niedziela). Gdy dzień miesiąca i dzień tygodnia są oba ograniczone, wystarczy jeden z nich (jak w Vixie cron).
//! Skróty `@hourly`, `@daily`, `@weekly`, `@monthly`, `@yearly` są rozwijane. Zmiana czasu: godzina z „dziury” wiosennej przesuwa się o godzinę,
//! godzina z nakładki jesiennej wypada raz (pierwsze wystąpienie) — tak samo jak w `jobs::resolve_local`.

use chrono::{DateTime, Datelike, Duration, NaiveDate, NaiveDateTime, Timelike, Utc};
use chrono_tz::Europe::Warsaw;

#[derive(Debug, Clone, PartialEq)]
pub struct Cron {
    minutes: Vec<bool>,   // 60
    hours: Vec<bool>,     // 24
    days: Vec<bool>,      // 1..=31 (indeks 0 nieużywany)
    months: Vec<bool>,    // 1..=12 (indeks 0 nieużywany)
    weekdays: Vec<bool>,  // 0..=6, 0 = niedziela
    day_restricted: bool,
    weekday_restricted: bool,
}

const MONTHS: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
const WEEKDAYS: [&str; 7] = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"];

fn value(token: &str, min: u32, max: u32, names: &[&str], name_base: u32) -> Result<u32, String> {
    let lower = token.to_lowercase();
    if let Some(index) = names.iter().position(|name| *name == lower) { return Ok(index as u32 + name_base); }
    let number: u32 = token.parse().map_err(|_| format!("Niepoprawna wartość „{token}” w wyrażeniu cron"))?;
    if number < min || number > max { return Err(format!("Wartość {number} poza zakresem {min}–{max} w wyrażeniu cron")); }
    Ok(number)
}

/// Zwraca zbiór dozwolonych wartości pola (indeks = wartość) oraz informację, czy pole jest ograniczone (nie jest samą gwiazdką).
fn field(text: &str, min: u32, max: u32, names: &[&str], name_base: u32) -> Result<(Vec<bool>, bool), String> {
    let mut set = vec![false; max as usize + 1];
    let mut restricted = true;
    for part in text.split(',') {
        if part.is_empty() { return Err("Puste pole na liście wyrażenia cron".into()); }
        let (range, step) = match part.split_once('/') {
            Some((range, step)) => {
                let step: u32 = step.parse().ok().filter(|s| *s > 0).ok_or_else(|| format!("Niepoprawny krok „{step}” w wyrażeniu cron"))?;
                (range, step)
            }
            None => (part, 1),
        };
        let (from, to) = if range == "*" {
            if step == 1 && !part.contains('/') && text == "*" { restricted = false; }
            (min, max)
        } else if let Some((a, b)) = range.split_once('-') {
            let (a, b) = (value(a, min, max, names, name_base)?, value(b, min, max, names, name_base)?);
            if a > b { return Err(format!("Zakres {a}-{b} jest odwrócony w wyrażeniu cron")); }
            (a, b)
        } else {
            let start = value(range, min, max, names, name_base)?;
            // „a/n” znaczy od a do końca zakresu co n; samo „a” to pojedyncza wartość.
            (start, if part.contains('/') { max } else { start })
        };
        let mut current = from;
        while current <= to { set[current as usize] = true; current += step; }
    }
    Ok((set, restricted))
}

impl Cron {
    pub fn parse(text: &str) -> Result<Cron, String> {
        let text = text.trim();
        let expanded = match text {
            "@hourly" => "0 * * * *",
            "@daily" | "@midnight" => "0 0 * * *",
            "@weekly" => "0 0 * * 0",
            "@monthly" => "0 0 1 * *",
            "@yearly" | "@annually" => "0 0 1 1 *",
            other => other,
        };
        let parts: Vec<&str> = expanded.split_whitespace().collect();
        if parts.len() != 5 { return Err("Wyrażenie cron ma mieć 5 pól: minuta godzina dzień miesiąc dzień-tygodnia".into()); }
        let (minutes, _) = field(parts[0], 0, 59, &[], 0)?;
        let (hours, _) = field(parts[1], 0, 23, &[], 0)?;
        let (mut days, day_restricted) = field(parts[2], 1, 31, &[], 0)?;
        days[0] = false;
        let (mut months, _) = field(parts[3], 1, 12, &MONTHS, 1)?;
        months[0] = false;
        let (mut weekdays, weekday_restricted) = field(parts[4], 0, 7, &WEEKDAYS, 0)?;
        if weekdays[7] { weekdays[0] = true; }
        weekdays.truncate(7);
        if !days.iter().any(|d| *d) || !months.iter().any(|m| *m) { return Err("Wyrażenie cron nie wskazuje żadnego dnia".into()); }
        Ok(Cron { minutes, hours, days, months, weekdays, day_restricted, weekday_restricted })
    }

    fn day_matches(&self, date: NaiveDate) -> bool {
        if !self.months[date.month() as usize] { return false; }
        let by_day = self.days[date.day() as usize];
        let by_weekday = self.weekdays[date.weekday().num_days_from_sunday() as usize];
        match (self.day_restricted, self.weekday_restricted) {
            (true, true) => by_day || by_weekday,
            (true, false) => by_day,
            (false, true) => by_weekday,
            (false, false) => true,
        }
    }

    /// Najbliższy termin ściśle po `after` (UTC), liczony w Europe/Warsaw. Szuka do ok. 9 lat, bo np. `0 0 29 2 *` bywa rzadkie.
    pub fn next_after(&self, after: DateTime<Utc>) -> Result<DateTime<Utc>, String> {
        let local = after.with_timezone(&Warsaw).naive_local();
        let start: NaiveDateTime = local.with_second(0).and_then(|v| v.with_nanosecond(0)).ok_or("Niepoprawna godzina")? + Duration::minutes(1);
        for offset in 0..(366 * 9) {
            let date = start.date() + Duration::days(offset);
            if !self.day_matches(date) { continue; }
            let (first_hour, first_minute) = if offset == 0 { (start.hour(), start.minute()) } else { (0, 0) };
            for hour in first_hour..24 {
                if !self.hours[hour as usize] { continue; }
                for minute in (if hour == first_hour { first_minute } else { 0 })..60 {
                    if !self.minutes[minute as usize] { continue; }
                    let candidate = date.and_hms_opt(hour, minute, 0).ok_or("Niepoprawna godzina")?;
                    let resolved = crate::jobs::resolve_local(candidate)?;
                    if resolved > after { return Ok(resolved); }
                }
            }
        }
        Err("Wyrażenie cron nie ma terminu w najbliższych latach".into())
    }

    /// Kolejne `count` terminów po `after` (podgląd w edytorze zadań).
    pub fn upcoming(&self, after: DateTime<Utc>, count: usize) -> Result<Vec<DateTime<Utc>>, String> {
        let mut out = Vec::with_capacity(count);
        let mut cursor = after;
        for _ in 0..count { cursor = self.next_after(cursor)?; out.push(cursor); }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn utc(text: &str) -> DateTime<Utc> { DateTime::parse_from_rfc3339(text).unwrap().with_timezone(&Utc) }
    fn local(date: DateTime<Utc>) -> String { date.with_timezone(&Warsaw).format("%Y-%m-%d %H:%M").to_string() }
    fn next(expr: &str, after: &str) -> String { local(Cron::parse(expr).unwrap().next_after(utc(after)).unwrap()) }

    #[test]
    fn every_five_minutes_and_exact_boundaries() {
        // 10:00 czasu lokalnego (zima, UTC+1) → następny termin jest ściśle późniejszy.
        assert_eq!(next("*/5 * * * *", "2026-01-15T09:00:00Z"), "2026-01-15 10:05");
        assert_eq!(next("*/5 * * * *", "2026-01-15T09:02:30Z"), "2026-01-15 10:05");
        assert_eq!(next("0 * * * *", "2026-01-15T09:00:00Z"), "2026-01-15 11:00");
    }

    #[test]
    fn daily_at_fixed_time_rolls_over_midnight_and_months() {
        assert_eq!(next("30 8 * * *", "2026-01-15T07:30:00Z"), "2026-01-16 08:30");
        assert_eq!(next("30 8 * * *", "2026-01-31T23:00:00Z"), "2026-02-01 08:30");
        assert_eq!(next("0 0 1 * *", "2026-12-15T12:00:00Z"), "2027-01-01 00:00");
    }

    #[test]
    fn weekdays_ranges_lists_and_sunday_as_zero_or_seven() {
        // 2026-01-14 to środa.
        assert_eq!(next("0 9 * * 1-5", "2026-01-16T09:00:00Z"), "2026-01-19 09:00"); // po piątku 10:00 → poniedziałek
        assert_eq!(next("0 9 * * 0", "2026-01-14T09:00:00Z"), "2026-01-18 09:00");
        assert_eq!(next("0 9 * * 7", "2026-01-14T09:00:00Z"), "2026-01-18 09:00");
        assert_eq!(next("0 9 * * mon,fri", "2026-01-14T09:00:00Z"), "2026-01-16 09:00");
        assert_eq!(next("15 10 * jan,mar *", "2026-02-01T00:00:00Z"), "2026-03-01 10:15");
    }

    #[test]
    fn day_of_month_and_weekday_both_restricted_means_either() {
        // 13. dnia miesiąca LUB piątek: po środzie 14.01 najbliższy jest piątek 16.01.
        assert_eq!(next("0 12 13 * 5", "2026-01-14T00:00:00Z"), "2026-01-16 12:00");
        // Po piątku 16.01 najbliższy jest piątek 23.01 (13. dnia miesiąca już minął).
        assert_eq!(next("0 12 13 * 5", "2026-01-16T12:00:00Z"), "2026-01-23 12:00");
    }

    #[test]
    fn steps_with_ranges_and_start() {
        assert_eq!(next("10-40/15 * * * *", "2026-01-15T09:00:00Z"), "2026-01-15 10:10");
        assert_eq!(next("10-40/15 * * * *", "2026-01-15T09:10:00Z"), "2026-01-15 10:25");
        assert_eq!(next("10-40/15 * * * *", "2026-01-15T09:25:00Z"), "2026-01-15 10:40");
        assert_eq!(next("45/20 * * * *", "2026-01-15T09:00:00Z"), "2026-01-15 10:45");
    }

    #[test]
    fn macros_expand() {
        assert_eq!(next("@daily", "2026-01-15T10:00:00Z"), "2026-01-16 00:00");
        assert_eq!(next("@hourly", "2026-01-15T09:10:00Z"), "2026-01-15 11:00");
        assert_eq!(next("@weekly", "2026-01-15T10:00:00Z"), "2026-01-18 00:00");
        assert_eq!(next("@monthly", "2026-01-15T10:00:00Z"), "2026-02-01 00:00");
        assert_eq!(next("@yearly", "2026-01-15T10:00:00Z"), "2027-01-01 00:00");
    }

    #[test]
    fn rare_dates_are_found() {
        assert_eq!(next("0 0 29 2 *", "2026-03-01T00:00:00Z"), "2028-02-29 00:00");
    }

    #[test]
    fn spring_gap_moves_by_an_hour_and_autumn_overlap_runs_once() {
        // 29.03.2026 02:30 nie istnieje (zmiana 02:00 → 03:00): termin przesuwa się na 03:30.
        assert_eq!(next("30 2 * * *", "2026-03-28T12:00:00Z"), "2026-03-29 03:30");
        // 25.10.2026 02:30 występuje dwa razy: bierzemy pierwsze (CEST), a po nim następny termin to już 26.10.
        let first = Cron::parse("30 2 * * *").unwrap().next_after(utc("2026-10-24T12:00:00Z")).unwrap();
        assert_eq!(first, utc("2026-10-25T00:30:00Z"));
        assert_eq!(local(Cron::parse("30 2 * * *").unwrap().next_after(first).unwrap()), "2026-10-26 02:30");
    }

    #[test]
    fn upcoming_lists_distinct_increasing_times() {
        let list = Cron::parse("0 8 * * *").unwrap().upcoming(utc("2026-01-15T10:00:00Z"), 3).unwrap();
        assert_eq!(list.iter().map(|d| local(*d)).collect::<Vec<_>>(), vec!["2026-01-16 08:00", "2026-01-17 08:00", "2026-01-18 08:00"]);
    }

    #[test]
    fn invalid_expressions_are_rejected_with_a_reason() {
        for bad in ["", "* * * *", "* * * * * *", "60 * * * *", "* 24 * * *", "* * 0 * *", "* * 32 * *", "* * * 13 *", "* * * * 8", "*/0 * * * *",
                    "5-1 * * * *", "a * * * *", "1,,2 * * * *", "@sometimes"] {
            assert!(Cron::parse(bad).is_err(), "powinno być odrzucone: {bad:?}");
        }
        // 30 lutego przechodzi parsowanie, ale nie ma żadnego terminu.
        assert!(Cron::parse("0 0 30 2 *").unwrap().next_after(Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap()).is_err());
    }
}
