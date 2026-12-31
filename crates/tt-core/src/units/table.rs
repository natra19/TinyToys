//! The unit table of the spec. A factor is one unit in the category's base unit.

use std::f64::consts::PI;
use std::sync::LazyLock;

use serde::{Deserialize, Serialize};

mod data;

const INCH: f64 = 0.0254;
const FOOT: f64 = 0.3048;
const MILE: f64 = 1609.344;
const POUND: f64 = 0.453_592_37;
const US_GALLON: f64 = 3.785_411_784;
const UK_GALLON: f64 = 4.546_09;
const POUND_FORCE: f64 = 4.448_221_615_260_5;
const BTU: f64 = 1_055.055_852_62;

/// In the spec's order, which [`Category::ALL`] keeps.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    #[default]
    Length,
    Mass,
    Temperature,
    Volume,
    Area,
    Speed,
    Time,
    DataSize,
    DataRate,
    Fuel,
    Energy,
    Power,
    Pressure,
    Angle,
}

impl Category {
    pub const ALL: [Self; 14] = [
        Self::Length,
        Self::Mass,
        Self::Temperature,
        Self::Volume,
        Self::Area,
        Self::Speed,
        Self::Time,
        Self::DataSize,
        Self::DataRate,
        Self::Fuel,
        Self::Energy,
        Self::Power,
        Self::Pressure,
        Self::Angle,
    ];

    /// The id used in the settings file.
    pub fn id(self) -> &'static str {
        match self {
            Self::Length => "length",
            Self::Mass => "mass",
            Self::Temperature => "temperature",
            Self::Volume => "volume",
            Self::Area => "area",
            Self::Speed => "speed",
            Self::Time => "time",
            Self::DataSize => "data_size",
            Self::DataRate => "data_rate",
            Self::Fuel => "fuel",
            Self::Energy => "energy",
            Self::Power => "power",
            Self::Pressure => "pressure",
            Self::Angle => "angle",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Length => "Length",
            Self::Mass => "Mass",
            Self::Temperature => "Temperature",
            Self::Volume => "Volume",
            Self::Area => "Area",
            Self::Speed => "Speed",
            Self::Time => "Time",
            Self::DataSize => "Data size",
            Self::DataRate => "Data rate",
            Self::Fuel => "Fuel economy",
            Self::Energy => "Energy",
            Self::Power => "Power",
            Self::Pressure => "Pressure",
            Self::Angle => "Angle",
        }
    }

    /// The units of the category in table order, for the unit selects.
    pub fn units(self) -> impl Iterator<Item = &'static Unit> {
        Unit::all().iter().filter(move |unit| unit.category == self)
    }

    /// The units of the common list.
    pub fn common_units(self) -> impl Iterator<Item = &'static Unit> {
        self.common_ids().iter().filter_map(|id| Unit::by_id(id))
    }

    fn common_ids(self) -> &'static [&'static str] {
        match self {
            Self::Length => &["mm", "cm", "m", "km", "in", "ft", "yd", "mi"],
            Self::Mass => &["g", "kg", "t", "oz", "lb", "st"],
            Self::Temperature => &["c", "f", "k"],
            Self::Volume => &["ml", "l", "cup", "floz", "pt", "gal"],
            Self::Area => &["m2", "ha", "km2", "ft2", "acre", "mi2"],
            Self::Speed => &["m_s", "km_h", "mph", "kn"],
            Self::Time => &["s", "min", "h", "d", "wk", "yr"],
            Self::DataSize => &["B", "kB", "MB", "GB", "KiB", "MiB", "GiB"],
            Self::DataRate => &["Mbit/s", "MB/s", "MiB/s", "Gbit/s"],
            Self::Fuel => &["l_100km", "km_l", "mpg_us", "mpg_uk"],
            Self::Energy => &["j", "kj", "kcal", "wh", "kwh", "btu"],
            Self::Power => &["w", "kw", "hp", "ps"],
            Self::Pressure => &["kpa", "bar", "psi", "atm", "mmhg"],
            Self::Angle => &["deg", "rad", "gon"],
        }
    }

    /// The From and To of a category not used before.
    pub fn default_pair(self) -> (&'static Unit, &'static Unit) {
        let (from, to) = match self {
            Self::Length => ("km", "mi"),
            Self::Mass => ("kg", "lb"),
            Self::Temperature => ("c", "f"),
            Self::Volume => ("l", "gal"),
            Self::Area => ("m2", "ft2"),
            Self::Speed => ("km_h", "mph"),
            Self::Time => ("h", "min"),
            Self::DataSize => ("MB", "MiB"),
            Self::DataRate => ("Mbit/s", "MB/s"),
            Self::Fuel => ("l_100km", "mpg_us"),
            Self::Energy => ("kwh", "kj"),
            Self::Power => ("kw", "hp"),
            Self::Pressure => ("bar", "psi"),
            Self::Angle => ("deg", "rad"),
        };
        let unit = |id| Unit::by_id(id).expect("invariant: default pairs are in the table");
        (unit(from), unit(to))
    }
}

