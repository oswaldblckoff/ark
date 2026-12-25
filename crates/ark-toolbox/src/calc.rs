use ark_types::ArkError;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CalcEvaluation {
    pub expression: String,
    pub value: f64,
    pub formatted: String,
    pub hex_int: Option<String>,
    pub binary_int: Option<String>,
}

struct ExprParser<'a> {
    src: &'a [u8],
    pos: usize,
    depth: usize,
}

impl<'a> ExprParser<'a> {
    fn new(input: &'a str) -> Self {
        Self {
            src: input.as_bytes(),
            pos: 0,
            depth: 0,
        }
    }

    fn skip_ws(&mut self) {
        while self.pos < self.src.len() && self.src[self.pos].is_ascii_whitespace() {
            self.pos += 1;
        }
    }

    fn peek(&mut self) -> Option<u8> {
        self.skip_ws();
        self.src.get(self.pos).copied()
    }

    fn parse_expr(&mut self) -> Result<f64, String> {
        self.depth += 1;
        if self.depth > 64 {
            return Err("expression nesting exceeds safety depth 64".into());
        }
        let mut val = self.parse_term()?;
        while let Some(b) = self.peek() {
            if b == b'+' {
                self.pos += 1;
                val += self.parse_term()?;
            } else if b == b'-' {
                self.pos += 1;
                val -= self.parse_term()?;
            } else {
                break;
            }
        }
        self.depth -= 1;
        Ok(val)
    }

    fn parse_term(&mut self) -> Result<f64, String> {
        let mut val = self.parse_power()?;
        while let Some(b) = self.peek() {
            if b == b'*' {
                self.pos += 1;
                val *= self.parse_power()?;
            } else if b == b'/' {
                self.pos += 1;
                let rhs = self.parse_power()?;
                if rhs == 0.0 {
                    return Err("division by zero".into());
                }
                val /= rhs;
            } else if b == b'%' {
                self.pos += 1;
                let rhs = self.parse_power()?;
                if rhs == 0.0 {
                    return Err("modulo by zero".into());
                }
                val %= rhs;
            } else {
                break;
            }
        }
        Ok(val)
    }

    fn parse_power(&mut self) -> Result<f64, String> {
        let base = self.parse_unary()?;
        if self.peek() == Some(b'^') {
            self.pos += 1;
            let exp = self.parse_power()?;
            Ok(base.powf(exp))
        } else {
            Ok(base)
        }
    }

    fn parse_unary(&mut self) -> Result<f64, String> {
        match self.peek() {
            Some(b'-') => {
                self.pos += 1;
                Ok(-self.parse_unary()?)
            }
            Some(b'+') => {
                self.pos += 1;
                self.parse_unary()
            }
            _ => self.parse_primary(),
        }
    }

    fn parse_primary(&mut self) -> Result<f64, String> {
        self.skip_ws();
        let Some(ch) = self.src.get(self.pos).copied() else {
            return Err("unexpected end of expression".into());
        };

        if ch == b'(' {
            self.pos += 1;
            let inner = self.parse_expr()?;
            if self.peek() != Some(b')') {
                return Err("missing closing parenthesis ')'".into());
            }
            self.pos += 1;
            return Ok(inner);
        }

        if ch.is_ascii_digit() || ch == b'.' {
            return self.parse_number();
        }

        if ch.is_ascii_alphabetic() || ch == b'_' {
            return self.parse_ident_or_call();
        }

        Err(format!("unexpected character '{}'", char::from(ch)))
    }

    fn parse_number(&mut self) -> Result<f64, String> {
        if self.pos + 2 < self.src.len() && self.src[self.pos] == b'0' {
            let prefix = self.src[self.pos + 1].to_ascii_lowercase();
            let radix = match prefix {
                b'x' => Some(16),
                b'b' => Some(2),
                b'o' => Some(8),
                _ => None,
            };
            if let Some(r) = radix {
                self.pos += 2;
                let start = self.pos;
                while self.pos < self.src.len()
                    && (self.src[self.pos].is_ascii_hexdigit() || self.src[self.pos] == b'_')
                {
                    self.pos += 1;
                }
                let raw = std::str::from_utf8(&self.src[start..self.pos])
                    .unwrap_or("")
                    .replace('_', "");
                let parsed = u64::from_str_radix(&raw, r)
                    .map_err(|e| format!("invalid base-{r} integer literal: {e}"))?;
                return Ok(parsed as f64);
            }
        }

        let start = self.pos;
        while self.pos < self.src.len() {
            let b = self.src[self.pos];
            if b.is_ascii_digit() || b == b'.' || b == b'_' {
                self.pos += 1;
            } else if (b == b'e' || b == b'E') && self.pos > start {
                self.pos += 1;
                if self.pos < self.src.len()
                    && (self.src[self.pos] == b'+' || self.src[self.pos] == b'-')
                {
                    self.pos += 1;
                }
            } else {
                break;
            }
        }
        let s = std::str::from_utf8(&self.src[start..self.pos])
            .unwrap_or("")
            .replace('_', "");
        s.parse::<f64>()
            .map_err(|e| format!("invalid number '{s}': {e}"))
    }

