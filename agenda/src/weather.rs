//! The weather over the person's city, hour by hour, from Open-Meteo. It is asked for the name of a city, and for a place that is rounded to about a
//! kilometre. It gets nothing else: no address, no name, no key. What it says is free for personal use, and whoever shows it names it.
use engine::sync::Method;
use engine::when;
use engine::worker::Request;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::line::escape;

/// Whoever shows the weather shows this too, with its page. The licence of the data (CC BY 4.0) asks for it.
pub const CREDIT: (&str, &str) = ("Weather by Open-Meteo.com", "https://open-meteo.com/");
/// An answer counts for so long, and something that did not work is tried again after this.
pub const FRESH: u32 = 30 * 60;
pub const AGAIN: u32 = 5 * 60;

const HOUR: u32 = 3_600;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct City {
    pub name: String,
    /// The state or the country, for those who live in one of several cities with one name.
    pub around: String,
    pub zone: String,
    pub latitude: f64,
    pub longitude: f64,
}

impl City {
    /// "Melbourne, Victoria".
    pub fn whole(&self) -> String {
        if self.around.is_empty() { self.name.clone() } else { format!("{}, {}", self.name, self.around) }
    }
}

/// What is in the air, each from 0 to 1.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Air {
    pub cloud: f64,
    pub rain: f64,
    pub wind: f64,
    pub thunder: f64,
    pub fog: f64,
    pub snow: f64,
}

/// The one thing that somebody would say about it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Clear,
    Fair,
    Cloud,
    Wind,
    Fog,
    Rain,
    Snow,
    Storm,
}

/// An hour, from its beginning on.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Hour {
    pub time: u32,
    /// In Celsius.
    pub degrees: f64,
    pub air: Air,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Weather {
    pub city: City,
    pub hours: Vec<Hour>,
    /// When the sun comes up and goes down, for each day.
    pub suns: Vec<(u32, u32)>,
    pub asked: u32,
}

fn mix(a: f64, b: f64, k: f64) -> f64 {
    a + (b - a) * k
}

impl Air {
    pub fn mix(self, to: Self, k: f64) -> Self {
        let k = k.clamp(0.0, 1.0);
        Self {
            cloud: mix(self.cloud, to.cloud, k), rain: mix(self.rain, to.rain, k), wind: mix(self.wind, to.wind, k),
            thunder: mix(self.thunder, to.thunder, k), fog: mix(self.fog, to.fog, k), snow: mix(self.snow, to.snow, k),
        }
    }

    pub fn kind(self) -> Kind {
        match self {
            _ if self.thunder > 0.5 => Kind::Storm,
            _ if self.snow > 0.25 => Kind::Snow,
            _ if self.rain > 0.25 => Kind::Rain,
            _ if self.fog > 0.5 => Kind::Fog,
            _ if self.wind > 0.6 => Kind::Wind,
            _ if self.cloud > 0.7 => Kind::Cloud,
            _ if self.cloud > 0.35 => Kind::Fair,
            _ => Kind::Clear,
        }
    }

    /// Two or three words for it.
    pub fn name(self, is_night: bool) -> &'static str {
        match self.kind() {
            Kind::Clear => if is_night { "Clear night" } else { "Clear" },
            Kind::Fair => "Partly cloudy",
            Kind::Cloud => "Cloudy",
            Kind::Wind => "Windy",
            Kind::Fog => "Fog",
            Kind::Rain => if self.rain > 0.8 { "Heavy rain" } else if self.rain < 0.45 { "Light rain" } else { "Rain" },
            Kind::Snow => "Snow",
            Kind::Storm => "Thunderstorm",
        }
    }
}

/// How much falls in an hour, as something to look at: a drizzle is there at once, and from eight millimetres on it pours.
fn falls(millimetres: f64) -> f64 {
    if millimetres < 0.1 { 0.0 } else { (0.3 + 0.7 * (millimetres / 8.0).sqrt()).min(1.0) }
}

/// The city that the clock of this Mac is named after: "Australia/Melbourne" is Melbourne. A clock that goes by nothing but the hour names none.
pub fn city_of(zone: &str) -> Option<String> {
    let (area, city) = (zone.split('/').next()?, zone.rsplit_once('/')?.1);
    (!matches!(area, "Etc" | "GMT" | "UTC" | "SystemV" | "US")).then(|| city.replace('_', " ")).filter(|city| !city.is_empty())
}

