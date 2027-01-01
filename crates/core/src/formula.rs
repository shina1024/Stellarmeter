mod parser;

use anyhow::{Context, Result, bail, ensure};
use std::f64::consts::{E, PI};

type Unary = fn(f64) -> f64;
type Binary = fn(f64, f64) -> Result<f64>;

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
        match self {
            Self::Constant(n) => Ok(*n),
            Self::Reference(name) => lookup(name),
            Self::Unary(op, arg) => Ok(op(arg.eval(lookup)?)),
            Self::Binary(op, left, right) => op(left.eval(lookup)?, right.eval(lookup)?),
            Self::Select(condition, yes, no) => {
                let condition = condition.eval(lookup)?;
                let yes = yes.eval(lookup)?;
                let no = no.eval(lookup)?;
                if condition != 0. { Ok(yes) } else { Ok(no) }
            }
            Self::Clamp(x, low, high) => {
                let x = x.eval(lookup)?;
                let low = low.eval(lookup)?;
                let high = high.eval(lookup)?;
                Ok(if x < low {
                    low
                } else if x > high {
                    high
                } else {
                    x
                })
            }
        }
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
                    "sgn" => |x| {
                        if x > 0. {
                            1.
                        } else if x < 0. {
                            -1.
                        } else {
                            0.
                        }
                    },
                    "frac" => |x: f64| {
                        if x.is_infinite() {
                            0.0_f64.copysign(x)
                        } else {
                            x.fract()
                        }
                    },
                    "trunc" => f64::trunc,
                    "floor" => f64::floor,
                    "ceil" => f64::ceil,
                    "round" => |x| round_with_sharpness(x, 0.),
                    _ => bail!("unknown unary function {name}"),
                };
                Ok(Self::Unary(op, Box::new(args.remove(0))))
            }
            2 => {
                let op: Binary = match name {
                    "min" => |a, b| Ok(if a < b { a } else { b }),
                    "max" => |a, b| Ok(if a > b { a } else { b }),
                    "atan2" => |y, x| Ok(y.atan2(x)),
                    "round" => |value, precision| Ok(round_with_sharpness(value, precision)),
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

fn round_with_sharpness(value: f64, precision: f64) -> f64 {
    let mut sharpness = double_to_i32(precision);
    let mut coefficient = 10.0;
    if sharpness < 0 {
        coefficient = 0.1;
        sharpness = sharpness.wrapping_neg();
    }
    let steps = sharpness.clamp(0, 400) as usize;
    let mut x = value;
    for _ in 0..steps {
        x *= coefficient;
    }
    x += if x >= 0.0 { 0.5 } else { -0.5 };
    x = if x >= 0.0 { x.floor() } else { x.ceil() };
    for _ in 0..steps {
        x /= coefficient;
    }
    x
}

fn double_to_i32(value: f64) -> i32 {
    if value.is_finite() && value >= f64::from(i32::MIN) && value < 2_147_483_648. {
        value as i32
    } else {
        i32::MIN
    }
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

pub fn number_prefix(value: &str, mut lookup: impl FnMut(&str) -> Result<f64>) -> Result<f64> {
    let value = value.trim_start_matches([' ', '\t', '\r', '\n']);
    ensure!(value.starts_with('('), "formula must start with '('");
    let mut depth = 0i32;
    let mut end = None;
    for (index, ch) in value.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    end = Some(index + 1);
                    break;
                }
            }
            _ => {}
        }
    }
    let end = end.context("missing ')'")?;
    Formula::parse(&value[..end])?.eval(&mut lookup)
}

