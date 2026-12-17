//! Tokenizer. Python-style significant indentation: a block is opened by a
//! trailing `:` plus an increase in leading spaces, and closed by a decrease.

use crate::error::{LogoError, Result};

#[derive(Clone, Debug, PartialEq)]
pub enum Tok {
    Number(f64),
    Bool(bool),
    Str(String),
    Name(String),
    // keywords
    Proc,
    Func,
    Return,
    Repeat,
    For,
    If,
    Elif,
    Else,
    While,
    Break,
    Continue,
    Record,
    And,
    Or,
    Not,
    // symbols
    Plus,
    Minus,
    Star,
    Slash,
    Caret,
    LParen,
    RParen,
    Comma,
    Colon,
    Assign,
    EqEq,
    Ne,
    Le,
    Ge,
    Lt,
    Gt,
    // layout
    Newline,
    Indent,
    Dedent,
    Eof,
}

impl Tok {
    /// A short human description, used in error messages.
    pub fn describe(&self) -> String {
        match self {
            Tok::Number(n) => format!("the number {}", crate::fmt::format_number(*n)),
            Tok::Bool(true) => "'True'".into(),
            Tok::Bool(false) => "'False'".into(),
            Tok::Str(s) => format!("the text \"{s}\""),
            Tok::Name(n) => format!("'{n}'"),
            Tok::Proc => "'proc'".into(),
            Tok::Func => "'func'".into(),
            Tok::Return => "'return'".into(),
            Tok::Repeat => "'repeat'".into(),
            Tok::For => "'for'".into(),
            Tok::If => "'if'".into(),
            Tok::Elif => "'elif'".into(),
            Tok::Else => "'else'".into(),
            Tok::While => "'while'".into(),
            Tok::Break => "'break'".into(),
            Tok::Continue => "'continue'".into(),
            Tok::Record => "'record'".into(),
            Tok::And => "'and'".into(),
            Tok::Or => "'or'".into(),
            Tok::Not => "'not'".into(),
            Tok::Plus => "'+'".into(),
            Tok::Minus => "'-'".into(),
            Tok::Star => "'*'".into(),
            Tok::Slash => "'/'".into(),
            Tok::Caret => "'^'".into(),
            Tok::LParen => "'('".into(),
            Tok::RParen => "')'".into(),
            Tok::Comma => "','".into(),
            Tok::Colon => "':'".into(),
            Tok::Assign => "'='".into(),
            Tok::EqEq => "'=='".into(),
            Tok::Ne => "'!='".into(),
            Tok::Le => "'<='".into(),
            Tok::Ge => "'>='".into(),
            Tok::Lt => "'<'".into(),
            Tok::Gt => "'>'".into(),
            Tok::Newline => "the end of the line".into(),
            Tok::Indent => "extra indentation".into(),
            Tok::Dedent => "the end of an indented block".into(),
            Tok::Eof => "the end of the program".into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Token {
    pub tok: Tok,
    pub line: usize,
}

fn keyword(word: &str) -> Option<Tok> {
    Some(match word {
        "True" => Tok::Bool(true),
        "False" => Tok::Bool(false),
        "proc" => Tok::Proc,
        "func" => Tok::Func,
        "return" => Tok::Return,
        "repeat" => Tok::Repeat,
        "for" => Tok::For,
        "if" => Tok::If,
        "elif" => Tok::Elif,
        "else" => Tok::Else,
        "while" => Tok::While,
        "break" => Tok::Break,
        "continue" => Tok::Continue,
        "record" => Tok::Record,
        "and" => Tok::And,
        "or" => Tok::Or,
        "not" => Tok::Not,
        _ => return None,
    })
}

/// Removes a trailing `# comment`, ignoring `#` inside a "string".
fn strip_comment(line: &str) -> &str {
    let mut in_string = false;
    for (i, ch) in line.char_indices() {
        match ch {
            '"' => in_string = !in_string,
            '#' if !in_string => return &line[..i],
            _ => {}
        }
    }
    line
}

pub fn tokenize(source: &str) -> Result<Vec<Token>> {
    let mut tokens = Vec::new();
    let mut indent_stack: Vec<usize> = vec![0];
    // Some editors put an invisible "byte order mark" at the start of a file.
    let source = source.strip_prefix('\u{feff}').unwrap_or(source);
    let lines: Vec<&str> = source.split('\n').collect();
    let last_line = lines.len(); // always >= 1

    for (idx, raw_line) in lines.iter().enumerate() {
        let lineno = idx + 1;

        let line = strip_comment(raw_line);
        let stripped = line.trim();
        if stripped.is_empty() {
            continue; // blank or comment-only: doesn't affect indentation
        }

        // Only the indentation must be plain spaces (a tab inside a comment or a string is fine).
        let leading = line.chars().take_while(|c| c.is_whitespace());
        for c in leading {
            if c == '\t' {
                return Err(LogoError::new(
                    "tab characters are not allowed for indentation; use spaces",
                    lineno,
                ));
            } else if c != ' ' {
                return Err(LogoError::new(
                    "this line is indented with a special space character (maybe from pasted \
                     text); indent with normal spaces",
                    lineno,
                ));
            }
        }

        let indent = line.chars().take_while(|&c| c == ' ').count();
        if indent > *indent_stack.last().unwrap() {
            indent_stack.push(indent);
            tokens.push(Token {
                tok: Tok::Indent,
                line: lineno,
            });
        } else {
            while indent < *indent_stack.last().unwrap() {
                indent_stack.pop();
                tokens.push(Token {
                    tok: Tok::Dedent,
                    line: lineno,
                });
            }
            if indent != *indent_stack.last().unwrap() {
                return Err(LogoError::new("inconsistent indentation", lineno));
            }
        }

        tokenize_line(stripped, lineno, &mut tokens)?;
        tokens.push(Token {
            tok: Tok::Newline,
            line: lineno,
        });
    }

    while indent_stack.len() > 1 {
        indent_stack.pop();
        tokens.push(Token {
            tok: Tok::Dedent,
            line: last_line,
        });
    }
    tokens.push(Token {
        tok: Tok::Eof,
        line: last_line,
    });
    Ok(tokens)
}

fn tokenize_line(text: &str, lineno: usize, out: &mut Vec<Token>) -> Result<()> {
    let chars: Vec<char> = text.chars().collect();
    let n = chars.len();
    let mut i = 0;
    let push = |out: &mut Vec<Token>, tok: Tok| out.push(Token { tok, line: lineno });

    while i < n {
        let ch = chars[i];

        if ch.is_whitespace() {
            i += 1;
            continue;
        }

        if ch == '"' {
            let mut j = i + 1;
            while j < n && chars[j] != '"' {
                j += 1;
            }
            if j >= n {
                return Err(LogoError::new("unterminated string literal", lineno));
            }
            push(out, Tok::Str(chars[i + 1..j].iter().collect()));
            i = j + 1;
            continue;
        }

        if ch.is_ascii_digit() || (ch == '.' && i + 1 < n && chars[i + 1].is_ascii_digit()) {
            let mut j = i;
            let mut seen_dot = false;
            while j < n && (chars[j].is_ascii_digit() || (chars[j] == '.' && !seen_dot)) {
                if chars[j] == '.' {
                    seen_dot = true;
                }
                j += 1;
            }
            let text: String = chars[i..j].iter().collect();
            let value: f64 = text
                .parse()
                .map_err(|_| LogoError::new(format!("bad number '{text}'"), lineno))?;
            if !value.is_finite() {
                return Err(LogoError::new(
                    format!("the number '{text}' is too large"),
                    lineno,
                ));
            }
            push(out, Tok::Number(value));
            i = j;
            continue;
        }

        if ch.is_alphabetic() || ch == '_' {
            let mut j = i;
            while j < n && (chars[j].is_alphanumeric() || chars[j] == '_') {
                j += 1;
            }
            let word: String = chars[i..j].iter().collect();
            push(out, keyword(&word).unwrap_or(Tok::Name(word)));
            i = j;
            continue;
        }

        let next = chars.get(i + 1).copied();
        let (tok, len) = match (ch, next) {
            ('*', Some('*')) => (Tok::Caret, 2), // ** is an alias for ^
            ('=', Some('=')) => (Tok::EqEq, 2),
            ('!', Some('=')) => (Tok::Ne, 2),
            ('<', Some('=')) => (Tok::Le, 2),
            ('>', Some('=')) => (Tok::Ge, 2),
            ('+', _) => (Tok::Plus, 1),
            ('-', _) => (Tok::Minus, 1),
            ('*', _) => (Tok::Star, 1),
            ('/', _) => (Tok::Slash, 1),
            ('^', _) => (Tok::Caret, 1),
            ('(', _) => (Tok::LParen, 1),
            (')', _) => (Tok::RParen, 1),
            (',', _) => (Tok::Comma, 1),
            (':', _) => (Tok::Colon, 1),
            ('=', _) => (Tok::Assign, 1),
            ('<', _) => (Tok::Lt, 1),
            ('>', _) => (Tok::Gt, 1),
            _ => {
                return Err(LogoError::new(
                    format!("unexpected character '{ch}'"),
                    lineno,
                ));
            }
        };
        push(out, tok);
        i += len;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(src: &str) -> Vec<Tok> {
        tokenize(src).unwrap().into_iter().map(|t| t.tok).collect()
    }

    #[test]
    fn simple_line() {
        assert_eq!(
            kinds("fd 100"),
            vec![
                Tok::Name("fd".into()),
                Tok::Number(100.0),
                Tok::Newline,
                Tok::Eof
            ]
        );
    }

    #[test]
    fn indentation_produces_indent_and_dedent() {
        let k = kinds("repeat 4:\n  fd 10\nrt 90\n");
        assert_eq!(k.iter().filter(|t| **t == Tok::Indent).count(), 1);
        assert_eq!(k.iter().filter(|t| **t == Tok::Dedent).count(), 1);
    }

    #[test]
    fn dedent_at_end_of_file() {
        let k = kinds("repeat 2:\n  repeat 2:\n    fd 1");
        assert_eq!(k.iter().filter(|t| **t == Tok::Dedent).count(), 2);
        assert_eq!(*k.last().unwrap(), Tok::Eof);
    }

    #[test]
    fn comments_and_blank_lines_are_ignored() {
        assert_eq!(
            kinds("# hi\n\n   # indented comment\nfd 1 # trailing"),
            kinds("fd 1")
        );
        // '#' inside a string is not a comment
        assert_eq!(kinds("print \"a # b\"")[1], Tok::Str("a # b".into()));
    }

    #[test]
    fn numbers() {
        assert_eq!(kinds(".5")[0], Tok::Number(0.5));
        assert_eq!(kinds("3.25")[0], Tok::Number(3.25));
        assert_eq!(kinds("12.")[0], Tok::Number(12.0));
    }

    #[test]
    fn power_aliases_and_comparisons() {
        assert_eq!(kinds("2 ** 3")[1], Tok::Caret);
        assert_eq!(kinds("2 ^ 3")[1], Tok::Caret);
        assert_eq!(kinds("a <= b")[1], Tok::Le);
        assert_eq!(kinds("a != b")[1], Tok::Ne);
        assert_eq!(kinds("a == b")[1], Tok::EqEq);
    }

    #[test]
    fn boolean_literals_and_operators() {
        assert_eq!(
            kinds("True and not False or true"),
            vec![
                Tok::Bool(true),
                Tok::And,
                Tok::Not,
                Tok::Bool(false),
                Tok::Or,
                Tok::Name("true".into()),
                Tok::Newline,
                Tok::Eof,
            ]
        );
    }

    #[test]
    fn only_indentation_must_be_spaces() {
        // a tab in a comment, in a string, or between words is harmless
        assert_eq!(kinds("fd 1 # a\tb"), kinds("fd 1"));
        assert_eq!(kinds("print \"a\tb\"")[1], Tok::Str("a\tb".into()));
        assert_eq!(kinds("fd\t1"), kinds("fd 1"));
        assert_eq!(kinds("# only a comment\twith a tab\nfd 1"), kinds("fd 1"));
        // ...but not in the indentation
        let e = tokenize("repeat 2:\n\tfd 1").unwrap_err();
        assert_eq!(e.line, 2);
        assert!(e.message.contains("tab"), "{}", e.message);
        let e = tokenize("repeat 2:\n\u{a0}\u{a0}fd 1").unwrap_err();
        assert_eq!(e.line, 2);
        assert!(e.message.contains("special space"), "{}", e.message);
        // a line with nothing but odd spaces is just blank
        assert_eq!(kinds("fd 1\n\u{a0}\nfd 2").len(), kinds("fd 1\nfd 2").len());
    }

    #[test]
    fn a_byte_order_mark_and_windows_line_ends_are_ignored() {
        assert_eq!(kinds("\u{feff}fd 1"), kinds("fd 1"));
        assert_eq!(
            kinds("repeat 2:\r\n  fd 1\r\nrt 90\r\n"),
            kinds("repeat 2:\n  fd 1\nrt 90\n")
        );
    }

    #[test]
    fn errors() {
        assert!(tokenize("\tfd 1").is_err());
        assert!(tokenize("print \"oops").is_err());
        assert!(tokenize("fd 1 @").is_err());
        let e = tokenize("repeat 2:\n    fd 1\n  fd 2").unwrap_err();
        assert_eq!(e.line, 3);
        assert!(e.message.contains("indentation"));
    }
}