fn get(url: String) -> Request {
    Request { method: Method::Get, url, token: String::new(), kind: "", body: None, more: vec![] }
}

/// Asks where a city is.
pub fn search(name: &str) -> Request {
    get(format!("https://geocoding-api.open-meteo.com/v1/search?name={}&count=10&language=en&format=json", escape(name.trim())))
}

/// The cities with this name, those in the person's own time zone first and the larger ones before the smaller.
pub fn cities(answer: &[u8], zone: &str) -> Vec<City> {
    let answer: Value = serde_json::from_slice(answer).unwrap_or_default();
    let text = |one: &Value, name: &str| one[name].as_str().unwrap_or_default().to_string();
    let mut all: Vec<City> = answer["results"].as_array().into_iter().flatten().filter_map(|one| Some(City {
        name: text(one, "name"),
        around: [text(one, "admin1"), text(one, "country")].into_iter().find(|name| !name.is_empty() && *name != text(one, "name")).unwrap_or_default(),
        zone: text(one, "timezone"),
        latitude: one["latitude"].as_f64().filter(|at| at.abs() <= 90.0)?,
        longitude: one["longitude"].as_f64().filter(|at| at.abs() <= 180.0)?,
    })).filter(|city| !city.name.is_empty()).collect();
    all.sort_by_key(|city| city.zone != zone);
    all
}

/// Asks for the weather of today and tomorrow in a city.
pub fn ask(city: &City) -> Request {
    get(format!(
        "https://api.open-meteo.com/v1/forecast?latitude={:.2}&longitude={:.2}&hourly=temperature_2m,weather_code,cloud_cover,precipitation,wind_gusts_10m&daily=sunrise,sunset&timezone=auto&timeformat=unixtime&forecast_days=2",
        city.latitude, city.longitude
    ))
}

/// Reads the forecast. `None` when it is none.
pub fn read(city: &City, answer: &[u8], now: u32) -> Option<Weather> {
    let answer: Value = serde_json::from_slice(answer).ok()?;
    let row = |part: &str, name: &str| -> Vec<Option<f64>> { answer[part][name].as_array().into_iter().flatten().map(Value::as_f64).collect() };
    let hourly = |name: &str| row("hourly", name);
    let (times, degrees, codes, clouds, wet, gusts) =
        (hourly("time"), hourly("temperature_2m"), hourly("weather_code"), hourly("cloud_cover"), hourly("precipitation"), hourly("wind_gusts_10m"));
    let at = |all: &[Option<f64>], n: usize| all.get(n).copied().flatten().unwrap_or_default();
    let hours: Vec<Hour> = (0..times.len()).filter_map(|n| {
        let time = times[n].filter(|time| (1.0..4e9).contains(time))? as u32;
        let degrees = degrees.get(n).copied().flatten()?;
        // What falls and blows is told at the end of its hour, and the clouds as they are at its beginning.
        let then = (n + 1).min(times.len() - 1);
        let (code, code_then) = (at(&codes, n) as u32, at(&codes, then) as u32);
        let is_snow = matches!(code_then, 71..=77 | 85 | 86);
        let fall = falls(at(&wet, then));
        Some(Hour { time, degrees, air: Air {
            // Nothing falls from a blue sky, also where only a small cloud is told of.
            cloud: (at(&clouds, n) / 100.0).clamp(0.0, 1.0).max(fall * 0.9),
            rain: if is_snow { 0.0 } else if matches!(code_then, 95..=99) { fall.max(0.5) } else { fall },
            wind: ((at(&gusts, then) - 25.0) / 40.0).clamp(0.0, 1.0),
            thunder: f64::from(matches!(code_then, 95..=99)),
            fog: if matches!(code, 45 | 48) { 0.8 } else { 0.0 },
            snow: if is_snow { fall.max(0.4) } else { 0.0 },
        } })
    }).collect();
    let suns = row("daily", "sunrise").into_iter().zip(row("daily", "sunset")).filter_map(|(up, down)| {
        // In the far north there are days without one of them.
        let (up, down) = (up? as u32, down? as u32);
        (down > up.saturating_add(HOUR)).then_some((up, down))
    }).collect();
    (!hours.is_empty()).then(|| Weather { city: city.clone(), hours, suns, asked: now })
}

