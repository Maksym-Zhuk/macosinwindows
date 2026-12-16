//! Conversions such as "10 km in mi" or "5 кг у фунтах". Pure logic.

use super::calc;
use crate::strings;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Length,
    Mass,
    Volume,
    Data,
    Temperature,
}

struct Unit {
    kind: Kind,
    symbol: &'static str,
    names: &'static [&'static str],
    /// In the base unit of its kind; unused for temperatures.
    factor: f64,
}

const fn unit(
    kind: Kind,
    symbol: &'static str,
    factor: f64,
    names: &'static [&'static str],
) -> Unit {
    Unit {
        kind,
        symbol,
        names,
        factor,
    }
}

const UNITS: &[Unit] = &[
    unit(Kind::Length, "мм", 0.001, &["mm", "мм", "міліметрів"]),
    unit(Kind::Length, "см", 0.01, &["cm", "см", "сантиметрів"]),
    unit(
        Kind::Length,
        "м",
        1.0,
        &[
            "m",
            "м",
            "meter",
            "meters",
            "метр",
            "метри",
            "метрів",
            "метрах",
        ],
    ),
    unit(
        Kind::Length,
        "км",
        1000.0,
        &["km", "км", "кілометрів", "кілометрах", "кілометри"],
    ),
    unit(
        Kind::Length,
        "дюйм.",
        0.0254,
        &["in", "inch", "inches", "дюйм", "дюйми", "дюймів", "дюймах"],
    ),
    unit(
        Kind::Length,
        "фут.",
        0.3048,
        &["ft", "foot", "feet", "фут", "фути", "футів", "футах"],
    ),
    unit(
        Kind::Length,
        "ярд.",
        0.9144,
        &["yd", "yard", "yards", "ярд", "ярди", "ярдів", "ярдах"],
    ),
    unit(
        Kind::Length,
        "миль",
        1609.344,
        &["mi", "mile", "miles", "миля", "милі", "миль", "милях"],
    ),
    unit(Kind::Mass, "мг", 0.001, &["mg", "мг"]),
    unit(
        Kind::Mass,
        "г",
        1.0,
        &[
            "g",
            "г",
            "gram",
            "grams",
            "грам",
            "грами",
            "грамів",
            "грамах",
        ],
    ),
    unit(
        Kind::Mass,
        "кг",
        1000.0,
        &["kg", "кг", "кілограмів", "кілограмах", "кілограми"],
    ),
    unit(
        Kind::Mass,
        "т",
        1_000_000.0,
        &["t", "т", "тонн", "тонна", "тонни", "тоннах"],
    ),
    unit(
        Kind::Mass,
        "унц.",
        28.349523125,
        &["oz", "унція", "унції", "унцій", "унціях"],
    ),
    unit(
        Kind::Mass,
        "фунт.",
        453.59237,
        &[
            "lb",
            "lbs",
            "pound",
            "pounds",
            "фунт",
            "фунти",
            "фунтів",
            "фунтах",
        ],
    ),
    unit(Kind::Volume, "мл", 0.001, &["ml", "мл"]),
    unit(
        Kind::Volume,
        "л",
        1.0,
        &[
            "l",
            "л",
            "liter",
            "liters",
            "літр",
            "літри",
            "літрів",
            "літрах",
        ],
    ),
    unit(
        Kind::Volume,
        "гал.",
        3.785411784,
        &[
            "gal",
            "gallon",
            "gallons",
            "галон",
            "галони",
            "галонів",
            "галонах",
        ],
    ),
    unit(
        Kind::Volume,
        "скл.",
        0.2365882365,
        &["cup", "cups", "склянка", "склянки", "склянок"],
    ),
    unit(
        Kind::Data,
        "Б",
        1.0,
        &["b", "byte", "bytes", "б", "байт", "байти", "байтів"],
    ),
    unit(Kind::Data, "КБ", 1024.0, &["kb", "кб"]),
    unit(Kind::Data, "МБ", 1_048_576.0, &["mb", "мб"]),
    unit(Kind::Data, "ГБ", 1_073_741_824.0, &["gb", "гб"]),
    unit(Kind::Data, "ТБ", 1_099_511_627_776.0, &["tb", "тб"]),
    unit(
        Kind::Temperature,
        "°C",
        1.0,
        &["c", "°c", "celsius", "цельсія", "цельсій"],
    ),
    unit(
        Kind::Temperature,
        "°F",
        1.0,
        &["f", "°f", "fahrenheit", "фаренгейта", "фаренгейт"],
    ),
    unit(
        Kind::Temperature,
        "K",
        1.0,
        &["k", "kelvin", "кельвінів", "кельвін"],
    ),
];

