use std::env;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::Deserialize;

use crate::manifest::{Manifest, TargetSetting};
use crate::target::{TargetUser, validate_name};

/// Path of the system-wide config file: the last file consulted before the
/// built-in defaults (ADR-0006).
pub const SYSTEM_CONFIG_PATH: &str = "/etc/infinity-setup/config.toml";

/// The resolved CLI configuration (ADR-0006).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    /// Root of the template tree; each module loads `<templates_dir>/<module>/`.
    pub templates_dir: PathBuf,
    /// Rootless mode (user units and quadlets, `systemctl --user`) when true;
    /// rootful mode (system dirs, commands under sudo) when false.
    pub user_mode: bool,
    /// Machine default for the account whose rootless session quadlet and
    /// systemd target (ADR-0012). The manifest's top-level `target_user` wins;
    /// resolved with `getent passwd` when a module needs it. `None` targets the
    /// invoking user. Requires `user_mode = true`.
    pub target_user: Option<String>,
    /// Resolved target for the current manifest, when the caller already
    /// resolved it (tests) or cached it. Not read from the config file: the
    /// modules resolve `target()` lazily when this is `None`.
    pub resolved_target: Option<TargetUser>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            templates_dir: PathBuf::from("templates"),
            user_mode: true,
            target_user: None,
            resolved_target: None,
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
struct RawConfig {
    templates_dir: Option<PathBuf>,
    user_mode: Option<bool>,
    target_user: Option<String>,
}

impl Config {
    /// Parse a config file body; absent fields keep their defaults.
    pub fn parse(content: &str) -> Result<Config> {
        let raw: RawConfig = toml::from_str(content).context("parsing config file")?;
        let user_mode = raw.user_mode.unwrap_or(true);
        let target_user = raw.target_user;
        if let Some(name) = &target_user {
            validate_name(name).context("parsing `target_user`")?;
        }
        Ok(Config {
            templates_dir: raw
                .templates_dir
                .unwrap_or_else(|| PathBuf::from("templates")),
            user_mode,
            target_user,
            resolved_target: None,
        })
    }

    /// The rootless/rootful mode for one manifest: the manifest override wins
    /// over the machine default (ADR-0015).
    pub fn effective_user_mode(&self, manifest: &Manifest) -> bool {
        manifest.user_mode.unwrap_or(self.user_mode)
    }

    /// The effective target name for one manifest: an explicit manifest value
    /// wins (`Off` disables the default), otherwise the config default applies
    /// only in rootless mode.
    pub fn target_name<'a>(&'a self, manifest: &'a Manifest) -> Option<&'a str> {
        match &manifest.target_user {
            Some(TargetSetting::Off) => None,
            Some(TargetSetting::User(name)) => Some(name),
            None => {
                if self.effective_user_mode(manifest) {
                    self.target_user.as_deref()
                } else {
                    None
                }
            }
        }
    }

    /// Validate the target configuration without resolving the account, so a
    /// bootstrap manifest is not blocked by an account it is about to create.
    pub fn check_target(&self, manifest: &Manifest) -> Result<()> {
        let Some(name) = self.target_name(manifest) else {
            return Ok(());
        };
        if !self.effective_user_mode(manifest) {
            bail!("`target_user` requires `user_mode = true` (rootless)");
        }
        validate_name(name)
    }

    /// The resolved target for one manifest: the injected value when present,
    /// otherwise a `getent passwd` lookup.
    pub fn target(&self, manifest: &Manifest) -> Result<Option<TargetUser>> {
        if let Some(target) = &self.resolved_target {
            return Ok(Some(target.clone()));
        }
        let Some(name) = self.target_name(manifest) else {
            return Ok(None);
        };
        if !self.effective_user_mode(manifest) {
            bail!("`target_user` requires `user_mode = true` (rootless)");
        }
        Ok(Some(TargetUser::resolve(name)?))
    }

    /// The template directory of one module, e.g. `templates_dir_for("quadlet")`.
    pub fn templates_dir_for(&self, module: &str) -> PathBuf {
        self.templates_dir.join(module)
    }

    /// Load the config following the ADR-0006 precedence chain: the explicit
    /// `--config` path, then the XDG user file, then the system file, then the
    /// built-in defaults. The first file found wins as a whole.
    pub fn load(explicit: Option<&Path>) -> Result<Config> {
        load_from(
            explicit,
            user_config_path().as_deref(),
            Path::new(SYSTEM_CONFIG_PATH),
        )
    }
}

