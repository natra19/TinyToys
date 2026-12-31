//! Data size and data rate. Their ids are their symbols: the case rules in `words` build them.

use super::{Category, Scale, Unit};

/// `symbol, name / plural, factor`
macro_rules! data {
    ($category:ident: $($symbol:literal, $name:literal / $plural:literal, $factor:expr;)*) => {
        [$(Unit {
            id: $symbol,
            symbol: $symbol,
            name: $name,
            plural: $plural,
            category: Category::$category,
            scale: Scale::Linear($factor),
            aliases: &[],
        }),*]
    };
}

const KI: f64 = 1024.0;
const MI: f64 = KI * KI;
const GI: f64 = MI * KI;
const TI: f64 = GI * KI;
const PI_BINARY: f64 = TI * KI;

pub(super) fn units() -> Vec<Unit> {
    let size = data! { DataSize:
        "bit", "bit" / "bits", 0.125;
        "B", "byte" / "bytes", 1.0;
        "kbit", "kilobit" / "kilobits", 1e3 / 8.0;
        "kB", "kilobyte" / "kilobytes", 1e3;
        "Kibit", "kibibit" / "kibibits", KI / 8.0;
        "KiB", "kibibyte" / "kibibytes", KI;
        "Mbit", "megabit" / "megabits", 1e6 / 8.0;
        "MB", "megabyte" / "megabytes", 1e6;
        "Mibit", "mebibit" / "mebibits", MI / 8.0;
        "MiB", "mebibyte" / "mebibytes", MI;
        "Gbit", "gigabit" / "gigabits", 1e9 / 8.0;
        "GB", "gigabyte" / "gigabytes", 1e9;
        "Gibit", "gibibit" / "gibibits", GI / 8.0;
        "GiB", "gibibyte" / "gibibytes", GI;
        "Tbit", "terabit" / "terabits", 1e12 / 8.0;
        "TB", "terabyte" / "terabytes", 1e12;
        "Tibit", "tebibit" / "tebibits", TI / 8.0;
        "TiB", "tebibyte" / "tebibytes", TI;
        "Pbit", "petabit" / "petabits", 1e15 / 8.0;
        "PB", "petabyte" / "petabytes", 1e15;
        "Pibit", "pebibit" / "pebibits", PI_BINARY / 8.0;
        "PiB", "pebibyte" / "pebibytes", PI_BINARY;
    };
    let rate = data! { DataRate:
        "bit/s", "bit per second" / "bits per second", 1.0;
        "kbit/s", "kilobit per second" / "kilobits per second", 1e3;
        "Mbit/s", "megabit per second" / "megabits per second", 1e6;
        "Gbit/s", "gigabit per second" / "gigabits per second", 1e9;
        "Tbit/s", "terabit per second" / "terabits per second", 1e12;
        "B/s", "byte per second" / "bytes per second", 8.0;
        "kB/s", "kilobyte per second" / "kilobytes per second", 8e3;
        "MB/s", "megabyte per second" / "megabytes per second", 8e6;
        "GB/s", "gigabyte per second" / "gigabytes per second", 8e9;
        "KiB/s", "kibibyte per second" / "kibibytes per second", 8.0 * KI;
        "MiB/s", "mebibyte per second" / "mebibytes per second", 8.0 * MI;
        "GiB/s", "gibibyte per second" / "gibibytes per second", 8.0 * GI;
    };
    size.into_iter().chain(rate).collect()
}
