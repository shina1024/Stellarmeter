mod parser;

use anyhow::{Result, bail, ensure};
use std::f64::consts::{E, PI};

type Unary = fn(f64) -> f64;
type Binary = fn(f64, f64) -> f64;

pub enum Formula {
    Constant(f64),
    Reference(String),
    Unary(Unary, Box<Self>),
    Binary(Binary, Box<Self>, Box<Self>),
    Select(Box<Self>, Box<Self>, Box<Self>),
    Clamp(Box<Self>, Box<Self>, Box<Self>),
}

impl Formula {
    pub fn parse(input: &str) -> Result<Self> {
        parser::parse(input)
    }

    pub fn bind(&mut self, key: &str, generate: &mut impl FnMut() -> f64) {
        match self {
            Self::Reference(name) if name == key => *self = Self::Constant(generate()),
            Self::Unary(_, arg) => arg.bind(key, generate),
            Self::Binary(_, left, right) => {
                left.bind(key, generate);
                right.bind(key, generate);
            }
            Self::Select(a, b, c) | Self::Clamp(a, b, c) => {
                a.bind(key, generate);
                b.bind(key, generate);
                c.bind(key, generate);
            }
            _ => {}
        }
    }

    pub fn eval(&self, lookup: &mut impl FnMut(&str) -> Result<f64>) -> Result<f64> {
        let value = match self {
            Self::Constant(n) => *n,
            Self::Reference(name) => lookup(name)?,
            Self::Unary(op, arg) => op(arg.eval(lookup)?),
            Self::Binary(op, left, right) => op(left.eval(lookup)?, right.eval(lookup)?),
            Self::Select(condition, yes, no) => {
                if condition.eval(lookup)? != 0. {
                    yes.eval(lookup)?
                } else {
                    no.eval(lookup)?
                }
            }
            Self::Clamp(x, low, high) => {
                let x = x.eval(lookup)?;
                let low = low.eval(lookup)?;
                let high = high.eval(lookup)?;
                ensure!(low <= high, "invalid Clamp limits");
                x.clamp(low, high)
            }
        };
        ensure!(value.is_finite(), "non-finite formula result");
        Ok(value)
    }

    fn named(name: String) -> Self {
        match name.as_str() {
            "pi" => Self::Constant(PI),
            "e" => Self::Constant(E),
            _ => Self::Reference(name),
        }
    }

    fn call(name: &str, mut args: Vec<Self>) -> Result<Self> {
        match args.len() {
            1 => {
                let op: Unary = match name {
                    "cos" => f64::cos,
                    "sin" => f64::sin,
                    "tan" => f64::tan,
                    "acos" => f64::acos,
                    "asin" => f64::asin,
                    "atan" => f64::atan,
                    "rad" => f64::to_radians,
                    "deg" => f64::to_degrees,
                    "abs" => f64::abs,
                    "neg" => |x| -x,
                    "exp" => f64::exp,
                    "log" => f64::log10,
                    "ln" => f64::ln,
                    "sqrt" => f64::sqrt,
                    "sgn" => |x| if x == 0. { 0. } else { x.signum() },
                    "frac" => f64::fract,
                    "trunc" => f64::trunc,
                    "floor" => f64::floor,
                    "ceil" => f64::ceil,
                    "round" => f64::round,
                    _ => bail!("unknown unary function {name}"),
                };
                Ok(Self::Unary(op, Box::new(args.remove(0))))
            }
            2 => {
                let op: Binary = match name {
                    "min" => f64::min,
                    "max" => f64::max,
                    "atan2" => f64::atan2,
                    "round" => |value, precision| {
                        let scale = 10_f64.powf(precision.trunc());
                        (value * scale).round() / scale
                    },
                    _ => bail!("unknown binary function {name}"),
                };
                Ok(Self::Binary(
                    op,
                    Box::new(args.remove(0)),
                    Box::new(args.remove(0)),
                ))
            }
            3 if name == "clamp" => Ok(Self::Clamp(
                Box::new(args.remove(0)),
                Box::new(args.remove(0)),
                Box::new(args.remove(0)),
            )),
            _ => bail!("invalid argument count for {name}"),
        }
    }
}

pub fn integer(raw: &str) -> Result<i32> {
    let raw = raw.trim();
    if raw.starts_with('(') {
        let n = number(raw)?.trunc();
        ensure!(
            (f64::from(i32::MIN)..=f64::from(i32::MAX)).contains(&n),
            "integer out of range"
        );
        return Ok(n as i32);
    }
    let digits = raw.strip_prefix(['-', '+']).unwrap_or(raw);
    let count = digits.bytes().take_while(u8::is_ascii_digit).count();
    if count == 0 {
        return Ok(0);
    }
    Ok(raw[..raw.len() - digits.len() + count].parse()?)
}

pub fn number(value: &str) -> Result<f64> {
    let value = value.trim();
    if value.starts_with('(') {
        return Formula::parse(value)?.eval(&mut |name| bail!("unknown numeric reference {name}"));
    }
    let n = value.parse::<f64>()?;
    ensure!(n.is_finite(), "invalid number {value}");
    Ok(n)
}

pub fn format_result(value: f64) -> String {
    format!("{value:.5}")
        .trim_end_matches('0')
        .trim_end_matches('.')
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rainmeter_operators_and_precedence() -> Result<()> {
        for (input, expected) in [
            ("2 + 3 * 2 ** 3", 26.),
            ("3 ** 2 ** 2", 81.),
            ("0b101 ^ 0x03", 6.),
            ("(0o10 << 1) | 3", 19.),
            ("(3 <> 2) && (1 <= -2)", 0.),
            ("round(12.345, 2)", 12.35),
            ("Clamp(-2, 0, 1) + max(2,3)", 3.),
            ("ROUND(Sin(Rad(90)) + Ln(E) + Cos(PI))", 1.),
            ("12%5 + 2.5", 4.5),
        ] {
            assert_eq!(number(&format!("({input})"))?, expected, "{input}");
        }
        Ok(())
    }

    #[test]
    fn references_and_nested_conditionals_evaluate_only_the_selected_branch() -> Result<()> {
        let formula = Formula::parse("Cpu > 0 ? (CPU < 5 ? 1 : 2) : 1/0")?;
        assert_eq!(
            formula.eval(&mut |name| {
                assert_eq!(name, "cpu");
                Ok(3.)
            })?,
            1.
        );
        assert!(formula.eval(&mut |_| Ok(0.)).is_err());
        Ok(())
    }

    #[test]
    fn invalid_or_unbounded_input_is_rejected() {
        for input in [
            "",
            "(",
            "1+",
            "1.2.3",
            "4 > 2 ? 1",
            "1 2",
            "sqrt(1,2)",
            "0xG",
            ".5",
            "0/0",
            "sqrt(-1)",
        ] {
            assert!(number(&format!("({input})")).is_err(), "{input}");
        }
        assert!(Formula::parse(&"(".repeat(5000)).is_err());
        assert!(Formula::parse(&"1+".repeat(2000)).is_err());
    }

    #[test]
    fn formula_results_use_upstream_five_decimal_formatting() {
        assert_eq!(format_result(1. / 3.), "0.33333");
        assert_eq!(format_result(2.), "2");
        assert_eq!(format_result(1. / 8.), "0.125");
    }
}
