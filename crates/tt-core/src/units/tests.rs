use super::*;

const EN: Separators = Separators {
    decimal: '.',
    group: Some(','),
};
const VI: Separators = Separators {
    decimal: ',',
    group: Some('.'),
};
const FR: Separators = Separators {
    decimal: ',',
    group: Some('\u{202f}'),
};

fn unit(id: &str) -> &'static Unit {
    Unit::by_id(id).expect("unit")
}

fn read(query: &str) -> Reading {
    read_query(query, EN).unwrap_or_else(|error| panic!("{query}: {error}"))
}

fn shown_by(query: &str, separators: Separators) -> String {
    let reading = read_query(query, separators).unwrap_or_else(|error| panic!("{query}: {error}"));
    let answer = reading.answer().expect("has a target");
    answer.expect("converts").shown(separators)
}

fn shown(query: &str) -> String {
    shown_by(query, EN)
}

fn error(query: &str) -> String {
    match read_query(query, EN) {
        Err(error) => error.to_string(),
        Ok(reading) => match reading.answer() {
            Some(Err(error)) => error.to_string(),
            _ => panic!("{query} was accepted"),
        },
    }
}

fn buttons(reading: &Reading) -> Vec<&'static str> {
    reading.alternatives().iter().map(|a| a.label).collect()
}

#[test]
fn spec_test_values() {
    for (query, expected) in [
        ("5 ft 3 in to cm", "160.02"),
        ("5'3\" to cm", "160.02"),
        ("10km to mi", "≈ 6.213711922"),
        ("1,5 km to mi", "≈ 0.9320567884"),
        ("100 f to c", "≈ 37.77777778"),
        ("-40 c to f", "-40"),
        ("0 K to F", "-459.67"),
        ("8 l/100km to mpg", "≈ 29.40182292"),
        ("30 mpg to l/100km", "≈ 7.840486111"),
        ("10 MB to MiB", "≈ 9.536743164"),
        ("10 Mb to MB", "1.25"),
        ("100 mbps to MB/s", "12.5"),
        ("1 gal to l", "3.785411784"),
        ("1 uk gal to l", "4.54609"),
        ("1 ton to kg", "907.18474"),
        ("2 oz to ml", "≈ 59.14705912"),
        ("14.7 psi to kpa", "≈ 101.3529322"),
        ("1 hp to w", "≈ 745.6998716"),
        ("1 ev to j", "1.602176634e-19"),
    ] {
        assert_eq!(shown(query), expected, "{query}");
    }
    assert_eq!(shown_by("1,5 km to m", VI), "1.500");
    assert_eq!(shown_by("1.500 m to km", VI), "1,5");
}