pub fn truncate_i64(value: f64) -> i64 {
    if value.is_finite() && value < 9_223_372_036_854_775_808. {
        value as i64
    } else {
        i64::MIN
    }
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
    fn literal_offsets_keep_unicode_references_intact() -> Result<()> {
        let formula = Formula::parse("1.5e2 + 0x10 + 0o10 + 0b10 + 温度")?;
        assert_eq!(
            formula.eval(&mut |name| {
                assert_eq!(name, "温度");
                Ok(5.)
            })?,
            181.
        );
        assert!(Formula::parse("1温度").is_err());
        Ok(())
    }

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
    fn nested_conditionals_evaluate_both_branches_like_rainmeter() -> Result<()> {
        let formula = Formula::parse("Cpu > 0 ? (CPU < 5 ? 1 : 2) : 1/0")?;
        assert!(formula.eval(&mut |_| Ok(3.)).is_err());
        assert!(formula.eval(&mut |_| Ok(0.)).is_err());
        let formula = Formula::parse("Cpu > 0 ? (CPU < 5 ? 1 : 2) : 3")?;
        assert_eq!(formula.eval(&mut |_| Ok(3.))?, 1.);
        assert_eq!(formula.eval(&mut |_| Ok(0.))?, 3.);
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
            "1/0",
            "1/-0",
        ] {
            assert!(number(&format!("({input})")).is_err(), "{input}");
        }
        assert!(Formula::parse(&"(".repeat(5000)).is_err());
        assert!(Formula::parse(&"1+".repeat(2000)).is_err());
    }

    #[test]
    fn prefix_formula_stops_at_the_matching_closing_bracket() -> Result<()> {
        assert_eq!(
            number_prefix("(1 + 2) * 9", |_| bail!("unexpected reference"))?,
            3.
        );
        assert_eq!(
            number_prefix("((1 + 2) * 3)tail", |_| bail!("unexpected reference"))?,
            9.
        );
        assert_eq!(
            number_prefix("(Speed * 2)tail", |name| {
                Ok(if name == "speed" { 5. } else { 0. })
            })?,
            10.
        );
        assert!(number_prefix("(1 + 2", |_| bail!("unexpected reference")).is_err());
        Ok(())
    }

    #[test]
    fn non_finite_and_rounding_results_match_rainmeter() -> Result<()> {
        let eval = |input: &str| -> Result<f64> {
            Formula::parse(input)?.eval(&mut |name| bail!("unknown {name}"))
        };
        for (input, expected) in [
            ("-2**2", 4.),
            ("2**-1", 0.5),
            ("1e5", 100000.),
            ("1.5e2", 150.),
            ("1e-3", 0.001),
            ("1E5", 100000.),
            ("0X10", 16.),
            ("0x10", 16.),
            ("0b101", 5.),
            ("0o10", 8.),
            ("5.", 5.),
            ("~2**2", 9.),
            ("2--3", 5.),
            ("2*-3", -6.),
            ("1<<31", 2147483648.),
            ("2^3", 1.),
            ("-10%3", -1.),
            ("round(1.005, 2)", 1.),
            ("round(2.675, 2)", 2.68),
            ("round(12.345, 2)", 12.35),
            ("round(-1.005, 2)", -1.),
            ("round(1234, -2)", 1200.),
            ("round(1250, -2)", 1300.),
            ("round(1.5)", 2.),
            ("round(-1.5)", -2.),
            ("round(1.5, 1e20)", 2.),
            ("round(1.2345, 3)", 1.2349999999999999),
            ("clamp(5, 10, 0)", 10.),
            ("clamp(1, 0%0, 5)", 1.),
            ("sgn(0%0)", 0.),
            ("sgn(-0)", 0.),
            ("frac(1e308*10)", 0.),
            ("min(0%0, 5)", 5.),
            ("max(0%0, 5)", 5.),
            ("ln(0)", f64::NEG_INFINITY),
            ("1e308*10", f64::INFINITY),
            ("2**1024", f64::INFINITY),
            ("1e400", f64::INFINITY),
        ] {
            assert_eq!(eval(input)?, expected, "{input}");
        }
        for input in [
            "1%0",
            "0%0",
            "sqrt(-1)",
            "ln(-1)",
            "asin(2)",
            "(-8)**0.5",
            "clamp(0%0, 1, 5)",
            "min(5, 0%0)",
            "max(5, 0%0)",
        ] {
            assert!(eval(input)?.is_nan(), "{input}");
        }
        assert!(eval("round(-0)")?.is_sign_positive());
        Ok(())
    }

    #[test]
    fn formula_results_use_upstream_five_decimal_formatting() {
        assert_eq!(format_result(1. / 3.), "0.33333");
        assert_eq!(format_result(2.), "2");
        assert_eq!(format_result(1. / 8.), "0.125");
    }
}
