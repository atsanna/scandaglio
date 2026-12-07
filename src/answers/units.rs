// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Conversioni di unità: "10 km in miglia", "100 °F in °C", "3 ore in minuti",
//! "5 GB in MB". Nomi in italiano e in inglese, singolari e plurali.

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Length,
    Mass,
    Temperature,
    Volume,
    Time,
    Area,
    Speed,
    Data,
}

/// (nomi, tipo, fattore verso l'unità base, simbolo da mostrare)
const UNITS: &[(&[&str], Kind, f64, &str)] = &[
    (&["mm", "millimetro", "millimetri", "millimeter", "millimeters"], Kind::Length, 0.001, "mm"),
    (&["cm", "centimetro", "centimetri", "centimeter", "centimeters"], Kind::Length, 0.01, "cm"),
    (&["m", "metro", "metri", "meter", "meters", "metre", "metres"], Kind::Length, 1.0, "m"),
    (&["km", "chilometro", "chilometri", "kilometro", "kilometri", "kilometer", "kilometers"], Kind::Length, 1000.0, "km"),
    (&["in", "pollice", "pollici", "inch", "inches"], Kind::Length, 0.0254, "pollici"),
    (&["ft", "piede", "piedi", "foot", "feet"], Kind::Length, 0.3048, "piedi"),
    (&["yd", "iarda", "iarde", "yard", "yards"], Kind::Length, 0.9144, "iarde"),
    (&["mi", "miglio", "miglia", "mile", "miles"], Kind::Length, 1609.344, "miglia"),
    (&["nmi", "miglio nautico", "miglia nautiche", "nautical mile", "nautical miles"], Kind::Length, 1852.0, "miglia nautiche"),
    (&["mg", "milligrammo", "milligrammi", "milligram", "milligrams"], Kind::Mass, 0.001, "mg"),
    (&["g", "grammo", "grammi", "gram", "grams"], Kind::Mass, 1.0, "g"),
    (&["kg", "chilo", "chili", "chilogrammo", "chilogrammi", "kilogram", "kilograms", "kilo", "kilos"], Kind::Mass, 1000.0, "kg"),
    (&["t", "tonnellata", "tonnellate", "tonne", "tonnes"], Kind::Mass, 1_000_000.0, "t"),
    (&["oz", "oncia", "once", "ounce", "ounces"], Kind::Mass, 28.349523125, "once"),
    (&["lb", "lbs", "libbra", "libbre", "pound", "pounds"], Kind::Mass, 453.59237, "libbre"),
    (&["°c", "c", "celsius", "gradi celsius", "gradi"], Kind::Temperature, 0.0, "°C"),
    (&["°f", "f", "fahrenheit", "gradi fahrenheit"], Kind::Temperature, 1.0, "°F"),
    (&["k", "kelvin"], Kind::Temperature, 2.0, "K"),
    (&["ml", "millilitro", "millilitri", "milliliter", "milliliters"], Kind::Volume, 0.001, "ml"),
    (&["cl", "centilitro", "centilitri"], Kind::Volume, 0.01, "cl"),
    (&["l", "litro", "litri", "liter", "liters", "litre", "litres"], Kind::Volume, 1.0, "l"),
    (&["m3", "metro cubo", "metri cubi"], Kind::Volume, 1000.0, "m³"),
    (&["gal", "gallone", "galloni", "gallon", "gallons"], Kind::Volume, 3.785411784, "galloni USA"),
    (&["cup", "cups", "tazza", "tazze"], Kind::Volume, 0.2365882365, "tazze"),
    (&["ms", "millisecondo", "millisecondi", "millisecond", "milliseconds"], Kind::Time, 0.001, "ms"),
    (&["s", "sec", "secondo", "secondi", "second", "seconds"], Kind::Time, 1.0, "s"),
    (&["min", "minuto", "minuti", "minute", "minutes"], Kind::Time, 60.0, "minuti"),
    (&["h", "ora", "ore", "hour", "hours"], Kind::Time, 3600.0, "ore"),
    (&["giorno", "giorni", "day", "days", "d"], Kind::Time, 86_400.0, "giorni"),
    (&["settimana", "settimane", "week", "weeks"], Kind::Time, 604_800.0, "settimane"),
    (&["anno", "anni", "year", "years"], Kind::Time, 31_557_600.0, "anni"),
    (&["m2", "mq", "metro quadro", "metri quadri", "metri quadrati"], Kind::Area, 1.0, "m²"),
    (&["km2", "kmq", "chilometro quadrato", "chilometri quadrati"], Kind::Area, 1_000_000.0, "km²"),
    (&["ha", "ettaro", "ettari", "hectare", "hectares"], Kind::Area, 10_000.0, "ettari"),
    (&["acro", "acri", "acre", "acres"], Kind::Area, 4046.8564224, "acri"),
    (&["m/s", "metri al secondo"], Kind::Speed, 1.0, "m/s"),
    (&["km/h", "kmh", "chilometri orari", "chilometri all'ora"], Kind::Speed, 1.0 / 3.6, "km/h"),
    (&["mph", "miglia orarie"], Kind::Speed, 0.44704, "mph"),
    (&["nodo", "nodi", "knot", "knots", "kn"], Kind::Speed, 1852.0 / 3600.0, "nodi"),
    (&["b", "byte", "bytes"], Kind::Data, 1.0, "byte"),
    (&["kb", "kilobyte", "kilobytes"], Kind::Data, 1e3, "kB"),
    (&["mb", "megabyte", "megabytes"], Kind::Data, 1e6, "MB"),
    (&["gb", "gigabyte", "gigabytes"], Kind::Data, 1e9, "GB"),
    (&["tb", "terabyte", "terabytes"], Kind::Data, 1e12, "TB"),
    (&["kib", "kibibyte"], Kind::Data, 1024.0, "KiB"),
    (&["mib", "mebibyte"], Kind::Data, 1_048_576.0, "MiB"),
    (&["gib", "gibibyte"], Kind::Data, 1_073_741_824.0, "GiB"),
];