/// The XDG user config path: `$XDG_CONFIG_HOME/infinity-setup/config.toml`,
/// or `~/.config/infinity-setup/config.toml` when `XDG_CONFIG_HOME` is unset
/// or empty. `None` when neither variable is set.
pub fn user_config_path() -> Option<PathBuf> {
    user_config_path_in(
        env::var("XDG_CONFIG_HOME").ok().as_deref(),
        env::var("HOME").ok().as_deref(),
    )
}

fn user_config_path_in(xdg_config_home: Option<&str>, home: Option<&str>) -> Option<PathBuf> {
    let base = match xdg_config_home {
        Some(dir) if !dir.is_empty() => PathBuf::from(dir),
        _ => PathBuf::from(home?).join(".config"),
    };
    Some(base.join("infinity-setup").join("config.toml"))
}

/// The precedence chain over explicit candidate paths, factored out of
/// [`Config::load`] so tests need no environment: an explicit path must exist
/// and wins; otherwise the first existing file of `user`/`system` wins; with
/// none, the defaults apply.
fn load_from(explicit: Option<&Path>, user: Option<&Path>, system: &Path) -> Result<Config> {
    if let Some(path) = explicit {
        return read_config(path);
    }
    for candidate in [user, Some(system)].into_iter().flatten() {
        if candidate.is_file() {
            return read_config(candidate);
        }
    }
    Ok(Config::default())
}