impl Weather {
    /// An invented day around `now` with the same air at every hour, to look at.
    pub fn invented(now: u32, air: Air, degrees: f64) -> Self {
        let day = when::midnight(now, 0);
        let hours = (0..48).map(|n| Hour { time: day + n * HOUR, degrees, air }).collect();
        Self { city: City { name: "Nowhere".into(), ..City::default() }, hours, suns: vec![(day + 7 * HOUR, day + 18 * HOUR)], asked: now }
    }

    /// The hour that `time` is in, or the next one to it.
    fn row(&self, time: u32) -> usize {
        self.hours.partition_point(|hour| hour.time <= time).saturating_sub(1)
    }

    /// The air at a moment. Halfway through an hour it is that of the hour, and between two it goes over from one to the other.
    pub fn air(&self, time: u32) -> Air {
        let Some(first) = self.hours.first() else { return Air::default() };
        let half = time.saturating_sub(HOUR / 2).max(first.time);
        let n = self.row(half);
        let one = self.hours[n];
        self.hours.get(n + 1).map_or(one.air, |next| one.air.mix(next.air, f64::from(half - one.time) / f64::from(next.time.saturating_sub(one.time).max(1))))
    }

    pub fn degrees(&self, time: u32) -> f64 {
        let Some(first) = self.hours.first() else { return 0.0 };
        let time = time.max(first.time);
        let n = self.row(time);
        let one = self.hours[n];
        self.hours.get(n + 1).map_or(one.degrees, |next| mix(one.degrees, next.degrees, (f64::from(time - one.time) / f64::from(next.time.saturating_sub(one.time).max(1))).min(1.0)))
    }

    /// Whether it says anything about this moment.
    pub fn knows(&self, time: u32) -> bool {
        self.hours.first().is_some_and(|first| first.time <= time) && self.hours.last().is_some_and(|last| time < last.time + HOUR)
    }

    /// When the sun comes up and goes down on the day of `time`.
    pub fn sun(&self, time: u32) -> Option<(u32, u32)> {
        let day = when::midnight(time, 0)..when::midnight(time, -1);
        self.suns.iter().find(|(up, down)| day.contains(&(up / 2 + down / 2))).copied()
    }

    pub fn is_night(&self, time: u32) -> bool {
        self.sun(time).is_some_and(|(up, down)| time < up || time >= down)
    }

    /// "23°".
    pub fn heat(&self, time: u32) -> String {
        heat(self.degrees(time))
    }

    /// What somebody who goes out wants to know, short: "Storm at 2 pm", "Rain until 4 pm", or what it is like now. It looks no further than `till`.
    pub fn short(&self, now: u32, till: u32) -> String {
        self.turns(now, till, 1).pop().unwrap_or_else(|| self.air(now).name(self.is_night(now)).into())
    }

    /// The same in a sentence, with what comes after: "Clear, windy at noon, storm at 2 pm".
    pub fn tells(&self, now: u32, till: u32) -> String {
        let turns = self.turns(now, till, 2);
        let begin = self.air(now).name(self.is_night(now)).to_string();
        // "Rain until 4 pm" says already how it is now.
        let mut all = if turns.first().is_some_and(|turn| turn.contains(" until ")) { vec![] } else { vec![begin] };
        all.extend(turns);
        let mut all = all.into_iter();
        let first = all.next().unwrap_or_default();
        all.fold(first, |text, turn| format!("{text}, {}", lower(&turn)))
    }

