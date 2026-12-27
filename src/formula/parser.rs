use super::{Binary, Formula};
use anyhow::{Context, Result, ensure};

// Comparisons and logical operators share a level. Power and bitwise operations
// are left-associative at the same level. Match two-character tokens first.
const OPERATORS: &[(&str, u8, Binary)] = &[
    ("**", 5, f64::powf),
    ("<<", 5, |x, y| (x as i64).wrapping_shl(y as u32) as f64),
    (">>", 5, |x, y| (x as i64).wrapping_shr(y as u32) as f64),
    ("<>", 2, |x, y| f64::from(x != y)),
    ("<=", 2, |x, y| f64::from(x <= y)),
    (">=", 2, |x, y| f64::from(x >= y)),
    ("&&", 2, |x, y| f64::from(x != 0. && y != 0.)),
    ("||", 2, |x, y| f64::from(x != 0. || y != 0.)),
    ("=", 2, |x, y| f64::from(x == y)),
    ("<", 2, |x, y| f64::from(x < y)),
    (">", 2, |x, y| f64::from(x > y)),
    ("+", 3, |x, y| x + y),
    ("-", 3, |x, y| x - y),
    ("*", 4, |x, y| x * y),
    ("/", 4, |x, y| x / y),
    ("%", 4, |x, y| x % y),
    ("^", 5, |x, y| ((x as i64) ^ (y as i64)) as f64),
    ("&", 5, |x, y| ((x as i64) & (y as i64)) as f64),
    ("|", 5, |x, y| ((x as i64) | (y as i64)) as f64),
];

pub fn parse(input: &str) -> Result<Formula> {
    let mut parser = Parser {
        rest: input,
        nodes: 0,
    };
    let formula = parser.expr(1, 0)?;
    ensure!(
        parser.rest.trim().is_empty(),
        "unexpected formula suffix: {}",
        parser.rest
    );
    Ok(formula)
}

struct Parser<'a> {
    rest: &'a str,
    nodes: u16,
}

impl Parser<'_> {
    fn take(&mut self, symbol: char) -> bool {
        self.rest = self.rest.trim_start();
        if let Some(rest) = self.rest.strip_prefix(symbol) {
            self.rest = rest;
            true
        } else {
            false
        }
    }

    fn expr(&mut self, min: u8, depth: u8) -> Result<Formula> {
        self.nodes += 1;
        ensure!(depth < 48 && self.nodes <= 256, "formula too complex");
        let mut lhs = if self.take('(') {
            let inner = self.expr(1, depth + 1)?;
            ensure!(self.take(')'), "missing ')'");
            inner
        } else if self.take('-') {
            Formula::Unary(|x| -x, Box::new(self.expr(6, depth + 1)?))
        } else if self.take('+') {
            self.expr(6, depth + 1)?
        } else if self.take('~') {
            Formula::Unary(|x| (!(x as i64)) as f64, Box::new(self.expr(6, depth + 1)?))
        } else if self.rest.starts_with(|c: char| c.is_ascii_digit()) {
            Formula::Constant(self.literal()?)
        } else {
            self.name(depth)?
        };
        loop {
            self.rest = self.rest.trim_start();
            if min == 1 && self.take('?') {
                let yes = self.expr(1, depth + 1)?;
                ensure!(self.take(':'), "expected ':' in conditional");
                let no = self.expr(1, depth + 1)?;
                return Ok(Formula::Select(Box::new(lhs), Box::new(yes), Box::new(no)));
            }
            let Some(&(token, precedence, op)) = OPERATORS
                .iter()
                .find(|(token, _, _)| self.rest.starts_with(token))
            else {
                break;
            };
            if precedence < min {
                break;
            }
            self.rest = &self.rest[token.len()..];
            let rhs = self.expr(precedence + 1, depth + 1)?;
            lhs = Formula::Binary(op, Box::new(lhs), Box::new(rhs));
        }
        Ok(lhs)
    }

    fn name(&mut self, depth: u8) -> Result<Formula> {
        let end = self
            .rest
            .find(|c: char| c.is_whitespace() || c.is_control() || "-+/*~()<>%,?:=&|^".contains(c))
            .unwrap_or(self.rest.len());
        ensure!(end > 0, "expected number or measure near '{}'", self.rest);
        let name = self.rest[..end].to_ascii_lowercase();
        self.rest = &self.rest[end..];
        if !self.take('(') {
            return Ok(Formula::named(name));
        }
        let mut args = vec![self.expr(1, depth + 1)?];
        while self.take(',') {
            ensure!(args.len() < 3, "too many arguments for {name}");
            args.push(self.expr(1, depth + 1)?);
        }
        ensure!(self.take(')'), "missing ')' after {name}");
        Formula::call(&name, args)
    }

    fn literal(&mut self) -> Result<f64> {
        for (prefix, base) in [("0b", 2), ("0o", 8), ("0x", 16)] {
            if let Some(suffix) = self.rest.strip_prefix(prefix) {
                let n = suffix
                    .find(|c: char| !c.is_digit(base))
                    .unwrap_or(suffix.len());
                self.rest = &suffix[n..];
                return Ok(u64::from_str_radix(&suffix[..n], base)? as f64);
            }
        }
        let end = self
            .rest
            .find(|c: char| !c.is_ascii_digit() && c != '.')
            .unwrap_or(self.rest.len());
        let (token, rest) = self.rest.split_at(end);
        self.rest = rest;
        token.parse::<f64>().context("invalid numeric literal")
    }
}