#[test]
fn every_factor_matches_an_independent_number() {
    // One unit in the base unit, written out from NIST SP 811.
    let expected: &[(&str, f64)] = &[
        ("nm", 0.000000001),
        ("um", 0.000001),
        ("mm", 0.001),
        ("cm", 0.01),
        ("m", 1.0),
        ("km", 1000.0),
        ("in", 0.0254),
        ("ft", 0.3048),
        ("yd", 0.9144),
        ("mi", 1609.344),
        ("nmi", 1852.0),
        ("mg", 0.000001),
        ("g", 0.001),
        ("kg", 1.0),
        ("t", 1000.0),
        ("ct", 0.0002),
        ("oz", 0.028349523125),
        ("lb", 0.45359237),
        ("st", 6.35029318),
        ("short_ton", 907.18474),
        ("long_ton", 1016.0469088),
        ("ml", 0.001),
        ("l", 1.0),
        ("cm3", 0.001),
        ("m3", 1000.0),
        ("in3", 0.016387064),
        ("ft3", 28.316846592),
        ("yd3", 764.554857984),
        ("tsp", 0.00492892159375),
        ("tbsp", 0.01478676478125),
        ("floz", 0.0295735295625),
        ("cup", 0.2365882365),
        ("pt", 0.473176473),
        ("qt", 0.946352946),
        ("gal", 3.785411784),
        ("uk_tsp", 0.0059193880208333),
        ("uk_tbsp", 0.0177581640625),
        ("uk_floz", 0.0284130625),
        ("uk_pt", 0.56826125),
        ("uk_qt", 1.1365225),
        ("uk_gal", 4.54609),
        ("mm2", 0.000001),
        ("cm2", 0.0001),
        ("m2", 1.0),
        ("ha", 10000.0),
        ("km2", 1000000.0),
        ("in2", 0.00064516),
        ("ft2", 0.09290304),
        ("yd2", 0.83612736),
        ("acre", 4046.8564224),
        ("mi2", 2589988.110336),
        ("m_s", 1.0),
        ("km_h", 0.2777777777777778),
        ("mph", 0.44704),
        ("ft_s", 0.3048),
        ("kn", 0.5144444444444445),
        ("mach", 340.294),
        ("ns", 0.000000001),
        ("us", 0.000001),
        ("ms", 0.001),
        ("s", 1.0),
        ("min", 60.0),
        ("h", 3600.0),
        ("d", 86400.0),
        ("wk", 604800.0),
        ("yr", 31557600.0),
        ("bit", 0.125),
        ("B", 1.0),
        ("kbit", 125.0),
        ("kB", 1000.0),
        ("Kibit", 128.0),
        ("KiB", 1024.0),
        ("Mbit", 125000.0),
        ("MB", 1000000.0),
        ("Mibit", 131072.0),
        ("MiB", 1048576.0),
        ("Gbit", 125000000.0),
        ("GB", 1000000000.0),
        ("Gibit", 134217728.0),
        ("GiB", 1073741824.0),
        ("Tbit", 125000000000.0),
        ("TB", 1000000000000.0),
        ("Tibit", 137438953472.0),
        ("TiB", 1099511627776.0),
        ("Pbit", 125000000000000.0),
        ("PB", 1000000000000000.0),
        ("Pibit", 140737488355328.0),
        ("PiB", 1125899906842624.0),
        ("bit/s", 1.0),
        ("kbit/s", 1000.0),
        ("Mbit/s", 1000000.0),
        ("Gbit/s", 1000000000.0),
        ("Tbit/s", 1000000000000.0),
        ("B/s", 8.0),
        ("kB/s", 8000.0),
        ("MB/s", 8000000.0),
        ("GB/s", 8000000000.0),
        ("KiB/s", 8192.0),
        ("MiB/s", 8388608.0),
        ("GiB/s", 8589934592.0),
        ("km_l", 1.0),
        ("mpg_us", 0.42514370743027),
        ("mpg_uk", 0.35400618993464),
        ("j", 1.0),
        ("kj", 1000.0),
        ("cal", 4.184),
        ("kcal", 4184.0),
        ("wh", 3600.0),
        ("kwh", 3600000.0),
        ("btu", 1055.05585262),
        ("ftlb", 1.3558179483314),
        ("ev", 1.602176634e-19),
        ("w", 1.0),
        ("kw", 1000.0),
        ("hp", 745.69987158227),
        ("ps", 735.49875),
        ("btu_min", 17.584264210333),
        ("pa", 1.0),
        ("kpa", 1000.0),
        ("bar", 100000.0),
        ("psi", 6894.7572931684),
        ("atm", 101325.0),
        ("mmhg", 133.322387415),
        ("deg", 0.017453292519943),
        ("rad", 1.0),
        ("gon", 0.015707963267949),
    ];
    for &(id, factor) in expected {
        let found = unit(id).factor();
        assert!((found - factor).abs() <= 1e-12 * factor, "{id}: {found}");
    }
    // The rest are not linear: three temperatures and L/100 km.
    assert_eq!(expected.len() + 4, Unit::all().len());
}

