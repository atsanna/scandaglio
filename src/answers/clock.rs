// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Time in a city: "che ore sono a Tokyo", "ora a New York", "time in London".
//! Only the data here (time, date, zone); `answers` builds the texts in the language.

use chrono::{Datelike, Timelike, Utc};
use chrono_tz::Tz;

/// Most searched cities, in Italian and English: (names, time zone, Italian
/// name, key of the name in the catalogs: city.<key>).
const CITIES: &[(&[&str], &str, &str, &str)] = &[
    (&["roma", "rome", "milano", "milan", "italia", "italy", "napoli", "torino", "firenze", "venezia"], "Europe/Rome", "Roma", "rome"),
    (&["londra", "london", "regno unito", "uk", "inghilterra"], "Europe/London", "Londra", "london"),
    (&["parigi", "paris", "francia", "france"], "Europe/Paris", "Parigi", "paris"),
    (&["berlino", "berlin", "germania", "germany", "monaco di baviera", "munich"], "Europe/Berlin", "Berlino", "berlin"),
    (&["madrid", "spagna", "spain", "barcellona", "barcelona"], "Europe/Madrid", "Madrid", "madrid"),
    (&["lisbona", "lisbon", "portogallo", "portugal"], "Europe/Lisbon", "Lisbona", "lisbon"),
    (&["atene", "athens", "grecia", "greece"], "Europe/Athens", "Atene", "athens"),
    (&["mosca", "moscow", "russia"], "Europe/Moscow", "Mosca", "moscow"),
    (&["istanbul", "turchia", "turkey"], "Europe/Istanbul", "Istanbul", "istanbul"),
    (&["new york", "nyc", "washington", "boston", "miami"], "America/New_York", "New York", "new_york"),
    (&["chicago"], "America/Chicago", "Chicago", "chicago"),
    (&["denver"], "America/Denver", "Denver", "denver"),
    (&["los angeles", "san francisco", "seattle", "california"], "America/Los_Angeles", "Los Angeles", "los_angeles"),
    (&["città del messico", "mexico city", "messico", "mexico"], "America/Mexico_City", "Città del Messico", "mexico_city"),
    (&["san paolo", "são paulo", "sao paulo", "rio de janeiro", "brasile", "brazil"], "America/Sao_Paulo", "San Paolo", "sao_paulo"),
    (&["buenos aires", "argentina"], "America/Argentina/Buenos_Aires", "Buenos Aires", "buenos_aires"),
    (&["toronto", "montreal", "canada"], "America/Toronto", "Toronto", "toronto"),
    (&["tokyo", "giappone", "japan"], "Asia/Tokyo", "Tokyo", "tokyo"),
    (&["pechino", "beijing", "shanghai", "cina", "china"], "Asia/Shanghai", "Pechino", "beijing"),
    (&["hong kong"], "Asia/Hong_Kong", "Hong Kong", "hong_kong"),
    (&["seul", "seoul", "corea", "korea"], "Asia/Seoul", "Seul", "seoul"),
    (&["singapore"], "Asia/Singapore", "Singapore", "singapore"),
    (&["bangkok", "thailandia", "thailand"], "Asia/Bangkok", "Bangkok", "bangkok"),
    (&["nuova delhi", "new delhi", "delhi", "mumbai", "india"], "Asia/Kolkata", "Nuova Delhi", "new_delhi"),
    (&["dubai", "emirati", "abu dhabi"], "Asia/Dubai", "Dubai", "dubai"),
    (&["tel aviv", "gerusalemme", "jerusalem", "israele", "israel"], "Asia/Jerusalem", "Gerusalemme", "jerusalem"),
    (&["il cairo", "cairo", "egitto", "egypt"], "Africa/Cairo", "Il Cairo", "cairo"),
    (&["johannesburg", "sudafrica", "south africa", "città del capo", "cape town"], "Africa/Johannesburg", "Johannesburg", "johannesburg"),
    (&["nairobi", "kenya"], "Africa/Nairobi", "Nairobi", "nairobi"),
    (&["sydney", "melbourne", "australia"], "Australia/Sydney", "Sydney", "sydney"),
    (&["auckland", "nuova zelanda", "new zealand"], "Pacific/Auckland", "Auckland", "auckland"),
];

const PREFIXES: &[&str] = &[
    "che ore sono a ", "che ora è a ", "che ora e a ", "ora a ", "ora in ", "orario a ", "ora esatta a ",
    "what time is it in ", "time in ", "current time in ", "che ore sono in ", "ore a ",
];

pub struct CityTime {
    /// Italian name of the city.
    pub city: &'static str,
    /// Key of the name in the catalogs (city.<key>).
    pub key: &'static str,
    pub time: String,
    /// Day of the week, from 0 (Monday) to 6.
    pub weekday: usize,
    pub day: u32,
    /// Month, from 0 to 11.
    pub month0: usize,
    pub year: i32,
    pub zone: String,
}

pub fn city_time(q: &str) -> Option<CityTime> {
    let q = q.trim().trim_end_matches('?').to_lowercase();
    let place = PREFIXES.iter().find_map(|p| q.strip_prefix(p))?.trim();
    let (_, tz, city, key) = CITIES.iter().find(|(names, ..)| names.contains(&place))?;
    let tz: Tz = tz.parse().ok()?;
    let now = Utc::now().with_timezone(&tz);
    Some(CityTime {
        city,
        key,
        time: format!("{:02}:{:02}", now.hour(), now.minute()),
        weekday: now.weekday().num_days_from_monday() as usize,
        day: now.day(),
        month0: now.month0() as usize,
        year: now.year(),
        zone: now.format("%Z (UTC%:z)").to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cities() {
        assert_eq!(city_time("che ore sono a Tokyo?").unwrap().city, "Tokyo");
        assert_eq!(city_time("time in London").unwrap().key, "london");
        assert!(city_time("ora a Pippo").is_none());
        assert!(city_time("tokyo").is_none());
    }
}
