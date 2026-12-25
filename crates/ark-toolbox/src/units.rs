use ark_types::ArkError;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UnitConversionResult {
    pub input_value: f64,
    pub from_unit: String,
    pub to_unit: String,
    pub dimension: &'static str,
    pub output_value: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Dimension {
    Length,
    Mass,
    Temperature,
    Pressure,
    Energy,
    Power,
    DataSize,
    Frequency,
    Speed,
}

impl Dimension {
    fn as_str(self) -> &'static str {
        match self {
            Self::Length => "length",
            Self::Mass => "mass",
            Self::Temperature => "temperature",
            Self::Pressure => "pressure",
            Self::Energy => "energy",
            Self::Power => "power",
            Self::DataSize => "data_size",
            Self::Frequency => "frequency",
            Self::Speed => "speed",
        }
    }
}

/// Returns `(Dimension, factor_to_si_base)` for linear physical units.
fn linear_unit_spec(unit_lower: &str) -> Option<(Dimension, f64)> {
    match unit_lower {
        // Length (base: meter)
        "mm" => Some((Dimension::Length, 0.001)),
        "cm" => Some((Dimension::Length, 0.01)),
        "m" => Some((Dimension::Length, 1.0)),
        "km" => Some((Dimension::Length, 1000.0)),
        "in" | "inch" => Some((Dimension::Length, 0.0254)),
        "ft" | "foot" => Some((Dimension::Length, 0.3048)),
        "yd" => Some((Dimension::Length, 0.9144)),
        "mi" | "mile" => Some((Dimension::Length, 1609.344)),
        "nmi" => Some((Dimension::Length, 1852.0)),

        // Mass (base: kilogram)
        "mg" => Some((Dimension::Mass, 1e-6)),
        "g" => Some((Dimension::Mass, 1e-3)),
        "kg" => Some((Dimension::Mass, 1.0)),
        "t" | "tonne" => Some((Dimension::Mass, 1000.0)),
        "oz" => Some((Dimension::Mass, 0.028_349_523_125)),
        "lb" => Some((Dimension::Mass, 0.453_592_37)),

        // Pressure (base: Pascal)
        "pa" => Some((Dimension::Pressure, 1.0)),
        "kpa" => Some((Dimension::Pressure, 1000.0)),
        "bar" => Some((Dimension::Pressure, 100_000.0)),
        "atm" => Some((Dimension::Pressure, 101_325.0)),
        "psi" => Some((Dimension::Pressure, 6_894.757_293_168)),
        "mmhg" | "torr" => Some((Dimension::Pressure, 133.322_368_421)),

        // Energy (base: Joule)
        "j" => Some((Dimension::Energy, 1.0)),
        "kj" => Some((Dimension::Energy, 1000.0)),
        "cal" => Some((Dimension::Energy, 4.184)),
        "kcal" => Some((Dimension::Energy, 4184.0)),
        "wh" => Some((Dimension::Energy, 3600.0)),
        "kwh" => Some((Dimension::Energy, 3_600_000.0)),
        "ev" => Some((Dimension::Energy, 1.602_176_634e-19)),

        // Power (base: Watt)
        "w" => Some((Dimension::Power, 1.0)),
        "kw" => Some((Dimension::Power, 1000.0)),
        "mw" => Some((Dimension::Power, 1_000_000.0)),
        "hp" => Some((Dimension::Power, 745.699_872)),

        // Data size (base: byte)
        "b" => Some((Dimension::DataSize, 1.0)),
        "kb" => Some((Dimension::DataSize, 1e3)),
        "mb" => Some((Dimension::DataSize, 1e6)),
        "gb" => Some((Dimension::DataSize, 1e9)),
        "tb" => Some((Dimension::DataSize, 1e12)),
        "kib" => Some((Dimension::DataSize, 1024.0)),
        "mib" => Some((Dimension::DataSize, 1_048_576.0)),
        "gib" => Some((Dimension::DataSize, 1_073_741_824.0)),
        "tib" => Some((Dimension::DataSize, 1_099_511_627_776.0)),

        // Frequency (base: Hz)
        "hz" => Some((Dimension::Frequency, 1.0)),
        "khz" => Some((Dimension::Frequency, 1e3)),
        "mhz" => Some((Dimension::Frequency, 1e6)),
        "ghz" => Some((Dimension::Frequency, 1e9)),

        // Speed (base: m/s)
        "mps" => Some((Dimension::Speed, 1.0)),
        "kmh" | "kph" => Some((Dimension::Speed, 1.0 / 3.6)),
        "mph" => Some((Dimension::Speed, 0.447_04)),
        "kn" | "knot" => Some((Dimension::Speed, 1852.0 / 3600.0)),

        _ => None,
    }
}

fn temp_to_kelvin(val: f64, u: &str) -> Option<f64> {
    match u {
        "c" | "celsius" => Some(val + 273.15),
        "f" | "fahrenheit" => Some((val - 32.0) * (5.0 / 9.0) + 273.15),
        "k" | "kelvin" => Some(val),
        _ => None,
    }
}

fn kelvin_to_temp(k: f64, u: &str) -> Option<f64> {
    match u {
        "c" | "celsius" => Some(k - 273.15),
        "f" | "fahrenheit" => Some((k - 273.15) * (9.0 / 5.0) + 32.0),
        "k" | "kelvin" => Some(k),
        _ => None,
    }
}

pub fn convert_physical_unit(
    value: f64,
    from_unit: &str,
    to_unit: &str,
) -> Result<UnitConversionResult, ArkError> {
    let f_low = from_unit.trim().to_ascii_lowercase();
    let t_low = to_unit.trim().to_ascii_lowercase();

    if let (Some(kelvin), Some(_)) = (temp_to_kelvin(value, &f_low), kelvin_to_temp(0.0, &t_low)) {
        let output_value = kelvin_to_temp(kelvin, &t_low).unwrap_or(kelvin);
        return Ok(UnitConversionResult {
            input_value: value,
            from_unit: f_low,
            to_unit: t_low,
            dimension: Dimension::Temperature.as_str(),
            output_value,
        });
    }

    let Some((dim_from, factor_from)) = linear_unit_spec(&f_low) else {
        return Err(ArkError::InvalidManifest(format!(
            "unknown source unit '{from_unit}'"
        )));
    };
    let Some((dim_to, factor_to)) = linear_unit_spec(&t_low) else {
        return Err(ArkError::InvalidManifest(format!(
            "unknown target unit '{to_unit}'"
        )));
    };

    if dim_from != dim_to {
        return Err(ArkError::InvalidManifest(format!(
            "incompatible dimensions: '{}' ({}) vs '{}' ({})",
            from_unit,
            dim_from.as_str(),
            to_unit,
            dim_to.as_str()
        )));
    }

    let base_val = value * factor_from;
    let output_value = base_val / factor_to;

    Ok(UnitConversionResult {
        input_value: value,
        from_unit: f_low,
        to_unit: t_low,
        dimension: dim_from.as_str(),
        output_value,
    })
}