#[test]
fn temperature_and_fuel_formulas() {
    for (value, from, to, expected) in [
        (100.0, "c", "f", 212.0),
        (100.0, "c", "k", 373.15),
        (32.0, "f", "k", 273.15),
        (0.0, "k", "c", -273.15),
        (5.0, "l_100km", "km_l", 20.0),
        (20.0, "km_l", "l_100km", 5.0),
    ] {
        let answer = convert(value, unit(from), unit(to)).expect("converts");
        assert_eq!(answer.value, expected, "{from} to {to}");
        assert_eq!(answer.note(), None);
    }
    let cold = convert(-500.0, unit("f"), unit("c")).expect("converts");
    assert_eq!(cold.note(), Some("Below absolute zero."));
    assert_eq!(error("0 mpg to l/100km"), "Fuel use must be above zero.");
    assert_eq!(error("-5 l/100km to mpg"), "Fuel use must be above zero.");
    assert_eq!(error("0 l/100km to km/l"), "Fuel use must be above zero.");
}

#[test]
fn every_unit_is_found_by_id_symbol_and_name() {
    for found in Unit::all() {
        assert_eq!(Unit::by_id(found.id), Some(found));
        for word in [found.symbol, found.name, found.plural] {
            let reading = read(&format!("2 {word}"));
            let candidates: Vec<&str> = std::iter::once(reading.source().1.id)
                .chain(reading.alternatives().iter().map(|a| a.unit.id))
                .collect();
            // Names with a parenthesis are for display only.
            if !word.contains('(') {
                assert!(candidates.contains(&found.id), "{word}: {candidates:?}");
            }
        }
    }
}

#[test]
fn every_ambiguity_row() {
    for (query, id, read_as, others) in [
        ("5 m", "m", "5 metres", &[][..]),
        ("1 min", "min", "1 minute", &[]),
        ("2 oz", "oz", "2 ounces", &["fl oz", "UK fl oz"]),
        ("2 ton", "short_ton", "2 short tons", &["tonne", "long ton"]),
        (
            "2 tons",
            "short_ton",
            "2 short tons",
            &["tonne", "long ton"],
        ),
        ("2 t", "t", "2 t", &[]),
        ("2 tonne", "t", "2 t", &[]),
        ("2 gal", "gal", "2 US gallons", &["UK gal"]),
        ("2 pt", "pt", "2 US pints", &["UK pt"]),
        ("2 qt", "qt", "2 US quarts", &["UK qt"]),
        ("2 tsp", "tsp", "2 US teaspoons", &["UK tsp"]),
        ("2 tbsp", "tbsp", "2 US tablespoons", &["UK tbsp"]),
        ("2 floz", "floz", "2 US fluid ounces", &["UK fl oz"]),
        ("2 fl oz", "floz", "2 US fluid ounces", &["UK fl oz"]),
        ("2 imp gal", "uk_gal", "2 UK gal", &[]),
        ("2 us pt", "pt", "2 pt", &[]),
        ("2 cup", "cup", "2 US cups", &[]),
        ("2 mpg", "mpg_us", "2 miles per US gallon", &["UK mpg"]),
        ("2 c", "c", "2 degrees Celsius", &[]),
        ("2 °F", "f", "2 degrees Fahrenheit", &[]),
        ("2 K", "k", "2 kelvin", &[]),
        ("2 cal", "cal", "2 thermochemical calories", &["kcal"]),
        ("2 kcal", "kcal", "2 thermochemical kilocalories", &[]),
        ("2 hp", "hp", "2 mechanical horsepower", &["PS"]),
        ("2 PS", "ps", "2 metric horsepower", &[]),
        ("2 nm", "nm", "2 nanometres", &[]),
        ("2 nmi", "nmi", "2 nautical miles", &[]),
        ("2 MB", "MB", "2 megabytes", &[]),
        ("2 mB", "MB", "2 megabytes", &[]),
        ("2 Mb", "Mbit", "2 megabits", &["MB"]),
        ("2 mb", "Mbit", "2 megabits", &["MB"]),
        ("2 b", "bit", "2 bits", &["B"]),
        ("2 MByte", "MB", "2 MB", &[]),
        ("2 MBIT", "Mbit", "2 Mbit", &[]),
        ("2 kB", "kB", "2 kilobytes", &[]),
        ("2 KB", "kB", "2 kilobytes", &[]),
        ("2 KiB", "KiB", "2 kibibytes", &[]),
        ("2 MB/s", "MB/s", "2 megabytes per second", &[]),
        ("2 MBps", "MB/s", "2 megabytes per second", &[]),
        ("2 Mbit/s", "Mbit/s", "2 Mbit/s", &[]),
        ("2 Mbps", "Mbit/s", "2 megabits per second", &["MB/s"]),
    ] {
        let reading = read(query);
        assert_eq!(reading.source().1.id, id, "{query}");
        assert_eq!(reading.read_as(EN), read_as, "{query}");
        assert_eq!(buttons(&reading), others, "{query}");
    }
}

