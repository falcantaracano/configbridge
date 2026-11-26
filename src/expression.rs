//! `${...}` expression parser.
//!
//! Documented syntax (SmallRye Config 3.17.2 / Quarkus guide):
//! - `${key}`
//! - `${key:default}`       (the default may itself contain expressions)
//! - `${a.b${c}}`           (composed expressions: the inner one is resolved first)
//! - `${a}${b}`             (several expressions in one value)
//!
//! Behavior verified against SmallRye Config 3.17.2 (`io.smallrye.common.expression` with the
//! options LENIENT_SYNTAX, NO_TRIM, NO_SMART_BRACES, DOUBLE_COLON):
//! - `$$` produces a literal `$` (`$${x}` -> `${x}`); a lone `$` (`$`, `$x`, `$}`) is literal.
//! - Lenient syntax: an unclosed expression (`${x`, `${x:def`) is closed at the end of the text.
//! - The key is not trimmed (`${ x }` looks up the key `" x "`) and cannot be empty (`${}`, `${:x}`).
//!
//! The `\$` -> `$$` conversion (MicroProfile Config escape) is done by `Config::expand_value` before
//! calling this parser.
//!
//! `${handler::value}` (secret keys): if `::` follows the key, the parser (like `DOUBLE_COLON` of
//! smallrye-common-expression) re-reads the *whole* expression as the key, without splitting off a
//! default (`${h::a:b}` -> key `h::a:b`). Which handler applies is decided on evaluation
//! (`Config::eval_nodes`).

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Node {
    Text(String),
    Expr {
        key: Vec<Node>,
        default: Option<Vec<Node>>,
    },
}

pub(crate) fn parse(input: &str) -> Result<Vec<Node>, String> {
    let mut p = Parser {
        chars: input.chars().collect(),
        pos: 0,
    };
    p.seq(&[])
}

struct Parser {
    chars: Vec<char>,
    pos: usize,
}

impl Parser {
    fn peek(&self, off: usize) -> Option<char> {
        self.chars.get(self.pos + off).copied()
    }

    fn seq(&mut self, terminators: &[char]) -> Result<Vec<Node>, String> {
        let mut nodes = Vec::new();
        let mut text = String::new();
        while let Some(c) = self.peek(0) {
            if c == '$' && self.peek(1) == Some('$') {
                // `$$` = literal `$`.
                text.push('$');
                self.pos += 2;
                continue;
            }
            if c == '$' && self.peek(1) == Some('{') {
                if !text.is_empty() {
                    nodes.push(Node::Text(std::mem::take(&mut text)));
                }
                self.pos += 2;
                nodes.push(self.expr()?);
                continue;
            }
            if terminators.contains(&c) {
                break;
            }
            text.push(c);
            self.pos += 1;
        }
        if !text.is_empty() {
            nodes.push(Node::Text(text));
        }
        Ok(nodes)
    }

    fn expr(&mut self) -> Result<Node, String> {
        let start = self.pos;
        let mut key = self.seq(&[':', '}'])?;
        if self.peek(0) == Some(':') && self.peek(1) == Some(':') {
            // Secret keys handler: the whole expression is the key (no default).
            self.pos = start;
            key = self.seq(&['}'])?;
            if self.peek(0) == Some('}') {
                self.pos += 1;
            }
            return Ok(Node::Expr { key, default: None });
        }
        if key.is_empty() {
            return Err("the expression key cannot be empty".into());
        }
        match self.peek(0) {
            Some('}') => {
                self.pos += 1;
                Ok(Node::Expr { key, default: None })
            }
            // Lenient syntax: unclosed at the end of the text.
            None => Ok(Node::Expr { key, default: None }),
            Some(':') => {
                self.pos += 1;
                let default = self.seq(&['}'])?;
                if self.peek(0) == Some('}') {
                    self.pos += 1;
                }
                Ok(Node::Expr {
                    key,
                    default: Some(default),
                })
            }
            _ => unreachable!("seq only ends at a colon, a closing brace or the end of text"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(s: &str) -> Node {
        Node::Text(s.to_string())
    }

    #[test]
    fn plain_text_and_lone_dollar() {
        assert_eq!(parse("abc $ } {x}").unwrap(), vec![t("abc $ } {x}")]);
        assert_eq!(parse("").unwrap(), vec![]);
    }

    #[test]
    fn double_dollar_is_literal() {
        assert_eq!(parse("a$$b").unwrap(), vec![t("a$b")]);
        assert_eq!(parse("$${x}").unwrap(), vec![t("${x}")]);
        assert_eq!(parse("$$$${x}").unwrap(), vec![t("$${x}")]);
    }

    #[test]
    fn simple_and_default() {
        assert_eq!(
            parse("https://${remote.host}/").unwrap(),
            vec![
                t("https://"),
                Node::Expr {
                    key: vec![t("remote.host")],
                    default: None
                },
                t("/")
            ]
        );
        assert_eq!(
            parse("${a:b:c}").unwrap(),
            vec![Node::Expr {
                key: vec![t("a")],
                default: Some(vec![t("b:c")])
            }]
        );
    }

    #[test]
    fn nested() {
        assert_eq!(
            parse("${HOST:${remote.host}}").unwrap(),
            vec![Node::Expr {
                key: vec![t("HOST")],
                default: Some(vec![Node::Expr {
                    key: vec![t("remote.host")],
                    default: None
                }])
            }]
        );
        assert_eq!(
            parse("${my.prop${compose}}").unwrap(),
            vec![Node::Expr {
                key: vec![
                    t("my.prop"),
                    Node::Expr {
                        key: vec![t("compose")],
                        default: None
                    }
                ],
                default: None
            }]
        );
    }

    #[test]
    fn lenient_syntax_and_errors() {
        // Verified against SmallRye 3.17.2: unclosed is closed at the end; an empty key is an error.
        assert_eq!(
            parse("${abc").unwrap(),
            vec![Node::Expr {
                key: vec![t("abc")],
                default: None
            }]
        );
        assert_eq!(
            parse("${a:def").unwrap(),
            vec![Node::Expr {
                key: vec![t("a")],
                default: Some(vec![t("def")])
            }]
        );
        assert!(parse("x${").is_err());
        assert!(parse("${}").is_err());
        assert!(parse("${:x}").is_err());
    }

    #[test]
    fn handler_whole_expression_is_key() {
        assert_eq!(
            parse("${rev::abc}").unwrap(),
            vec![Node::Expr {
                key: vec![t("rev::abc")],
                default: None
            }]
        );
        // Later lone `:` are part of the key, there is no default.
        assert_eq!(
            parse("${h::v:def}").unwrap(),
            vec![Node::Expr {
                key: vec![t("h::v:def")],
                default: None
            }]
        );
    }
}