    /// The next things that change, for those who want to stay dry.
    fn turns(&self, now: u32, till: u32, most: usize) -> Vec<String> {
        let word = |kind: Kind| match kind {
            Kind::Storm => Some("Storm"),
            Kind::Snow => Some("Snow"),
            Kind::Rain => Some("Rain"),
            Kind::Wind => Some("Windy"),
            Kind::Fog => Some("Fog"),
            Kind::Clear | Kind::Fair | Kind::Cloud => None,
        };
        let here = self.row(now);
        let Some(first) = self.hours.get(here).filter(|_| self.knows(now)) else { return vec![] };
        let (mut before, mut all) = (word(first.air.kind()), vec![]);
        for hour in self.hours[here + 1..].iter().take_while(|hour| hour.time <= till) {
            let next = word(hour.air.kind());
            if next == before {
                continue;
            }
            match (before, next) {
                (Some(old), None) if all.is_empty() => all.push(format!("{old} until {}", hand(hour.time))),
                (_, Some(new)) => all.push(format!("{new} at {}", hand(hour.time))),
                _ => {}
            }
            before = next;
            if all.len() >= most {
                break;
            }
        }
        all
    }
}

fn lower(text: &str) -> String {
    let mut letters = text.chars();
    letters.next().map(|first| first.to_lowercase().chain(letters).collect()).unwrap_or_default()
}

/// "23°", and never "-0°".
pub fn heat(degrees: f64) -> String {
    format!("{}\u{b0}", degrees.round() as i32)
}

/// "2 pm" for a whole hour, or as the person writes the time.
pub fn hand(time: u32) -> String {
    spoken(&when::at(time))
}