#[test]
fn the_other_side_decides_ounces_and_buttons_apply() {
    let mut reading = read("2 oz to ml");
    assert_eq!(reading.read_as(EN), "2 US fluid ounces to mL");
    assert_eq!(buttons(&reading), ["UK fl oz"]);
    let uk = reading.alternatives()[0];
    reading.choose(uk);
    assert_eq!(reading.source().1.id, "uk_floz");
    assert_eq!(buttons(&reading), ["fl oz"]);

    assert_eq!(read("2 oz to kg").source().1.id, "oz");
    assert!(buttons(&read("2 oz to kg")).is_empty());
    assert_eq!(read("1 l to oz").target(), Some(unit("floz")));
    assert_eq!(read("1 cup 2 oz").source().1.id, "floz");
    assert_eq!(read("1 kg to ton").target(), Some(unit("short_ton")));
}

#[test]
fn grammar() {
    assert_eq!(read("5 ft 3 in to cm").read_as(EN), "5 ft + 3 in to cm");
    assert_eq!(read("5ft3in").source(), (63.0, unit("in")));
    assert_eq!(shown("10 ft in"), "120");
    assert_eq!(shown("5 in in cm"), "12.7");
    assert_eq!(shown("10 ft in in"), "120");
    for query in [
        "10km=m",
        "10 km = m",
        "10 km as m",
        "10 KM TO M",
        "  10   km   in   m ",
    ] {
        assert_eq!(shown(query), "10,000", "{query}");
    }
    assert_eq!(shown("12 st 4 lb to lb"), "172");
    assert_eq!(shown("2 h 30 min to min"), "150");
    assert_eq!(shown("-5 ft 3 in to in"), "-63");
    assert_eq!(read("-5 ft 3 in").read_as(EN), "-5 ft + 3 in");
    assert_eq!(read("5 km").answer(), None);
    for query in ["1 m^2 to cm2", "1 m² to cm^2", "1 m2 to sq cm"] {
        assert_eq!(shown(query), "10,000", "{query}");
    }
    assert_eq!(shown("1 cm3 to mL"), "1");
    for query in [
        "1 nautical mile",
        "1 metric ton",
        "1 long ton",
        "1 metric hp",
        "8 l/100 km",
    ] {
        read(query);
    }
    assert_eq!(read("5 µm").source().1.id, "um");
    assert_eq!(read("5 μs").source().1.id, "us");
    assert_eq!(read("5 °").source().1.id, "deg");
}

