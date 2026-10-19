//! `units.ts`: TeX units to ems.

use crate::error::{ParseError, Result};
use crate::options::Options;

/// `Measurement`.
#[derive(Clone, Debug, PartialEq)]
pub struct Measurement {
    pub number: f64,
    pub unit: String,
}

impl Measurement {
    pub fn new(number: f64, unit: &str) -> Self {
        Measurement { number, unit: unit.to_owned() }
    }
}

/// `ptPerUnit`: TeX points per absolute unit.
fn pt_per_unit(unit: &str) -> Option<f64> {
    Some(match unit {
        "pt" => 1.0,
        "mm" => 7227.0 / 2540.0,
        "cm" => 7227.0 / 254.0,
        "in" => 72.27,
        "bp" => 803.0 / 800.0,
        "pc" => 12.0,
        "dd" => 1238.0 / 1157.0,
        "cc" => 14856.0 / 1157.0,
        "nd" => 685.0 / 642.0,
        "nc" => 1370.0 / 107.0,
        "sp" => 1.0 / 65536.0,
        "px" => 803.0 / 800.0,
        _ => return None,
    })
}

/// `validUnit`.
pub fn valid_unit(unit: &str) -> bool {
    pt_per_unit(unit).is_some() || matches!(unit, "ex" | "em" | "mu")
}

/// `calculateSize`: a measurement in ems of the current style and size.
pub fn calculate_size(value: &Measurement, options: &Options) -> Result<f64> {
    let scale = if let Some(pt) = pt_per_unit(&value.unit) {
        pt / options.font_metrics().pt_per_em / options.size_multiplier
    } else if value.unit == "mu" {
        options.font_metrics().css_em_per_mu
    } else {
        // Relative units refer to the textstyle font at the current size.
        let unit_options = if options.style.is_tight() { options.having_style(options.style.text()) } else { options.clone() };
        let mut scale = match value.unit.as_str() {
            "ex" => unit_options.font_metrics().x_height,
            "em" => unit_options.font_metrics().quad,
            unit => return Err(ParseError::new(format!("Invalid unit: '{unit}'"))),
        };
        if options.style.is_tight() {
            scale *= unit_options.size_multiplier / options.size_multiplier;
        }
        scale
    };
    Ok((value.number * scale).min(options.max_size))
}

/// `makeEm`'s rounding: `+n.toFixed(4)`. Lengths written to styles carry it.
pub fn make_em(n: f64) -> f64 {
    let rounded: f64 = format!("{n:.4}").parse().unwrap_or(0.0);
    if rounded == 0.0 { 0.0 } else { rounded }
}

/// JavaScript's `String(number)` for the values KaTeX writes.
pub fn js_number(n: f64) -> String {
    if n == 0.0 {
        return "0".into();
    }
    if n.is_finite() && n == n.trunc() && n.abs() < 1e21 {
        return format!("{}", n as i64);
    }
    let abs = n.abs();
    if (1e-6..1e21).contains(&abs) {
        format!("{n}")
    } else {
        // Exponent form, as JS writes it (e.g. 1e-7, 1.5e+21).
        let s = format!("{n:e}");
        match s.split_once('e') {
            Some((m, e)) if !e.starts_with('-') => format!("{m}e+{e}"),
            _ => s,
        }
    }
}

/// `makeEm`'s string.
pub fn em_string(n: f64) -> String {
    format!("{}em", js_number(make_em(n)))
}
