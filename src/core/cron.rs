//! `etc/crontab`: five-field schedules, checked once a minute while Sunucuk is open.
pub const TEMPLATE: &str = "# minute hour day month weekday  command   (weekday: 0 or 7 = Sunday)\n# * * * * *  php D:\\sites\\shop\\artisan schedule:run\n";

#[derive(Clone, Debug, PartialEq)]
pub struct Job { fields: [Vec<u8>; 5], day_star: bool, week_star: bool, pub command: String }

fn field(s: &str, lo: u8, hi: u8) -> Option<Vec<u8>> {
    let mut v = vec![];
    for part in s.split(',') {
        let (range, step) = part.split_once('/').map_or((part, "1"), |x| x);
        let step: u8 = step.parse().ok().filter(|&n| n > 0)?;
        let (a, b) = match range.split_once('-') {
            _ if range == "*" => (lo, hi),
            Some((a, b)) => (a.parse().ok()?, b.parse().ok()?),
            None => { let a: u8 = range.parse().ok()?; (a, if part.contains('/') { hi } else { a }) }
        };
        if a < lo || b > hi || a > b { return None; }
        v.extend((a..=b).step_by(step as usize));
    }
    Some(v)
}

pub fn parse_line(l: &str) -> Option<Job> {
    let mut rest = l.trim();
    if rest.starts_with('#') { return None; }
    let mut f = vec![];
    for _ in 0..5 {
        let (a, b) = rest.split_once(char::is_whitespace)?;
        f.push(a);
        rest = b.trim_start();
    }
    let mut week = field(f[4], 0, 7)?;
    if week.contains(&7) { week.push(0); }
    let fields = [field(f[0], 0, 59)?, field(f[1], 0, 23)?, field(f[2], 1, 31)?, field(f[3], 1, 12)?, week];
    (!rest.is_empty()).then(|| Job { fields, day_star: f[2].starts_with('*'), week_star: f[4].starts_with('*'), command: rest.into() })
}

impl Job {
    pub fn due(&self, now: time::OffsetDateTime) -> bool {
        let f = &self.fields;
        let (day, week) = (f[2].contains(&now.day()), f[4].contains(&now.weekday().number_days_from_sunday()));
        // Classic cron: when both day fields are restricted, either one matching is enough.
        let date = if self.day_star || self.week_star { day && week } else { day || week };
        f[0].contains(&now.minute()) && f[1].contains(&now.hour()) && f[3].contains(&u8::from(now.month())) && date
    }
}

pub fn load(path: &std::path::Path) -> Vec<Job> {
    std::fs::read_to_string(path).unwrap_or_default().lines().filter_map(parse_line).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::datetime;

    #[test]
    fn schedules_match_the_right_minutes() {
        let wed = datetime!(2026-12-23 14:30 UTC);
        for (s, want) in [
            ("* * * * * x", true), ("*/15 14 * * * x", true), ("31 * * * * x", false), ("30 9-17 * * 1-5 x", true),
            ("30 14 * * 0 x", false), ("30 14 1 * 3 x", true), ("30 14 23 12 * x", true), ("0,30 * * * * x", true),
        ] {
            assert_eq!(parse_line(s).unwrap().due(wed), want, "{s}");
        }
        assert!(parse_line("0 0 * * 7 x").unwrap().due(datetime!(2026-12-27 0:00 UTC)));
        for bad in ["61 * * * * x", "* * * * *", "a * * * * x", "*/0 * * * * x", "# * * * * x"] {
            assert_eq!(parse_line(bad), None, "{bad}");
        }
    }
}