/// How a unit relates to the base unit of its category.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Scale {
    Linear(f64),
    Celsius,
    Fahrenheit,
    Kelvin,
    LitresPer100Km,
}

#[derive(Debug, PartialEq)]
pub struct Unit {
    /// Stable; used in the settings file.
    pub id: &'static str,
    pub symbol: &'static str,
    /// Full name, singular and plural.
    pub name: &'static str,
    pub plural: &'static str,
    pub category: Category,
    pub(super) scale: Scale,
    /// Accepted words besides the symbol and the names.
    pub(super) aliases: &'static [&'static str],
}

impl Unit {
    pub fn all() -> &'static [Unit] {
        &ALL
    }

    pub fn by_id(id: &str) -> Option<&'static Unit> {
        Self::all().iter().find(|unit| unit.id == id)
    }

    /// Of a linear unit; 0 for the others, which are never summed.
    pub(super) fn factor(&self) -> f64 {
        match self.scale {
            Scale::Linear(factor) => factor,
            _ => 0.0,
        }
    }
}

static ALL: LazyLock<Vec<Unit>> = LazyLock::new(|| {
    let mut units = Vec::new();
    units.extend(length_mass_temperature());
    units.extend(volume());
    units.extend(area_speed_time());
    units.extend(data::units());
    units.extend(fuel_energy());
    units.extend(power_pressure_angle());
    units
});

/// `id symbol, name / plural, scale, [aliases]`
macro_rules! units {
    ($category:ident: $($id:literal $symbol:literal, $name:literal / $plural:literal,
        $scale:expr, [$($alias:literal),*];)*) => {
        [$(Unit {
            id: $id,
            symbol: $symbol,
            name: $name,
            plural: $plural,
            category: Category::$category,
            scale: $scale,
            aliases: &[$($alias),*],
        }),*]
    };
}

use Scale::Linear;

fn length_mass_temperature() -> Vec<Unit> {
    let length = units! { Length:
        "nm" "nm", "nanometre" / "nanometres", Linear(1e-9), ["nanometer", "nanometers"];
        "um" "µm", "micrometre" / "micrometres", Linear(1e-6),
            ["um", "micron", "microns", "micrometer", "micrometers"];
        "mm" "mm", "millimetre" / "millimetres", Linear(1e-3), ["millimeter", "millimeters"];
        "cm" "cm", "centimetre" / "centimetres", Linear(1e-2), ["centimeter", "centimeters"];
        "m" "m", "metre" / "metres", Linear(1.0), ["meter", "meters"];
        "km" "km", "kilometre" / "kilometres", Linear(1000.0), ["kilometer", "kilometers"];
        "in" "in", "inch" / "inches", Linear(INCH), ["\"", "″", "”"];
        "ft" "ft", "foot" / "feet", Linear(FOOT), ["'", "′", "’"];
        "yd" "yd", "yard" / "yards", Linear(0.9144), [];
        "mi" "mi", "mile" / "miles", Linear(MILE), [];
        "nmi" "nmi", "nautical mile" / "nautical miles", Linear(1852.0), [];
    };
    let mass = units! { Mass:
        "mg" "mg", "milligram" / "milligrams", Linear(1e-6), [];
        "g" "g", "gram" / "grams", Linear(1e-3), [];
        "kg" "kg", "kilogram" / "kilograms", Linear(1.0), ["kilo", "kilos"];
        "t" "t", "tonne" / "tonnes", Linear(1000.0), ["metric ton", "metric tons"];
        "ct" "ct", "carat" / "carats", Linear(0.0002), [];
        "oz" "oz", "ounce" / "ounces", Linear(POUND / 16.0), [];
        "lb" "lb", "pound" / "pounds", Linear(POUND), ["lbs"];
        "st" "st", "stone" / "stones", Linear(14.0 * POUND), [];
        "short_ton" "short ton", "short ton" / "short tons", Linear(2000.0 * POUND), [];
        "long_ton" "long ton", "long ton" / "long tons", Linear(2240.0 * POUND), [];
    };
    let temperature = units! { Temperature:
        "c" "°C", "degree Celsius" / "degrees Celsius", Scale::Celsius, ["c", "celsius"];
        "f" "°F", "degree Fahrenheit" / "degrees Fahrenheit", Scale::Fahrenheit,
            ["f", "fahrenheit"];
        "k" "K", "kelvin" / "kelvin", Scale::Kelvin, ["kelvins"];
    };
    length.into_iter().chain(mass).chain(temperature).collect()
}