const SEPARATORS: &[&str] = &["in", "to", "у", "в", "="];

fn find(name: &str) -> Option<&'static Unit> {
    UNITS.iter().find(|unit| unit.names.contains(&name))
}

/// The short name of a unit as written in English.
fn in_english(symbol: &'static str) -> &'static str {
    match symbol {
        "мм" => "mm",
        "см" => "cm",
        "м" => "m",
        "км" => "km",
        "дюйм." => "in",
        "фут." => "ft",
        "ярд." => "yd",
        "миль" => "mi",
        "мг" => "mg",
        "г" => "g",
        "кг" => "kg",
        "т" => "t",
        "унц." => "oz",
        "фунт." => "lb",
        "мл" => "ml",
        "л" => "L",
        "гал." => "gal",
        "скл." => "cups",
        "Б" => "B",
        "КБ" => "KB",
        "МБ" => "MB",
        "ГБ" => "GB",
        "ТБ" => "TB",
        other => other,
    }
}

fn to_celsius(value: f64, symbol: &str) -> f64 {
    match symbol {
        "°F" => (value - 32.0) * 5.0 / 9.0,
        "K" => value - 273.15,
        _ => value,
    }
}

fn from_celsius(value: f64, symbol: &str) -> f64 {
    match symbol {
        "°F" => value * 9.0 / 5.0 + 32.0,
        "K" => value + 273.15,
        _ => value,
    }
}

/// The answer to a conversion, such as "6.2137 миль".
pub fn convert(text: &str) -> Option<(String, &'static str)> {
    let text = text.trim().to_lowercase();
    // The number may be written against its unit: "10km".
    let split = text.find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | ',' | '-' | ' ')))?;
    let (number, rest) = text.split_at(split);
    let value: f64 = number.trim().replace(',', ".").parse().ok()?;
    let words: Vec<&str> = rest.split_whitespace().collect();
    let [from, separator, to] = words[..] else {
        return None;
    };
    if !SEPARATORS.contains(&separator) {
        return None;
    }
    let (from, to) = (find(from)?, find(to)?);
    if from.kind != to.kind {
        return None;
    }
    let result = if from.kind == Kind::Temperature {
        from_celsius(to_celsius(value, from.symbol), to.symbol)
    } else {
        value * from.factor / to.factor
    };
    let symbol = if strings::english() {
        in_english(to.symbol)
    } else {
        to.symbol
    };
    result
        .is_finite()
        .then(|| (calc::format(result, 4), symbol))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(text: &str) -> Option<String> {
        convert(text).map(|(value, symbol)| format!("{value} {symbol}"))
    }

    #[test]
    fn converts_in_both_languages() {
        assert_eq!(answer("10 km in mi").as_deref(), Some("6.2137 миль"));
        assert_eq!(answer("5 кг у фунтах").as_deref(), Some("11.0231 фунт."));
        assert_eq!(answer("10km to m").as_deref(), Some("10000 м"));
        assert_eq!(answer("1,5 гб в мб").as_deref(), Some("1536 МБ"));
    }

    #[test]
    fn every_unit_has_an_english_name() {
        for unit in UNITS {
            let english = in_english(unit.symbol);
            assert!(english.is_ascii() || english.starts_with('°'), "{english}");
        }
    }

    #[test]
    fn temperatures_are_not_just_scaled() {
        assert_eq!(answer("100 c to f").as_deref(), Some("212 °F"));
        assert_eq!(answer("32 f to c").as_deref(), Some("0 °C"));
        assert_eq!(answer("-40 f in c").as_deref(), Some("-40 °C"));
        assert_eq!(answer("0 c to k").as_deref(), Some("273.15 K"));
    }

    #[test]
    fn other_text_is_not_a_conversion() {
        for text in [
            "",
            "10 km",
            "10 km in kg",
            "km in mi",
            "5 apples to m",
            "paint",
        ] {
            assert_eq!(convert(text), None, "{text}");
        }
    }
}