    fn parse_ident_or_call(&mut self) -> Result<f64, String> {
        let start = self.pos;
        while self.pos < self.src.len()
            && (self.src[self.pos].is_ascii_alphanumeric() || self.src[self.pos] == b'_')
        {
            self.pos += 1;
        }
        let ident = std::str::from_utf8(&self.src[start..self.pos])
            .unwrap_or("")
            .to_ascii_lowercase();

        if self.peek() == Some(b'(') {
            self.pos += 1;
            let mut args = vec![self.parse_expr()?];
            while self.peek() == Some(b',') {
                self.pos += 1;
                args.push(self.parse_expr()?);
            }
            if self.peek() != Some(b')') {
                return Err(format!("missing ')' after function '{ident}'"));
            }
            self.pos += 1;
            return eval_function(&ident, &args);
        }

        match ident.as_str() {
            "pi" => Ok(std::f64::consts::PI),
            "tau" => Ok(std::f64::consts::TAU),
            "e" => Ok(std::f64::consts::E),
            "c" => Ok(299_792_458.0),
            "g" => Ok(9.806_65),
            "avogadro" => Ok(6.022_140_76e23),
            "boltzmann" => Ok(1.380_649e-23),
            _ => Err(format!("unknown constant '{ident}'")),
        }
    }
}

fn eval_function(name: &str, args: &[f64]) -> Result<f64, String> {
    let require_one = || -> Result<f64, String> {
        if args.len() != 1 {
            Err(format!("function '{name}' expects 1 argument"))
        } else {
            Ok(args[0])
        }
    };
    let require_two = || -> Result<(f64, f64), String> {
        if args.len() != 2 {
            Err(format!("function '{name}' expects 2 arguments"))
        } else {
            Ok((args[0], args[1]))
        }
    };

    match name {
        "sin" => Ok(require_one()?.sin()),
        "cos" => Ok(require_one()?.cos()),
        "tan" => Ok(require_one()?.tan()),
        "asin" => Ok(require_one()?.asin()),
        "acos" => Ok(require_one()?.acos()),
        "atan" => Ok(require_one()?.atan()),
        "sqrt" => Ok(require_one()?.sqrt()),
        "cbrt" => Ok(require_one()?.cbrt()),
        "abs" => Ok(require_one()?.abs()),
        "ln" => Ok(require_one()?.ln()),
        "log10" | "log" => Ok(require_one()?.log10()),
        "log2" => Ok(require_one()?.log2()),
        "exp" => Ok(require_one()?.exp()),
        "floor" => Ok(require_one()?.floor()),
        "ceil" => Ok(require_one()?.ceil()),
        "round" => Ok(require_one()?.round()),
        "deg" => Ok(require_one()?.to_degrees()),
        "rad" => Ok(require_one()?.to_radians()),
        "min" => {
            let (a, b) = require_two()?;
            Ok(a.min(b))
        }
        "max" => {
            let (a, b) = require_two()?;
            Ok(a.max(b))
        }
        "hypot" => {
            let (a, b) = require_two()?;
            Ok(a.hypot(b))
        }
        _ => Err(format!("unknown function '{name}'")),
    }
}

/// Evaluates a scientific/engineering mathematical expression completely offline.
pub fn evaluate_scientific(expression: &str) -> Result<CalcEvaluation, ArkError> {
    let trimmed = expression.trim();
    if trimmed.is_empty() {
        return Err(ArkError::InvalidManifest(
            "expression must not be empty".into(),
        ));
    }
    let mut parser = ExprParser::new(trimmed);
    let value = parser.parse_expr().map_err(ArkError::InvalidManifest)?;
    parser.skip_ws();
    if parser.pos != parser.src.len() {
        return Err(ArkError::InvalidManifest(format!(
            "unexpected trailing input at byte {}",
            parser.pos
        )));
    }
    if !value.is_finite() {
        return Err(ArkError::InvalidManifest(
            "expression produced non-finite result (NaN or Infinity)".into(),
        ));
    }

    let (hex_int, binary_int) =
        if value.fract() == 0.0 && (0.0..=(u64::MAX as f64)).contains(&value) {
            let n = value as u64;
            (Some(format!("0x{n:X}")), Some(format!("0b{n:b}")))
        } else {
            (None, None)
        };

    let formatted =
        if (value.abs() >= 1e12 || (value != 0.0 && value.abs() < 1e-6)) && hex_int.is_none() {
            format!("{value:.6e}")
        } else if value.fract() == 0.0 {
            format!("{value:.0}")
        } else {
            let s = format!("{value:.8}");
            s.trim_end_matches('0').trim_end_matches('.').to_owned()
        };

    Ok(CalcEvaluation {
        expression: trimmed.to_owned(),
        value,
        formatted,
        hex_int,
        binary_int,
    })
}
