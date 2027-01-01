use super::{Binary, Formula};
use anyhow::{Result, bail, ensure};

// Comparisons and logical operators share a level. Power and bitwise operations
// are left-associative at the same level. Match two-character tokens first.
const OPERATORS: &[(&str, u8, Binary)] = &[
    ("**", 5, |x, y| Ok(x.powf(y))),
    ("<<", 5, |x, y| Ok((x as i64).wrapping_shl(y as u32) as f64)),
    (">>", 5, |x, y| Ok((x as i64).wrapping_shr(y as u32) as f64)),
    ("<>", 2, |x, y| Ok(f64::from(x != y))),
    ("<=", 2, |x, y| Ok(f64::from(x <= y))),
    (">=", 2, |x, y| Ok(f64::from(x >= y))),
    ("&&", 2, |x, y| Ok(f64::from(x != 0. && y != 0.))),
    ("||", 2, |x, y| Ok(f64::from(x != 0. || y != 0.))),
    ("=", 2, |x, y| Ok(f64::from(x == y))),
    ("<", 2, |x, y| Ok(f64::from(x < y))),
    (">", 2, |x, y| Ok(f64::from(x > y))),
    ("+", 3, |x, y| Ok(x + y)),
    ("-", 3, |x, y| Ok(x - y)),
    ("*", 4, |x, y| Ok(x * y)),
    ("/", 4, |x, y| {
        if y == 0. {
            bail!("Division by 0")
        } else {
            Ok(x / y)
        }
    }),
    ("%", 4, |x, y| Ok(x % y)),
    ("^", 5, |x, y| Ok(((x as i64) ^ (y as i64)) as f64)),
    ("&", 5, |x, y| Ok(((x as i64) & (y as i64)) as f64)),
    ("|", 5, |x, y| Ok(((x as i64) | (y as i64)) as f64)),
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
        use std::ffi::{CString, c_char};
        unsafe extern "C" {
            fn strtod(s: *const c_char, end: *mut *mut c_char) -> f64;
            fn strtoll(s: *const c_char, end: *mut *mut c_char, base: i32) -> i64;
        }

        let (prefix, radix) = match self.rest.as_bytes() {
            [b'0', b'x', ..] => (0, 16),
            [b'0', b'o', ..] => (2, 8),
            [b'0', b'b', ..] => (2, 2),
            _ => (0, 0),
        };
        let digits = &self.rest[prefix..];
        let limit = digits.find(|c: char| !c.is_ascii()).unwrap_or(digits.len());
        let text = CString::new(&digits[..limit])?;
        let start = text.as_ptr();
        let mut end = std::ptr::null_mut();
        // SAFETY: both conversions read a NUL-terminated ASCII buffer and return an end pointer into it.
        let (value, consumed) = unsafe {
            let value = if radix == 0 {
                strtod(start, &mut end)
            } else {
                strtoll(start, &mut end, radix) as f64
            };
            (value, end.offset_from(start) as usize)
        };
        ensure!(prefix + consumed > 0, "invalid numeric literal");
        self.rest = &digits[consumed..];
        Ok(value)
    }
}
