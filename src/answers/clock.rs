//! Ora in una città: "che ore sono a Tokyo", "ora a New York", "time in London".

use chrono::{Datelike, Timelike, Utc};
use chrono_tz::Tz;

/// Città più cercate, in italiano e in inglese, col loro fuso orario.
const CITIES: &[(&[&str], &str, &str)] = &[
    (&["roma", "rome", "milano", "milan", "italia", "italy", "napoli", "torino", "firenze", "venezia"], "Europe/Rome", "Roma"),
    (&["londra", "london", "regno unito", "uk", "inghilterra"], "Europe/London", "Londra"),
    (&["parigi", "paris", "francia", "france"], "Europe/Paris", "Parigi"),
    (&["berlino", "berlin", "germania", "germany", "monaco di baviera", "munich"], "Europe/Berlin", "Berlino"),
    (&["madrid", "spagna", "spain", "barcellona", "barcelona"], "Europe/Madrid", "Madrid"),
    (&["lisbona", "lisbon", "portogallo", "portugal"], "Europe/Lisbon", "Lisbona"),
    (&["atene", "athens", "grecia", "greece"], "Europe/Athens", "Atene"),
    (&["mosca", "moscow", "russia"], "Europe/Moscow", "Mosca"),
    (&["istanbul", "turchia", "turkey"], "Europe/Istanbul", "Istanbul"),
    (&["new york", "nyc", "washington", "boston", "miami"], "America/New_York", "New York"),
    (&["chicago"], "America/Chicago", "Chicago"),
    (&["denver"], "America/Denver", "Denver"),
    (&["los angeles", "san francisco", "seattle", "california"], "America/Los_Angeles", "Los Angeles"),
    (&["città del messico", "mexico city", "messico", "mexico"], "America/Mexico_City", "Città del Messico"),
    (&["san paolo", "são paulo", "sao paulo", "rio de janeiro", "brasile", "brazil"], "America/Sao_Paulo", "San Paolo"),
    (&["buenos aires", "argentina"], "America/Argentina/Buenos_Aires", "Buenos Aires"),
    (&["toronto", "montreal", "canada"], "America/Toronto", "Toronto"),
    (&["tokyo", "giappone", "japan"], "Asia/Tokyo", "Tokyo"),
    (&["pechino", "beijing", "shanghai", "cina", "china"], "Asia/Shanghai", "Pechino"),
    (&["hong kong"], "Asia/Hong_Kong", "Hong Kong"),
    (&["seul", "seoul", "corea", "korea"], "Asia/Seoul", "Seul"),
    (&["singapore"], "Asia/Singapore", "Singapore"),
    (&["bangkok", "thailandia", "thailand"], "Asia/Bangkok", "Bangkok"),
    (&["nuova delhi", "new delhi", "delhi", "mumbai", "india"], "Asia/Kolkata", "Nuova Delhi"),
    (&["dubai", "emirati", "abu dhabi"], "Asia/Dubai", "Dubai"),
    (&["tel aviv", "gerusalemme", "jerusalem", "israele", "israel"], "Asia/Jerusalem", "Gerusalemme"),
    (&["il cairo", "cairo", "egitto", "egypt"], "Africa/Cairo", "Il Cairo"),
    (&["johannesburg", "sudafrica", "south africa", "città del capo", "cape town"], "Africa/Johannesburg", "Johannesburg"),
    (&["nairobi", "kenya"], "Africa/Nairobi", "Nairobi"),
    (&["sydney", "melbourne", "australia"], "Australia/Sydney", "Sydney"),
    (&["auckland", "nuova zelanda", "new zealand"], "Pacific/Auckland", "Auckland"),
];

const PREFIXES: &[&str] = &[
    "che ore sono a ", "che ora è a ", "che ora e a ", "ora a ", "ora in ", "orario a ", "ora esatta a ",
    "what time is it in ", "time in ", "current time in ", "che ore sono in ", "ore a ",
];

const WEEKDAYS: [&str; 7] = ["lunedì", "martedì", "mercoledì", "giovedì", "venerdì", "sabato", "domenica"];
const MONTHS: [&str; 12] = [
    "gennaio", "febbraio", "marzo", "aprile", "maggio", "giugno", "luglio", "agosto", "settembre", "ottobre", "novembre", "dicembre",
];

pub struct CityTime {
    pub city: &'static str,
    pub time: String,
    pub date: String,
    pub zone: String,
}

pub fn city_time(q: &str) -> Option<CityTime> {
    let q = q.trim().trim_end_matches('?').to_lowercase();
    let place = PREFIXES.iter().find_map(|p| q.strip_prefix(p))?.trim();
    let (_, tz, city) = CITIES.iter().find(|(names, ..)| names.contains(&place))?;
    let tz: Tz = tz.parse().ok()?;
    let now = Utc::now().with_timezone(&tz);
    Some(CityTime {
        city,
        time: format!("{:02}:{:02}", now.hour(), now.minute()),
        date: format!(
            "{} {} {} {}",
            WEEKDAYS[now.weekday().num_days_from_monday() as usize],
            now.day(),
            MONTHS[now.month0() as usize],
            now.year()
        ),
        zone: now.format("%Z (UTC%:z)").to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn citta() {
        assert_eq!(city_time("che ore sono a Tokyo?").unwrap().city, "Tokyo");
        assert_eq!(city_time("time in London").unwrap().city, "Londra");
        assert!(city_time("ora a Pippo").is_none());
        assert!(city_time("tokyo").is_none());
    }
}
