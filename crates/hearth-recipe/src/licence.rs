//! Licence expressions, by their syntax alone: the identifiers of SPDX grow with time, and a
//! console must not refuse a recipe for one it does not know.

/// An SPDX licence expression.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Licence {
    expression: String,
    /// The licences it names, each time it does.
    names: usize,
}

impl Licence {
    /// `None` when `expression` does not have the syntax of SPDX.
    pub(crate) fn parse(expression: &str) -> Option<Self> {
        let spaced = expression.replace('(', " ( ").replace(')', " ) ");
        let mut names = 0;
        let mut open = 0usize;
        let mut expected = Expected::Licence;
        for word in spaced.split(' ').filter(|word| !word.is_empty()) {
            expected = match (expected, word) {
                (Expected::Licence, "(") => {
                    open += 1;
                    Expected::Licence
                }
                (Expected::Licence, name) if is_name(name) => {
                    names += 1;
                    Expected::Operator { exception: true }
                }
                (Expected::Exception, name) if is_name(name) => {
                    Expected::Operator { exception: false }
                }
                (Expected::Operator { .. }, "AND" | "OR") => Expected::Licence,
                (Expected::Operator { exception: true }, "WITH") => Expected::Exception,
                (Expected::Operator { .. }, ")") => {
                    open = open.checked_sub(1)?;
                    Expected::Operator { exception: false }
                }
                _ => return None,
            };
        }
        let ended = open == 0 && matches!(expected, Expected::Operator { .. });
        ended.then(|| Self {
            expression: expression.to_owned(),
            names,
        })
    }

    pub fn as_str(&self) -> &str {
        &self.expression
    }

    /// Whether it names more than one licence, choices included.
    pub fn is_several(&self) -> bool {
        self.names > 1
    }
}

/// What comes next in an expression.
enum Expected {
    Licence,
    Exception,
    Operator { exception: bool },
}

fn is_name(word: &str) -> bool {
    let of_document = word.strip_prefix("DocumentRef-").and_then(|reference| {
        let (document, licence) = reference.split_once(':')?;
        Some(is_plain(document) && licence.strip_prefix("LicenseRef-").is_some_and(is_plain))
    });
    of_document.unwrap_or_else(|| {
        !matches!(word, "AND" | "OR" | "WITH") && is_plain(word.strip_suffix('+').unwrap_or(word))
    })
}

fn is_plain(name: &str) -> bool {
    name.split('-').all(|part| {
        !part.is_empty()
            && part
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'.')
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expressions_have_the_syntax_of_spdx() {
        for (expression, several) in [
            ("GPL-3.0-or-later", false),
            ("GPL-2.0+", false),
            ("DocumentRef-a:LicenseRef-b", false),
            ("Apache-2.0 WITH LLVM-exception", false),
            ("MIT AND (Zlib OR LicenseRef-Example)", true),
            ("(MIT OR Apache-2.0) AND BSD-3-Clause", true),
        ] {
            let licence = Licence::parse(expression);
            assert_eq!(
                licence.map(|l| l.is_several()),
                Some(several),
                "{expression}"
            );
        }
        for expression in [
            "",
            "AND",
            "MIT Zlib",
            "MIT AND",
            "(MIT",
            "MIT)",
            "()",
            "MIT WITH a WITH b",
            "(MIT) WITH a",
            "MIT/Zlib",
            "MIT:Zlib",
            "MIT\nAND Zlib",
            "GPL v3",
            "-",
        ] {
            assert_eq!(Licence::parse(expression), None, "{expression:?}");
        }
    }
}
