//! A small recursive descent calculator.

// Also bounds the recursion depth.
const MAX_INPUT: usize = 256;

/// The value of an arithmetic expression, or `None` if the input is not one.
/// A bare number or word is not an expression.
pub fn calculate(input: &str) -> Option<String> {
    if input.len() > MAX_INPUT {
        return None;
    }
    let mut parser = Parser { rest: input, operated: false };
    let value = parser.sum()?;
    (parser.operated && parser.peek().is_none()).then(|| format_number(value))
}

fn format_number(value: f64) -> String {
    // 12 significant digits hide binary noise such as 0.1 + 0.2.
    let rounded: f64 = format!("{value:.11e}").parse().unwrap_or(value);
    if rounded == 0.0 {
        "0".into()
    } else if !(1e-9..1e15).contains(&rounded.abs()) {
        format!("{rounded:e}")
    } else {
        format!("{rounded}")
    }
}

fn finite(value: f64) -> Option<f64> {
    value.is_finite().then_some(value)
}

struct Parser<'a> {
    rest: &'a str,
    /// Set once an operator or function has been applied.
    operated: bool,
}

impl<'a> Parser<'a> {
    fn peek(&mut self) -> Option<char> {
        self.rest = self.rest.trim_start();
        self.rest.chars().next()
    }

    fn eat(&mut self, c: char) -> bool {
        let found = self.peek() == Some(c);
        if found {
            self.rest = &self.rest[c.len_utf8()..];
        }
        found
    }

    fn take_while(&mut self, keep: fn(char) -> bool) -> &'a str {
        self.peek();
        let end = self.rest.find(|c| !keep(c)).unwrap_or(self.rest.len());
        let (taken, rest) = self.rest.split_at(end);
        self.rest = rest;
        taken
    }

    fn sum(&mut self) -> Option<f64> {
        let mut value = self.product()?;
        loop {
            let sign = if self.eat('+') {
                1.0
            } else if self.eat('-') {
                -1.0
            } else {
                return Some(value);
            };
            value = finite(value + sign * self.product()?)?;
            self.operated = true;
        }
    }

    fn product(&mut self) -> Option<f64> {
        let mut value = self.unary()?;
        loop {
            let op = match self.peek() {
                Some(c @ ('*' | '/' | '%')) => c,
                _ => return Some(value),
            };
            self.eat(op);
            // "15% of 80"
            let of = op == '%' && self.rest.trim_start().get(..2).is_some_and(|s| s.eq_ignore_ascii_case("of"));
            if of {
                self.rest = &self.rest.trim_start()[2..];
            }
            let right = self.unary()?;
            value = finite(match op {
                _ if of => value / 100.0 * right,
                '*' => value * right,
                _ if right == 0.0 => return None,
                '/' => value / right,
                _ => value % right,
            })?;
            self.operated = true;
        }
    }

    fn unary(&mut self) -> Option<f64> {
        if self.eat('-') {
            Some(-self.unary()?)
        } else if self.eat('+') {
            self.unary()
        } else {
            self.power()
        }
    }

    // Binds tighter than unary minus and associates to the right.
    fn power(&mut self) -> Option<f64> {
        let base = self.atom()?;
        if !self.eat('^') {
            return Some(base);
        }
        let exponent = self.unary()?;
        self.operated = true;
        finite(base.powf(exponent))
    }

    fn atom(&mut self) -> Option<f64> {
        if self.eat('(') {
            let value = self.sum()?;
            return self.eat(')').then_some(value);
        }
        if self.peek()?.is_ascii_alphabetic() {
            let name = self.take_while(|c| c.is_ascii_alphabetic());
            return self.named(&name.to_ascii_lowercase());
        }
        let digits = self.take_while(|c| c.is_ascii_digit() || c == '.');
        finite(digits.parse().ok()?)
    }

    fn named(&mut self, name: &str) -> Option<f64> {
        let function: fn(f64) -> f64 = match name {
            "pi" => return Some(std::f64::consts::PI),
            "e" => return Some(std::f64::consts::E),
            "sqrt" => f64::sqrt,
            "sin" => |x| snap(x.sin()),
            "cos" => |x| snap(x.cos()),
            "tan" => |x| snap(x.tan()),
            "ln" => f64::ln,
            "log" => f64::log10,
            "abs" => f64::abs,
            "round" => f64::round,
            _ => return None,
        };
        if !self.eat('(') {
            return None;
        }
        let argument = self.sum()?;
        self.operated = true;
        finite(function(argument)).filter(|_| self.eat(')'))
    }
}

// sin(pi) is 1.2e-16 in floating point; show 0.
fn snap(x: f64) -> f64 {
    if x.abs() < 1e-12 { 0.0 } else { x }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expressions() {
        for (input, expected) in [
            ("1+2*3", "7"),
            ("(1+2)*3", "9"),
            ("10/4", "2.5"),
            ("10 % 3", "1"),
            ("2^3^2", "512"),
            ("-2^2", "-4"),
            ("2^-1", "0.5"),
            ("2*-3", "-6"),
            ("0.1+0.2", "0.3"),
            ("15% of 80", "12"),
            ("sqrt(16)", "4"),
            ("round(2.5)+abs(-1)", "4"),
            ("log(1000)", "3"),
            ("ln(e)", "1"),
            ("sin(pi)", "0"),
            ("cos(0)", "1"),
            ("tan(0)", "0"),
            (" PI * 2 ", "6.28318530718"),
            ("10^20", "1e20"),
        ] {
            assert_eq!(calculate(input).as_deref(), Some(expected), "{input}");
        }
    }

    #[test]
    fn not_expressions() {
        for input in [
            "", "42", "-5", "(5)", "pi", "e", "chrome", "1+", "(1", "1)", "2 3", "1.2.3+1", "sqrt 4", "sqrt()", "50%", "1/0", "5%0",
            "1/(2-2)", "sqrt(-1)", "ln(0)", "10^999", "7-zip", "1+é", "5%ö",
        ] {
            assert_eq!(calculate(input), None, "{input}");
        }
    }

    #[test]
    fn hostile_input() {
        assert_eq!(calculate(&"(".repeat(100_000)), None);
        assert_eq!(calculate(&"-".repeat(100_000)), None);
        for piece in ["(", "-", "^", "2^", "sin(", "+("] {
            assert_eq!(calculate(&piece.repeat(MAX_INPUT / piece.len())), None);
        }
    }
}