fn find(name: &str) -> Option<(Kind, f64, &'static str)> {
    let n = name.trim().trim_end_matches('.').to_lowercase();
    UNITS.iter().find(|(names, ..)| names.contains(&n.as_str())).map(|(_, k, f, s)| (*k, *f, *s))
}

fn to_celsius(v: f64, code: f64) -> f64 {
    match code as i32 {
        1 => (v - 32.0) * 5.0 / 9.0,
        2 => v - 273.15,
        _ => v,
    }
}

fn from_celsius(c: f64, code: f64) -> f64 {
    match code as i32 {
        1 => c * 9.0 / 5.0 + 32.0,
        2 => c + 273.15,
        _ => c,
    }
}

pub struct Conversion {
    pub value: f64,
    pub from: &'static str,
    pub result: f64,
    pub to: &'static str,
}

/// "10 km in miglia" → 6,21 miglia.
pub fn convert(q: &str) -> Option<Conversion> {
    let q = q.trim().trim_end_matches('?').to_lowercase();
    let (left, right) = [" in ", " a ", " to ", " = ", " -> ", " → "].iter().find_map(|sep| q.rsplit_once(sep))?;
    let left = left.trim().trim_start_matches("converti ").trim_start_matches("convert ");
    let split = left.find(|c: char| !(c.is_ascii_digit() || c == '.' || c == ',' || c == '-'))?;
    let (num, unit) = left.split_at(split);
    let num = num.trim();
    let value: f64 = if num.contains('.') { num.replace(',', "") } else { num.replace(',', ".") }.parse().ok()?;
    let (k1, f1, s1) = find(unit)?;
    let (k2, f2, s2) = find(right)?;
    if k1 != k2 || s1 == s2 {
        return None;
    }
    let result = if k1 == Kind::Temperature { from_celsius(to_celsius(value, f1), f2) } else { value * f1 / f2 };
    Some(Conversion { value, from: s1, result, to: s2 })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(q: &str) -> Option<f64> {
        convert(q).map(|c| (c.result * 1000.0).round() / 1000.0)
    }

    #[test]
    fn conversioni() {
        assert_eq!(c("10 km in miglia"), Some(6.214));
        assert_eq!(c("100 °F in °C"), Some(37.778));
        assert_eq!(c("0 celsius in kelvin"), Some(273.15));
        assert_eq!(c("3 ore in minuti"), Some(180.0));
        assert_eq!(c("2,5 kg in libbre"), Some(5.512));
        assert_eq!(c("5 GB in MB"), Some(5000.0));
        assert_eq!(c("100 km/h in mph"), Some(62.137));
        assert_eq!(c("10 km in kg"), None);
        assert_eq!(c("roma in milano"), None);
    }
}
