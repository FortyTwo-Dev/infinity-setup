use anyhow::{Result, bail};

/// Shell operators that require the command to run through `sh -c`.
const SHELL_OPERATORS: [&str; 7] = ["|", "&&", "||", ">", "<", ";", ">>"];

/// Split a template command into words the way a shell groups them for
/// quoting and escaping, without any expansion (ADR-0013).
///
/// Whitespace separates words; `'…'` is literal; `"…"` accepts backslash
/// escapes; a backslash outside single quotes escapes the next character.
/// Quotes are removed and adjacent segments concatenate. An unclosed quote or
/// a trailing backslash is an error.
pub fn tokenize(command: &str) -> Result<Vec<String>> {
    let mut words = Vec::new();
    let mut current = String::new();
    let mut has_word = false;
    let mut chars = command.chars();

    while let Some(c) = chars.next() {
        match c {
            '\'' => {
                has_word = true;
                loop {
                    match chars.next() {
                        Some('\'') => break,
                        Some(ch) => current.push(ch),
                        None => bail!("unclosed single quote in command: {command}"),
                    }
                }
            }
            '"' => {
                has_word = true;
                loop {
                    match chars.next() {
                        Some('"') => break,
                        Some('\\') => match chars.next() {
                            Some(ch) => current.push(ch),
                            None => bail!("unclosed double quote in command: {command}"),
                        },
                        Some(ch) => current.push(ch),
                        None => bail!("unclosed double quote in command: {command}"),
                    }
                }
            }
            '\\' => {
                has_word = true;
                match chars.next() {
                    Some(ch) => current.push(ch),
                    None => bail!("trailing backslash in command: {command}"),
                }
            }
            c if c.is_whitespace() => {
                if has_word {
                    words.push(std::mem::take(&mut current));
                    has_word = false;
                }
            }
            c => {
                has_word = true;
                current.push(c);
            }
        }
    }

    if has_word {
        words.push(current);
    }
    Ok(words)
}

/// Whether a raw template command must run through `sh -c`. The decision is
/// quote-aware: an operator inside a quoted value is literal (ADR-0013).
pub fn needs_shell(command: &str) -> bool {
    tokenize(command)
        .map(|words| {
            words
                .iter()
                .any(|word| SHELL_OPERATORS.contains(&word.as_str()))
        })
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_plain_words() {
        assert_eq!(
            tokenize("dnf install -y git").unwrap(),
            vec!["dnf", "install", "-y", "git"]
        );
    }

    #[test]
    fn collapses_extra_whitespace() {
        assert_eq!(
            tokenize("  echo   a\tb \n c  ").unwrap(),
            vec!["echo", "a", "b", "c"]
        );
    }

    #[test]
    fn groups_a_single_quoted_value() {
        assert_eq!(
            tokenize("firewall-cmd --add-rich-rule='rule family=ipv4 accept'").unwrap(),
            vec!["firewall-cmd", "--add-rich-rule=rule family=ipv4 accept"]
        );
    }

    #[test]
    fn groups_a_double_quoted_value() {
        assert_eq!(
            tokenize("cp -r \"my file\" /tmp/out").unwrap(),
            vec!["cp", "-r", "my file", "/tmp/out"]
        );
    }

    #[test]
    fn concatenates_quoted_and_unquoted_segments() {
        assert_eq!(
            tokenize("foo\"bar baz\"qux").unwrap(),
            vec!["foobar bazqux"]
        );
    }

    #[test]
    fn backslash_escapes_outside_quotes() {
        assert_eq!(tokenize("a\\ b").unwrap(), vec!["a b"]);
    }

    #[test]
    fn backslash_escapes_in_double_quotes() {
        assert_eq!(tokenize("\"a\\\"b\"").unwrap(), vec!["a\"b"]);
    }

    #[test]
    fn keeps_an_empty_quoted_argument() {
        assert_eq!(tokenize("'' x").unwrap(), vec!["", "x"]);
    }

    #[test]
    fn rejects_an_unclosed_single_quote() {
        let err = tokenize("echo 'oops").unwrap_err();
        assert!(err.to_string().contains("unclosed single quote"));
    }

    #[test]
    fn rejects_an_unclosed_double_quote() {
        let err = tokenize("echo \"oops").unwrap_err();
        assert!(err.to_string().contains("unclosed double quote"));
    }

    #[test]
    fn rejects_a_trailing_backslash() {
        let err = tokenize("echo oops\\").unwrap_err();
        assert!(err.to_string().contains("trailing backslash"));
    }

    #[test]
    fn detects_standalone_operators() {
        assert!(needs_shell("echo a | sha256sum -c -"));
        assert!(needs_shell("mkdir -p a && tar -xf a.tar -C a"));
        assert!(needs_shell("grep -q x /etc/subuid || usermod -aG x y"));
        assert!(!needs_shell("dnf install -y git"));
    }

    #[test]
    fn ignores_operators_inside_quotes() {
        assert!(!needs_shell("echo 'a | b'"));
        assert!(!needs_shell(
            "firewall-cmd --add-rich-rule='rule source address=10.0.0.0/8 accept'"
        ));
    }

    #[test]
    fn an_unclosed_quote_is_not_a_shell_command() {
        assert!(!needs_shell("echo 'oops"));
    }
}