fn volume() -> Vec<Unit> {
    const US: f64 = US_GALLON;
    const UK: f64 = UK_GALLON;
    units! { Volume:
        "ml" "mL", "millilitre" / "millilitres", Linear(0.001),
            ["cc", "milliliter", "milliliters"];
        "l" "L", "litre" / "litres", Linear(1.0), ["liter", "liters"];
        "cm3" "cm³", "cubic centimetre" / "cubic centimetres", Linear(0.001), [];
        "m3" "m³", "cubic metre" / "cubic metres", Linear(1000.0), [];
        "in3" "in³", "cubic inch" / "cubic inches", Linear(0.016_387_064), [];
        "ft3" "ft³", "cubic foot" / "cubic feet", Linear(28.316_846_592), [];
        "yd3" "yd³", "cubic yard" / "cubic yards", Linear(764.554_857_984), [];
        "tsp" "tsp", "US teaspoon" / "US teaspoons", Linear(US / 768.0), ["us tsp"];
        "tbsp" "tbsp", "US tablespoon" / "US tablespoons", Linear(US / 256.0), ["us tbsp"];
        "floz" "fl oz", "US fluid ounce" / "US fluid ounces", Linear(US / 128.0),
            ["us fl oz", "us floz"];
        "cup" "cup", "US cup" / "US cups", Linear(US / 16.0), ["cup", "cups", "us cup"];
        "pt" "pt", "US pint" / "US pints", Linear(US / 8.0), ["us pt"];
        "qt" "qt", "US quart" / "US quarts", Linear(US / 4.0), ["us qt"];
        "gal" "gal", "US gallon" / "US gallons", Linear(US), ["us gal"];
        "uk_tsp" "UK tsp", "UK teaspoon" / "UK teaspoons", Linear(UK / 768.0), ["imp tsp"];
        "uk_tbsp" "UK tbsp", "UK tablespoon" / "UK tablespoons", Linear(UK / 256.0),
            ["imp tbsp"];
        "uk_floz" "UK fl oz", "UK fluid ounce" / "UK fluid ounces", Linear(UK / 160.0),
            ["imp fl oz", "uk floz", "imp floz"];
        "uk_pt" "UK pt", "UK pint" / "UK pints", Linear(UK / 8.0), ["imp pt"];
        "uk_qt" "UK qt", "UK quart" / "UK quarts", Linear(UK / 4.0), ["imp qt"];
        "uk_gal" "UK gal", "UK gallon" / "UK gallons", Linear(UK), ["imp gal"];
    }
    .into()
}

fn area_speed_time() -> Vec<Unit> {
    let area = units! { Area:
        "mm2" "mm²", "square millimetre" / "square millimetres", Linear(1e-6), ["sq mm", "sqmm"];
        "cm2" "cm²", "square centimetre" / "square centimetres", Linear(1e-4),
            ["sq cm", "sqcm"];
        "m2" "m²", "square metre" / "square metres", Linear(1.0), ["sq m", "sqm"];
        "ha" "ha", "hectare" / "hectares", Linear(1e4), [];
        "km2" "km²", "square kilometre" / "square kilometres", Linear(1e6), ["sq km", "sqkm"];
        "in2" "in²", "square inch" / "square inches", Linear(0.000_645_16), ["sq in", "sqin"];
        "ft2" "ft²", "square foot" / "square feet", Linear(0.092_903_04), ["sq ft", "sqft"];
        "yd2" "yd²", "square yard" / "square yards", Linear(0.836_127_36), ["sq yd", "sqyd"];
        "acre" "acre", "acre" / "acres", Linear(4_046.856_422_4), ["ac"];
        "mi2" "mi²", "square mile" / "square miles", Linear(2_589_988.110_336),
            ["sq mi", "sqmi"];
    };
    let speed = units! { Speed:
        "m_s" "m/s", "metre per second" / "metres per second", Linear(1.0), [];
        "km_h" "km/h", "kilometre per hour" / "kilometres per hour", Linear(1.0 / 3.6),
            ["kmh", "kph"];
        "mph" "mph", "mile per hour" / "miles per hour", Linear(0.447_04), [];
        "ft_s" "ft/s", "foot per second" / "feet per second", Linear(FOOT), [];
        "kn" "kn", "knot" / "knots", Linear(1852.0 / 3600.0), ["kt"];
        "mach" "Mach", "Mach (ISA sea level)" / "Mach (ISA sea level)", Linear(340.294), [];
    };
    let time = units! { Time:
        "ns" "ns", "nanosecond" / "nanoseconds", Linear(1e-9), [];
        "us" "µs", "microsecond" / "microseconds", Linear(1e-6), ["us"];
        "ms" "ms", "millisecond" / "milliseconds", Linear(1e-3), [];
        "s" "s", "second" / "seconds", Linear(1.0), ["sec", "secs"];
        "min" "min", "minute" / "minutes", Linear(60.0), ["mins"];
        "h" "h", "hour" / "hours", Linear(3600.0), ["hr", "hrs"];
        "d" "d", "day" / "days", Linear(86_400.0), [];
        "wk" "wk", "week" / "weeks", Linear(604_800.0), [];
        "yr" "yr", "year (365.25 days)" / "years (365.25 days)", Linear(31_557_600.0),
            ["y", "year", "years"];
    };
    area.into_iter().chain(speed).chain(time).collect()
}

