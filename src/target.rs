use std::path::PathBuf;
use std::process::Command;

use anyhow::{Context, Result, anyhow, bail};

/// One account targeted by `target_user` (ADR-0012), resolved through the
/// host's NSS.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TargetUser {
    pub name: String,
    pub uid: u32,
    pub home: PathBuf,
}

impl TargetUser {
    /// Resolve an account by name with `getent passwd`, so the lookup follows
    /// NSS (LDAP, sssd) instead of reading `/etc/passwd` directly. The name is
    /// validated and the operand is passed after `--`, so a value starting
    /// with `-` cannot become a `getent` option.
    pub fn resolve(name: &str) -> Result<Self> {
        validate_name(name)?;
        let output = Command::new("getent")
            .args(["passwd", "--", name])
            .output()
            .with_context(|| format!("running `getent passwd -- {name}`"))?;
        if !output.status.success() {
            bail!("unknown user: {name}");
        }
        let stdout = String::from_utf8(output.stdout).context("getent produced invalid UTF-8")?;
        let line = stdout
            .lines()
            .next()
            .ok_or_else(|| anyhow!("getent returned no line for `{name}`"))?;
        let user = parse_passwd_line(line)?;
        if user.name != name {
            bail!("getent returned `{}` for `{name}`", user.name);
        }
        Ok(user)
    }

    /// The `runuser -u <name> -- env XDG_RUNTIME_DIR=… DBUS_SESSION_BUS_ADDRESS=…`
    /// prefix that enters this account's session (ADR-0012).
    pub fn runuser_prefix(&self) -> Vec<String> {
        vec![
            "runuser".to_string(),
            "-u".to_string(),
            self.name.clone(),
            "--".to_string(),
            "env".to_string(),
            "-C".to_string(),
            self.home.display().to_string(),
            format!("XDG_RUNTIME_DIR=/run/user/{}", self.uid),
            format!(
                "DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/{}/bus",
                self.uid
            ),
            format!("HOME={}", self.home.display()),
        ]
    }
}

/// Reject a target name that could change the meaning of the `getent` command
/// line or cannot be a login.
pub fn validate_name(name: &str) -> Result<()> {
    if name.is_empty()
        || name.starts_with('-')
        || name
            .chars()
            .any(|c| c == ':' || c == '/' || c == '\\' || c.is_whitespace() || c.is_control())
    {
        bail!("invalid target user: `{name}`");
    }
    Ok(())
}

/// Parse one `passwd` line (`name:passwd:uid:gid:gecos:home:shell`).
fn parse_passwd_line(line: &str) -> Result<TargetUser> {
    let fields: Vec<&str> = line.split(':').collect();
    if fields.len() != 7 || fields[0].is_empty() {
        bail!("malformed passwd line: {line}");
    }
    let name = fields[0];
    let uid: u32 = fields[2]
        .parse()
        .with_context(|| format!("invalid uid for `{name}`: {}", fields[2]))?;
    let home = fields[5];
    if home.is_empty() {
        bail!("account `{name}` has no home directory");
    }
    if !home.starts_with('/') {
        bail!("account `{name}` has a non-absolute home: {home}");
    }
    Ok(TargetUser {
        name: name.to_string(),
        uid,
        home: PathBuf::from(home),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_a_passwd_line() {
        let user =
            parse_passwd_line("appmgr:x:1500:1500:App manager:/home/appmgr:/bin/bash").unwrap();
        assert_eq!(user.name, "appmgr");
        assert_eq!(user.uid, 1500);
        assert_eq!(user.home, PathBuf::from("/home/appmgr"));
    }

    #[test]
    fn rejects_a_short_line() {
        assert!(parse_passwd_line("appmgr:x:1500").is_err());
    }

    #[test]
    fn rejects_a_non_numeric_uid() {
        assert!(parse_passwd_line("appmgr:x:abc:1500::/home/appmgr:/bin/bash").is_err());
    }

    #[test]
    fn rejects_an_empty_home() {
        assert!(parse_passwd_line("appmgr:x:1500:1500:::/bin/bash").is_err());
    }

    #[test]
    fn rejects_an_empty_name() {
        assert!(parse_passwd_line(":x:1500:1500::/home/appmgr:/bin/bash").is_err());
    }

    #[test]
    fn rejects_a_relative_home() {
        assert!(parse_passwd_line("appmgr:x:1500:1500::relative:/bin/bash").is_err());
    }

    #[test]
    fn rejects_an_extra_field() {
        assert!(parse_passwd_line("a:x:1:1::/home/a:/bin/sh:extra").is_err());
    }

    #[test]
    fn accepts_a_plain_login() {
        assert!(validate_name("appmgr").is_ok());
        assert!(validate_name("app_mgr-1").is_ok());
    }

    #[test]
    fn rejects_option_like_names() {
        assert!(validate_name("--service=files").is_err());
        assert!(validate_name("-root").is_err());
        assert!(TargetUser::resolve("--service=files").is_err());
    }

    #[test]
    fn rejects_separators_and_spaces() {
        for name in ["", "app:mgr", "app/mgr", "app\\mgr", "app mgr", "app\nmgr"] {
            assert!(validate_name(name).is_err(), "name: {name:?}");
        }
    }
}