#[test]
fn errors_have_the_spec_messages() {
    assert_eq!(error("hello"), "Couldn't read “hello”.");
    assert_eq!(error("42"), "Add a unit, for example km or °C.");
    assert_eq!(error("5 blorps"), "Unknown unit “blorps”.");
    assert_eq!(error("5 km to blorps"), "Unknown unit “blorps”.");
    assert_eq!(error("5 km to kg"), "Can't convert length to mass.");
    assert_eq!(
        error("5 MB to MB/s"),
        "Can't convert data size to data rate."
    );
    assert_eq!(error("5 km 3 kg"), "Add units of the same kind.");
    assert_eq!(error("1e999 m"), "Out of range.");
    assert_eq!(error("1e308 km to nm"), "Out of range.");
    for query in [
        "5 c 3 c",
        "5 mpg 3 mpg",
        "5 m -3 cm",
        "5 km to",
        "5 km m",
        "5 km to m x",
    ] {
        assert!(error(query).starts_with("Couldn't read"), "{query}");
    }
    let field = convert_field("1,50,000", unit("m"), unit("cm"), EN);
    assert_eq!(
        field.expect_err("malformed").to_string(),
        "Couldn't read “1,50,000”. Use . for decimals."
    );
}

#[test]
fn number_rules() {
    for (text, separators, expected) in [
        ("1,500", EN, Some(1500.0)),
        ("1,500", VI, Some(1.5)),
        ("1.500", VI, Some(1500.0)),
        ("1.500", EN, Some(1.5)),
        ("1,5", EN, Some(1.5)),
        ("1.5", VI, Some(1.5)),
        ("0,500", EN, Some(0.5)),
        ("1,234,567.5", EN, Some(1_234_567.5)),
        ("1.234.567,5", VI, Some(1_234_567.5)),
        ("1 500,5", FR, Some(1500.5)),
        ("1\u{a0}500", FR, Some(1500.0)),
        ("1\u{202f}500", FR, Some(1500.0)),
        ("1e3", EN, Some(1000.0)),
        ("-2,5e-3", VI, Some(-0.0025)),
        ("−4", EN, Some(-4.0)),
        ("+4", EN, Some(4.0)),
        (".5", EN, Some(0.5)),
        ("1,50,000", EN, None),
        ("1.2.3", EN, None),
        ("1,2.3", VI, None),
        ("1 500", EN, None),
        ("١٢", EN, None),
        ("１", EN, None),
        ("", EN, None),
        ("-", EN, None),
        ("inf", EN, None),
        ("NaN", EN, None),
    ] {
        assert_eq!(parse_number(text, separators), expected, "{text:?}");
    }
    assert_eq!(read_query("1 500 m", FR).map(|r| r.source().0), Ok(1500.0));
}

#[test]
fn output_form() {
    for (value, shown, copied) in [
        (0.0, "0", "0"),
        (-0.0, "0", "0"),
        (-1234.5, "-1,234.5", "-1234.5"),
        (1e-7, "0.0000001", "0.0000001"),
        (9.99e-8, "9.99e-8", "9.99e-8"),
        (1.5e-9, "1.5e-9", "1.5e-9"),
        (1e14, "100,000,000,000,000", "100000000000000"),
        (1e15, "1e15", "1e15"),
        (999_999_999_999_999.9, "1e15", "1e15"),
        (9.999_999_999_6, "≈ 10", "10"),
        (999.999_999_96, "≈ 1,000", "1000"),
        (123_456_789_012.0, "≈ 123,456,789,000", "123456789000"),
        (1.000_000_000_000_1, "1", "1"),
    ] {
        let answer = convert(value, unit("m"), unit("m")).expect("same unit");
        assert_eq!(answer.value.to_bits(), value.to_bits());
        assert_eq!(answer.shown(EN), shown, "{value}");
        assert_eq!(answer.copy_text(EN), copied, "{value}");
    }
    let answer = convert(1234.5, unit("m"), unit("m")).expect("same unit");
    assert_eq!(answer.copy_with_unit(VI), "1234,5 m");
    assert_eq!(answer.shown(VI), "1.234,5");
    assert_eq!(answer.shown(FR), "1\u{202f}234,5");
    assert_eq!(format_value(1.5e-9, VI), "1,5e-9");
}

