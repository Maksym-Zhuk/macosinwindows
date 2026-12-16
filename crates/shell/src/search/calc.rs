//! Arithmetic typed into the search field. Pure logic.
//!
//! `+ - * / ^ %`, brackets and a leading minus, with a point or a comma as the
//! decimal separator. `%` after a number is "per cent"; between two numbers it
//! is the remainder.

/// Longer input is not a calculation worth the recursion.
const MAX_LENGTH: usize = 120;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Token {
    Number(f64),
    Plus,
    Minus,
    Times,
    Divide,
    Power,
    Percent,
    Open,
    Close,
}

fn tokens(text: &str) -> Option<Vec<Token>> {
    let mut tokens = Vec::new();
    let mut characters = text.chars().peekable();
    while let Some(&character) = characters.peek() {
        if character.is_ascii_digit() || character == '.' || character == ',' {
            let mut number = String::new();
            while let Some(&next) = characters.peek() {
                if !(next.is_ascii_digit() || next == '.' || next == ',') {
                    break;
                }
                number.push(if next == ',' { '.' } else { next });
                characters.next();
            }
            tokens.push(Token::Number(number.parse().ok()?));
            continue;
        }
        characters.next();
        tokens.push(match character {
            '+' => Token::Plus,
            '-' | '\u{2212}' => Token::Minus,
            '*' | '\u{D7}' => Token::Times,
            '/' | '\u{F7}' | ':' => Token::Divide,
            '^' => Token::Power,
            '%' => Token::Percent,
            '(' => Token::Open,
            ')' => Token::Close,
            space if space.is_whitespace() => continue,
            _ => return None,
        });
    }
    Some(tokens)
}

struct Parser {
    tokens: Vec<Token>,
    at: usize,
    /// Something was computed, not merely written down.
    operated: bool,
}

impl Parser {
    fn peek(&self) -> Option<Token> {
        self.tokens.get(self.at).copied()
    }

    fn take(&mut self, token: Token) -> bool {
        let found = self.peek() == Some(token);
        self.at += usize::from(found);
        found
    }

    fn sum(&mut self) -> Option<f64> {
        let mut value = self.product()?;
        loop {
            if self.take(Token::Plus) {
                value += self.product()?;
            } else if self.take(Token::Minus) {
                value -= self.product()?;
            } else {
                return Some(value);
            }
            self.operated = true;
        }
    }

    fn product(&mut self) -> Option<f64> {
        let mut value = self.signed()?;
        loop {
            if self.take(Token::Times) {
                value *= self.signed()?;
            } else if self.take(Token::Divide) {
                let divisor = self.signed()?;
                value = (divisor != 0.0).then(|| value / divisor)?;
            } else if self.take(Token::Percent) {
                // Only reached when a number or a bracket follows.
                let divisor = self.signed()?;
                value = (divisor != 0.0).then(|| value % divisor)?;
            } else {
                return Some(value);
            }
            self.operated = true;
        }
    }

    fn signed(&mut self) -> Option<f64> {
        if self.take(Token::Minus) {
            return Some(-self.signed()?);
        }
        if self.take(Token::Plus) {
            return self.signed();
        }
        self.power()
    }

    fn power(&mut self) -> Option<f64> {
        let base = self.percent()?;
        if self.take(Token::Power) {
            self.operated = true;
            // Right to left, and `2^-1` is allowed.
            let exponent = self.signed()?;
            return Some(base.powf(exponent));
        }
        Some(base)
    }

    fn percent(&mut self) -> Option<f64> {
        let mut value = self.value()?;
        let followed = matches!(
            self.tokens.get(self.at + 1),
            Some(Token::Number(_) | Token::Open)
        );
        if self.peek() == Some(Token::Percent) && !followed {
            self.at += 1;
            self.operated = true;
            value /= 100.0;
        }
        Some(value)
    }

    fn value(&mut self) -> Option<f64> {
        match self.peek()? {
            Token::Number(number) => {
                self.at += 1;
                Some(number)
            }
            Token::Open => {
                self.at += 1;
                let value = self.sum()?;
                self.take(Token::Close).then_some(value)
            }
            _ => None,
        }
    }
}

/// The value of an expression; `None` when the text is not one.
pub fn evaluate(text: &str) -> Option<f64> {
    if text.len() > MAX_LENGTH {
        return None;
    }
    let mut parser = Parser {
        tokens: tokens(text)?,
        at: 0,
        operated: false,
    };
    let value = parser.sum()?;
    let complete = parser.at == parser.tokens.len();
    (complete && parser.operated && value.is_finite()).then_some(value)
}

/// A number with up to `digits` digits after the point and no trailing zeros.
pub fn format(value: f64, digits: usize) -> String {
    let text = format!("{value:.digits$}");
    let text = if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.')
    } else {
        &text
    };
    if text == "-0" {
        "0".into()
    } else {
        text.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(text: &str) -> Option<String> {
        evaluate(text).map(|value| format(value, 10))
    }

    #[test]
    fn follows_the_order_of_operations() {
        assert_eq!(answer("2+2*3").as_deref(), Some("8"));
        assert_eq!(answer("(2 + 2) * 3").as_deref(), Some("12"));
        assert_eq!(answer("2^3^2").as_deref(), Some("512"));
        assert_eq!(answer("-2^2").as_deref(), Some("-4"));
        assert_eq!(answer("10 - 4 - 3").as_deref(), Some("3"));
        assert_eq!(answer("(1,5+2)^2").as_deref(), Some("12.25"));
        assert_eq!(answer("0.1+0.2").as_deref(), Some("0.3"));
        assert_eq!(answer("7 : 2").as_deref(), Some("3.5"));
    }

    #[test]
    fn per_cent_and_remainder() {
        assert_eq!(answer("200*15%").as_deref(), Some("30"));
        assert_eq!(answer("50%").as_deref(), Some("0.5"));
        assert_eq!(answer("10%3").as_deref(), Some("1"));
    }

    #[test]
    fn other_text_is_not_a_calculation() {
        for text in [
            "",
            "5",
            "-5",
            "blender",
            "2+",
            "(2+3",
            "1/0",
            "1.2.3+1",
            "2 3",
            "notepad 2",
            "9^9^9",
        ] {
            assert_eq!(evaluate(text), None, "{text}");
        }
    }
}
