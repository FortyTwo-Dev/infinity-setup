use anyhow::{Context, Result};

/// Parse a single line as a `# @key: value` directive.
///
/// Returns `Ok(None)` for lines that are not directives (anything that does
/// not start with `# @`), and an error for a line that looks like a directive
/// but is malformed (missing `:`).
pub fn parse(line: &str) -> Result<Option<(&str, &str)>> {
    let trimmed = line.trim();
    if !trimmed.starts_with("# @") {
        return Ok(None);
    }

    let body = trimmed
        .trim_start_matches('#')
        .trim()
        .trim_start_matches('@');
    let (key, value) = body
        .split_once(':')
        .context("directive must be in the format '@key: value'")?;

    Ok(Some((key.trim(), value.trim())))
}

/// Whether a whitespace-separated requirements value contains `require`.
pub fn requires_contains(value: &str, require: &str) -> bool {
    value.split_whitespace().any(|r| r == require)
}

/// Parse a whitespace-separated exit-code value into integers. Invalid entries
/// are dropped.
pub fn parse_exit_codes(value: &str) -> Vec<i32> {
    value
        .split_whitespace()
        .filter_map(|c| c.parse().ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_directive() {
        assert_eq!(
            parse("# @module: packages").unwrap(),
            Some(("module", "packages"))
        );
    }

    #[test]
    fn trims_whitespace() {
        assert_eq!(parse("   # @key: value  ").unwrap(), Some(("key", "value")));
    }

    #[test]
    fn ignores_non_directives() {
        assert_eq!(parse("#!/usr/bin/env bash").unwrap(), None);
        assert_eq!(parse("dnf install").unwrap(), None);
        assert_eq!(parse("# plain comment").unwrap(), None);
    }

    #[test]
    fn errors_on_missing_colon() {
        assert!(parse("# @missing-colon").is_err());
    }

    #[test]
    fn detects_required_token() {
        assert!(requires_contains("sudo network", "sudo"));
        assert!(!requires_contains("network", "sudo"));
    }

    #[test]
    fn parses_exit_codes() {
        assert_eq!(parse_exit_codes("0 100 xyz"), vec![0, 100]);
        assert!(parse_exit_codes("").is_empty());
    }
}