#[test]
fn two_fields_and_the_common_list() {
    let (value, answer) = convert_field("1,5", unit("km"), unit("m"), VI).expect("converts");
    assert_eq!((value, answer.shown(VI).as_str()), (1.5, "1.500"));
    let common = common_conversions(1.0, unit("km"));
    let ids: Vec<&str> = common.iter().map(|(u, _)| u.id).collect();
    assert_eq!(ids, ["mm", "cm", "m", "in", "ft", "yd", "mi"]);
    assert_eq!(target_for(unit("km"), None), unit("mi"));
    assert_eq!(target_for(unit("mi"), None), unit("km"));
    assert_eq!(target_for(unit("m"), Some(unit("ft"))), unit("ft"));
    for category in Category::ALL {
        let (from, to) = category.default_pair();
        assert_eq!((from.category, to.category), (category, category));
        assert!(category.common_units().all(|u| u.category == category));
    }
    let listed: usize = Category::ALL.map(|c| c.units().count()).iter().sum();
    assert_eq!(listed, Unit::all().len());
}

#[test]
fn hostile_input_does_not_panic() {
    let long = "9".repeat(100_000);
    let pieces = [
        "",
        " ",
        "-",
        "+",
        "=",
        "^",
        "²",
        "°",
        "'",
        "\"",
        ".",
        ",",
        "1",
        "e",
        "in",
        "to",
        "m",
        "b",
        "ps",
        "/s",
        "bit",
        "µ",
        "İ",
        "ǅ",
        "١",
        "\u{202f}",
        "\0",
        "1e999999999",
        "-1e-999999",
        "l/100",
    ];
    for a in pieces {
        for b in pieces {
            for c in pieces {
                for query in [format!("{a}{b}{c}"), format!("1 {a} {b}{c}")] {
                    for separators in [EN, VI, FR] {
                        if let Ok(reading) = read_query(&query, separators) {
                            reading.read_as(separators);
                            if let Some(Ok(answer)) = reading.answer() {
                                assert!(answer.value.is_finite(), "{query}");
                            }
                        }
                    }
                }
            }
        }
    }
    for query in [
        long.clone(),
        format!("{long} m"),
        "é".repeat(100_000),
        "m".repeat(200),
    ] {
        assert!(read_query(&query, EN).is_err());
    }
    assert!(error(&long).chars().count() < 90);
    let zero = read("1e-999999 m to km").answer().expect("target");
    assert_eq!(zero.map(|a| a.shown(EN)), Ok("0".to_owned()));
}

#[test]
fn either_apostrophe_groups_where_the_locale_uses_one() {
    for group in ['\'', '’'] {
        let swiss = Separators {
            decimal: '.',
            group: Some(group),
        };
        let source = |query| read_query(query, swiss).map(|r| (r.source().0, r.source().1.id));
        for query in ["1'500 m", "1’500 m"] {
            assert_eq!(source(query), Ok((1500.0, "m")), "{query}");
        }
        for query in ["5'3\"", "5' 3\"", "5’3”", "5'3 in", "5'3 IN", "5'3 Inches"] {
            assert_eq!(source(query), Ok((63.0, "in")), "{query}");
        }
        for query in ["1'00 m", "1’00 m", "1'5000 m", "1'500'00 m"] {
            assert!(source(query).is_err(), "{query}");
        }
    }
}

#[test]
fn imp_works_with_every_uk_name() {
    for found in Unit::all().iter().filter(|u| u.name.contains("UK ")) {
        for word in [found.name, found.plural] {
            let query = format!("2 {}", word.replace("UK ", "imp "));
            assert_eq!(read(&query).source().1.id, found.id, "{query}");
        }
    }
    assert_eq!(read("1 imp fluid ounce").source().1.id, "uk_floz");
}

#[test]
fn mixed_compounds_say_so_and_fuel_is_positive_in_every_unit() {
    for query in ["5 c 3 ft", "5 ft 3 c", "5 mpg 3 kg"] {
        assert_eq!(error(query), "Add units of the same kind.", "{query}");
    }
    for query in ["-5 l/100km to l/100km", "0 mpg to mpg"] {
        assert_eq!(error(query), "Fuel use must be above zero.", "{query}");
    }
}