fn spoken(clock: &str) -> String {
    match clock.split_once(' ') {
        Some((hour, half)) => format!("{} {}", hour.strip_suffix(":00").unwrap_or(hour), half.to_lowercase()),
        None => clock.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An invented day of 24 hours with the same weather, from the last midnight on.
    fn answer(change: impl Fn(usize) -> (u32, f64, f64, f64)) -> (u32, Vec<u8>) {
        let day = when::midnight(1_798_340_000, 0);
        let hours: Vec<usize> = (0..24).collect();
        let row = |n: &usize| change(*n);
        let all = serde_json::json!({
            "hourly": {
                "time": hours.iter().map(|n| day + *n as u32 * HOUR).collect::<Vec<_>>(),
                "temperature_2m": hours.iter().map(|n| 10.0 + *n as f64).collect::<Vec<_>>(),
                "weather_code": hours.iter().map(|n| row(n).0).collect::<Vec<_>>(),
                "cloud_cover": hours.iter().map(|n| row(n).1).collect::<Vec<_>>(),
                "precipitation": hours.iter().map(|n| row(n).2).collect::<Vec<_>>(),
                "wind_gusts_10m": hours.iter().map(|n| row(n).3).collect::<Vec<_>>(),
            },
            "daily": { "sunrise": [day + 6 * HOUR], "sunset": [day + 20 * HOUR] },
        });
        (day, all.to_string().into_bytes())
    }

    fn weather(change: impl Fn(usize) -> (u32, f64, f64, f64)) -> (u32, Weather) {
        let (day, answer) = answer(change);
        (day, read(&City { name: "Testville".into(), ..City::default() }, &answer, day).unwrap())
    }

    #[test]
    fn names_the_city_of_the_clock() {
        assert_eq!(city_of("Australia/Melbourne").as_deref(), Some("Melbourne"));
        assert_eq!(city_of("America/Argentina/Buenos_Aires").as_deref(), Some("Buenos Aires"));
        assert!(city_of("UTC").is_none() && city_of("Etc/GMT+3").is_none() && city_of("").is_none() && city_of("US/Pacific").is_none());
    }

    #[test]
    fn asks_with_a_rounded_place_and_nothing_else() {
        let request = ask(&City { name: "Testville".into(), latitude: -37.814_07, longitude: 144.963_32, ..City::default() });
        assert!(request.url.contains("latitude=-37.81&longitude=144.96&") && !request.url.contains("Testville"));
        assert!(request.token.is_empty() && request.more.is_empty() && request.body.is_none());
        assert_eq!(search(" S\u{e3}o Paulo ").url, "https://geocoding-api.open-meteo.com/v1/search?name=S%C3%A3o%20Paulo&count=10&language=en&format=json");
    }

    #[test]
    fn prefers_the_city_in_the_same_time_zone() {
        let said = br#"{"results":[{"name":"Twin","latitude":28.1,"longitude":-80.6,"timezone":"America/New_York","admin1":"Florida","country":"United States"},
            {"name":"Twin","latitude":-37.8,"longitude":144.9,"timezone":"Australia/Melbourne","country":"Australia"},{"name":"Nowhere","latitude":"x"}]}"#;
        let found = cities(said, "Australia/Melbourne");
        assert_eq!(found.iter().map(|city| city.around.as_str()).collect::<Vec<_>>(), ["Australia", "Florida"]);
        assert_eq!(cities(said, "")[0].around, "Florida");
        assert!(cities(br#"{"generationtime_ms":0.1}"#, "").is_empty() && cities(b"<html>", "").is_empty());
    }

    #[test]
    fn reads_a_day_and_says_what_changes() {
        // The rain of the hour from two to three is told at three.
        let (day, one) = weather(|n| match n { 13 => (3, 90.0, 0.0, 70.0), 15 | 16 => (95, 100.0, 6.0, 40.0), 17 => (61, 100.0, 1.0, 10.0), _ => (1, 10.0, 0.0, 10.0) });
        let at = |hour: f64| day + (hour * f64::from(HOUR)) as u32;
        assert_eq!(one.air(at(14.5)).kind(), Kind::Storm);
        assert_eq!(one.air(at(9.0)).kind(), Kind::Clear);
        assert_eq!(one.degrees(at(9.5)).round(), 20.0);
        let clock = |hour: f64| hand(at(hour));
        assert_eq!(one.short(at(9.0), at(18.0)), format!("Windy at {}", clock(12.0)));
        assert_eq!(one.tells(at(9.0), at(18.0)), format!("Clear, windy at {}, storm at {}", clock(12.0), clock(14.0)));
        assert_eq!(one.tells(at(14.6), at(18.0)), format!("Thunderstorm, rain at {}", clock(16.0)));
        assert_eq!(one.tells(at(16.6), at(20.0)), format!("Rain until {}", clock(17.0)));
        assert_eq!(one.short(at(19.0), at(23.0)), "Clear");
        assert_eq!(one.short(at(21.0), at(23.0)), "Clear night");
        assert_eq!(one.sun(at(12.0)), Some((at(6.0), at(20.0))));
        assert_eq!([spoken("2:00 PM"), spoken("12:30 PM"), spoken("14:00")], ["2 pm", "12:30 pm", "14:00"]);
    }

    #[test]
    fn stays_calm_with_half_an_answer() {
        let city = City::default();
        assert!(read(&city, b"", 0).is_none() && read(&city, br#"{"error":true,"reason":"no"}"#, 0).is_none() && read(&city, br#"{"hourly":{"time":[]}}"#, 0).is_none());
        let short = read(&city, br#"{"hourly":{"time":[1798340000,1798343600,null],"temperature_2m":[-0.4,null,3],"weather_code":[null],"cloud_cover":[]},"daily":{"sunrise":[0],"sunset":[0]}}"#, 0).unwrap();
        assert_eq!((short.hours.len(), short.heat(1_798_340_000).as_str()), (1, "0\u{b0}"));
        assert!(short.suns.is_empty() && short.sun(1_798_340_000).is_none() && !short.is_night(1_798_340_000));
        assert_eq!(short.air(0), short.air(u32::MAX));
        assert_eq!(short.short(5, 10), "Clear");
        assert!(short.knows(1_798_340_000) && !short.knows(1_798_350_000));
    }

    #[test]
    fn snow_is_no_rain_and_fog_is_seen() {
        let (day, snow) = weather(|_| (73, 100.0, 1.5, 10.0));
        assert!(snow.air(day + 10 * HOUR).rain < 0.01 && snow.air(day + 10 * HOUR).kind() == Kind::Snow);
        let (day, fog) = weather(|_| (45, 60.0, 0.0, 0.0));
        assert_eq!(fog.air(day + 10 * HOUR).name(false), "Fog");
        let same = Weather::invented(day, Air { thunder: 1.0, ..Air::default() }, 4.0);
        assert!(same.knows(day + HOUR) && same.short(day + HOUR, day + 9 * HOUR) == "Thunderstorm" && same.heat(day) == "4\u{b0}");
        assert!(falls(0.0) < 0.01 && falls(0.1) > 0.3 && falls(20.0) > 0.99);
    }
}