fn fuel_energy() -> Vec<Unit> {
    let fuel = units! { Fuel:
        "l_100km" "L/100 km", "litre per 100 kilometres" / "litres per 100 kilometres",
            Scale::LitresPer100Km, ["l/100km"];
        "km_l" "km/L", "kilometre per litre" / "kilometres per litre", Linear(1.0), ["kmpl"];
        "mpg_us" "mpg", "mile per US gallon" / "miles per US gallon",
            Linear(MILE / 1000.0 / US_GALLON), ["us mpg"];
        "mpg_uk" "UK mpg", "mile per UK gallon" / "miles per UK gallon",
            Linear(MILE / 1000.0 / UK_GALLON), ["imp mpg"];
    };
    let energy = units! { Energy:
        "j" "J", "joule" / "joules", Linear(1.0), [];
        "kj" "kJ", "kilojoule" / "kilojoules", Linear(1e3), [];
        "cal" "cal", "thermochemical calorie" / "thermochemical calories", Linear(4.184), [];
        "kcal" "kcal", "thermochemical kilocalorie" / "thermochemical kilocalories",
            Linear(4184.0), ["kilocalorie", "kilocalories"];
        "wh" "Wh", "watt hour" / "watt hours", Linear(3600.0), [];
        "kwh" "kWh", "kilowatt hour" / "kilowatt hours", Linear(3.6e6), [];
        "btu" "BTU", "British thermal unit" / "British thermal units", Linear(BTU), [];
        "ftlb" "ft·lb", "foot-pound" / "foot-pounds", Linear(POUND_FORCE * FOOT), ["ftlb"];
        "ev" "eV", "electronvolt" / "electronvolts", Linear(1.602_176_634e-19), [];
    };
    fuel.into_iter().chain(energy).collect()
}

fn power_pressure_angle() -> Vec<Unit> {
    let power = units! { Power:
        "w" "W", "watt" / "watts", Linear(1.0), [];
        "kw" "kW", "kilowatt" / "kilowatts", Linear(1e3), [];
        "hp" "hp", "mechanical horsepower" / "mechanical horsepower",
            Linear(550.0 * FOOT * POUND_FORCE), [];
        "ps" "PS", "metric horsepower" / "metric horsepower", Linear(735.498_75), ["metric hp"];
        "btu_min" "BTU/min", "British thermal unit per minute" /
            "British thermal units per minute", Linear(BTU / 60.0), [];
    };
    let pressure = units! { Pressure:
        "pa" "Pa", "pascal" / "pascals", Linear(1.0), [];
        "kpa" "kPa", "kilopascal" / "kilopascals", Linear(1e3), [];
        "bar" "bar", "bar" / "bars", Linear(1e5), [];
        "psi" "psi", "pound per square inch" / "pounds per square inch",
            Linear(POUND_FORCE / 0.000_645_16), [];
        "atm" "atm", "standard atmosphere" / "standard atmospheres", Linear(101_325.0), [];
        "mmhg" "mmHg", "millimetre of mercury" / "millimetres of mercury",
            Linear(133.322_387_415), [];
    };
    let angle = units! { Angle:
        "deg" "°", "degree" / "degrees", Linear(PI / 180.0), ["deg"];
        "rad" "rad", "radian" / "radians", Linear(1.0), [];
        "gon" "gon", "gradian" / "gradians", Linear(PI / 200.0), ["grad"];
    };
    power.into_iter().chain(pressure).chain(angle).collect()
}