fn read_config(path: &Path) -> Result<Config> {
    let content =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    Config::parse(&content).with_context(|| format!("parsing {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(test: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("isetup-config-{}-{test}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_file(dir: &Path, name: &str, content: &str) -> PathBuf {
        let path = dir.join(name);
        std::fs::write(&path, content).unwrap();
        path
    }

    #[test]
    fn parse_empty_keeps_defaults() {
        let config = Config::parse("").unwrap();
        assert_eq!(config, Config::default());
        assert_eq!(config.templates_dir, PathBuf::from("templates"));
        assert!(config.user_mode);
    }

    #[test]
    fn parse_full_config() {
        let config =
            Config::parse("templates_dir = \"/srv/templates\"\nuser_mode = false\n").unwrap();
        assert_eq!(config.templates_dir, PathBuf::from("/srv/templates"));
        assert!(!config.user_mode);
    }

    #[test]
    fn parse_partial_config_fills_defaults() {
        let config = Config::parse("user_mode = false\n").unwrap();
        assert_eq!(config.templates_dir, PathBuf::from("templates"));
        assert!(!config.user_mode);
        assert!(config.target_user.is_none());
    }

    #[test]
    fn parse_target_user() {
        let config = Config::parse("target_user = \"appmgr\"\n").unwrap();
        assert_eq!(config.target_user.as_deref(), Some("appmgr"));
        assert!(config.user_mode);
    }

    #[test]
    fn parse_accepts_target_user_in_rootful_mode() {
        // A rootful manifest can opt out; the contradiction is per manifest.
        let config = Config::parse("target_user = \"appmgr\"\nuser_mode = false\n").unwrap();
        assert!(!config.user_mode);
        assert_eq!(config.target_user.as_deref(), Some("appmgr"));
    }

    #[test]
    fn parse_rejects_an_invalid_target_name() {
        assert!(Config::parse("target_user = \"--service=files\"\n").is_err());
    }

    #[test]
    fn target_name_prefers_the_manifest() {
        let config = Config {
            target_user: Some("machine".into()),
            ..Config::default()
        };
        let manifest = crate::manifest::parse("target_user = \"manifest\"\n").unwrap();
        assert_eq!(config.target_name(&manifest), Some("manifest"));

        let manifest = crate::manifest::parse("").unwrap();
        assert_eq!(config.target_name(&manifest), Some("machine"));
    }

    #[test]
    fn target_name_off_disables_the_default() {
        let config = Config {
            target_user: Some("machine".into()),
            ..Config::default()
        };
        let manifest = crate::manifest::parse("target_user = false\n").unwrap();
        assert_eq!(config.target_name(&manifest), None);
    }

    #[test]
    fn target_name_uses_a_manifest_user_mode_override() {
        let config = Config {
            user_mode: false,
            target_user: Some("machine".into()),
            ..Config::default()
        };
        let manifest = crate::manifest::parse("user_mode = true\n").unwrap();
        assert_eq!(config.target_name(&manifest), Some("machine"));
    }

    #[test]
    fn check_target_ignores_the_config_target_in_rootful_mode() {
        let config = Config {
            user_mode: false,
            target_user: Some("machine".into()),
            ..Config::default()
        };
        let manifest = crate::manifest::parse("").unwrap();
        assert!(config.check_target(&manifest).is_ok());
    }

    #[test]
    fn check_target_rejects_rootful_mode() {
        let config = Config {
            user_mode: false,
            ..Config::default()
        };
        let manifest = crate::manifest::parse("target_user = \"root\"\n").unwrap();
        assert!(config.check_target(&manifest).is_err());
    }

    #[test]
    fn check_target_rejects_an_invalid_manifest_name() {
        // The manifest parser already rejects it; this pins the method's own
        // guard for programmatic construction.
        let manifest = Manifest {
            target_user: Some(TargetSetting::User("--service=files".into())),
            ..Manifest::default()
        };
        assert!(Config::default().check_target(&manifest).is_err());
    }

    #[test]
    fn target_returns_the_resolved_value_without_lookup() {
        let target = TargetUser {
            name: "appmgr".into(),
            uid: 4711,
            home: PathBuf::from("/home/appmgr"),
        };
        let config = Config {
            resolved_target: Some(target.clone()),
            ..Config::default()
        };
        let manifest = crate::manifest::parse("").unwrap();
        assert_eq!(config.target(&manifest).unwrap(), Some(target));
    }

    #[test]
    fn parse_rejects_invalid_toml() {
        assert!(Config::parse("templates_dir = ").is_err());
    }

    #[test]
    fn parse_rejects_wrong_field_type() {
        assert!(Config::parse("user_mode = \"yes\"\n").is_err());
    }

    #[test]
    fn templates_dir_for_joins_module_name() {
        let config = Config::parse("templates_dir = \"/srv/tpl\"\n").unwrap();
        assert_eq!(
            config.templates_dir_for("quadlet"),
            PathBuf::from("/srv/tpl/quadlet")
        );
        assert_eq!(
            Config::default().templates_dir_for("packages"),
            PathBuf::from("templates/packages")
        );
    }

    #[test]
    fn user_config_path_prefers_xdg() {
        assert_eq!(
            user_config_path_in(Some("/xdg"), Some("/home/u")),
            Some(PathBuf::from("/xdg/infinity-setup/config.toml"))
        );
    }

    #[test]
    fn user_config_path_falls_back_to_home() {
        assert_eq!(
            user_config_path_in(Some(""), Some("/home/u")),
            Some(PathBuf::from("/home/u/.config/infinity-setup/config.toml"))
        );
        assert_eq!(
            user_config_path_in(None, Some("/home/u")),
            Some(PathBuf::from("/home/u/.config/infinity-setup/config.toml"))
        );
    }

    #[test]
    fn user_config_path_none_without_any_base() {
        assert_eq!(user_config_path_in(None, None), None);
        assert_eq!(user_config_path_in(Some(""), None), None);
    }

    #[test]
    fn explicit_path_wins_and_must_exist() {
        let dir = temp_dir("explicit");
        let explicit = write_file(&dir, "explicit.toml", "user_mode = false\n");
        let user = write_file(&dir, "user.toml", "templates_dir = \"/user/tpl\"\n");
        let system = write_file(&dir, "system.toml", "templates_dir = \"/sys/tpl\"\n");

        let config = load_from(Some(&explicit), Some(&user), &system).unwrap();
        assert!(!config.user_mode);
        assert_eq!(config.templates_dir, PathBuf::from("templates"));

        let missing = dir.join("missing.toml");
        assert!(load_from(Some(&missing), Some(&user), &system).is_err());
    }

    #[test]
    fn user_file_wins_over_system_file() {
        let dir = temp_dir("user-wins");
        let user = write_file(&dir, "user.toml", "templates_dir = \"/user/tpl\"\n");
        let system = write_file(
            &dir,
            "system.toml",
            "templates_dir = \"/sys/tpl\"\nuser_mode = false\n",
        );

        let config = load_from(None, Some(&user), &system).unwrap();
        assert_eq!(config.templates_dir, PathBuf::from("/user/tpl"));
        // File-level precedence: the system file is not merged field-wise.
        assert!(config.user_mode);
    }

    #[test]
    fn system_file_used_when_no_user_file() {
        let dir = temp_dir("system-only");
        let missing_user = dir.join("no-user.toml");
        let system = write_file(&dir, "system.toml", "user_mode = false\n");

        let config = load_from(None, Some(&missing_user), &system).unwrap();
        assert!(!config.user_mode);
        assert_eq!(config.templates_dir, PathBuf::from("templates"));
    }

    #[test]
    fn defaults_when_no_file_exists() {
        let dir = temp_dir("defaults");
        let config = load_from(None, Some(&dir.join("no.toml")), &dir.join("no2.toml")).unwrap();
        assert_eq!(config, Config::default());
    }

    #[test]
    fn unreadable_explicit_file_errors() {
        let dir = temp_dir("unreadable");
        let bad = write_file(&dir, "bad.toml", "user_mode = \n");
        assert!(load_from(Some(&bad), None, Path::new("/nonexistent")).is_err());
    }
}
