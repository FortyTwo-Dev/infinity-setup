mod config;
mod directive;
mod distro;
mod manifest;
mod modules;
mod plan;
mod runner;
mod target;
mod template;

use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};

use config::Config;
use modules::registry;
use plan::Plan;
use runner::apply;
use target::TargetUser;
use template::TemplateSet;

fn main() -> Result<()> {
    let args: Vec<String> = env::args().collect();
    let (config_path, args) = extract_config_arg(&args)?;
    let config = Config::load(config_path.as_deref())?;

    match args.get(1).map(String::as_str) {
        Some("detect") => detect(&config),
        Some("plan") | Some("apply") => {
            let (paths, distro) = parse_target_args(&args[2..])?;
            preflight(&paths, &config, args[1] == "apply")?;
            validate_plans(&paths, &config, distro.as_deref())?;
            for path in &paths {
                if paths.len() > 1 {
                    println!("=== {path} ===");
                }
                target(&args[1], path, distro.as_deref(), &config)?;
            }
            Ok(())
        }
        Some("check") => {
            let (paths, distro) = parse_target_args(&args[2..])?;
            preflight(&paths, &config, false)?;
            for path in &paths {
                if paths.len() > 1 {
                    println!("=== {path} ===");
                }
                check(path, distro.as_deref(), &config)?;
            }
            Ok(())
        }
        Some("help") | None => {
            print_help();
            Ok(())
        }
        Some(other) => bail!("unknown command: {other}"),
    }
}

/// Extract the global `--config <path>` flag from the argument list and return
/// the remaining arguments with it.
fn extract_config_arg(args: &[String]) -> Result<(Option<PathBuf>, Vec<String>)> {
    let mut config = None;
    let mut rest = Vec::with_capacity(args.len());

    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if arg == "--config" {
            let value = iter
                .next()
                .ok_or_else(|| anyhow::anyhow!("--config requires a value"))?;
            config = Some(PathBuf::from(value));
        } else {
            rest.push(arg.clone());
        }
    }

    Ok((config, rest))
}

/// Parse the trailing arguments of `plan`/`apply`: one or more manifest paths
/// plus an optional `--distro <id>` override. Several manifests are processed
/// in order, each fully (plan then apply) before the next, so a later manifest
/// sees the accounts an earlier one created.
fn parse_target_args(rest: &[String]) -> Result<(Vec<String>, Option<String>)> {
    let mut paths = Vec::new();
    let mut distro = None;

    let mut iter = rest.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--distro" => {
                let value = iter
                    .next()
                    .ok_or_else(|| anyhow::anyhow!("--distro requires a value"))?;
                distro = Some(value.clone());
            }
            other => paths.push(other.to_string()),
        }
    }

    if paths.is_empty() {
        bail!("missing <manifest.isetup> argument");
    }
    Ok((paths, distro))
}

fn print_help() {
    println!(
        "\
usage: infinity-setup <command>

commands:
  detect                      print the detected distribution
  plan <manifest.isetup>...   print the commands each manifest would run
  apply <manifest.isetup>...  run the manifests in order
  check <manifest.isetup>...  validate the manifests and their templates, run nothing

options:
  --config <path>             config file (default: $XDG_CONFIG_HOME/infinity-setup/config.toml,
                              then /etc/infinity-setup/config.toml, then built-in defaults)
  --distro <id>               override the detected distro (plan/apply/check)

Manifests are validated together before apply changes anything; a later manifest
may target an account an earlier one creates."
    );
}

/// Resolve the current distribution id using the module contract.
fn current_distro(config: &Config) -> Result<String> {
    let set = TemplateSet::load(&config.templates_dir_for("packages"))?;
    let candidates = distro::detect_candidates();
    set.detect(&candidates)
        .map(|d| d.id.clone())
        .ok_or_else(|| anyhow::anyhow!("could not detect distribution; pass --distro <id>"))
}

fn detect(config: &Config) -> Result<()> {
    let set = TemplateSet::load(&config.templates_dir_for("packages"))?;
    let candidates = distro::detect_candidates();

    match set.detect(&candidates) {
        Some(distro) => {
            println!("{} (package manager: {})", distro.id, distro.manager);
            Ok(())
        }
        None => bail!("could not detect distribution"),
    }
}

/// Load and validate every manifest before the first one runs: a target needs
/// root, and a malformed later manifest must not leave an earlier one applied.
fn preflight(paths: &[String], config: &Config, root: bool) -> Result<()> {
    let mut needs_root = false;
    for path in paths {
        let manifest = manifest::load(Path::new(path))?;
        config.check_target(&manifest)?;
        needs_root |= config.target_name(&manifest).is_some();
    }
    if root && needs_root {
        require_root()?;
    }
    Ok(())
}

/// Build every module plan for every manifest before the first effect. A
/// template error in a later manifest then aborts the run before the earlier
/// one is applied; the deploy must not stop half-applied.
fn validate_plans(paths: &[String], config: &Config, distro: Option<&str>) -> Result<()> {
    let distro_id = match distro {
        Some(id) => id.to_string(),
        None => current_distro(config)?,
    };
    for path in paths {
        let manifest = manifest::load(Path::new(path))?;
        config.check_target(&manifest)?;
        let validation = validation_config(&manifest, config)?;
        for module in registry::all_modules() {
            module
                .plan(&distro_id, &manifest, &validation)
                .with_context(|| format!("validating {path} (module {})", module.name()))?;
        }
    }
    Ok(())
}

/// A config whose target is resolved for one manifest. When the account does
/// not exist yet — a later manifest may target one the first manifest creates —
/// a synthetic target lets the templates render during validation; the apply
/// pass resolves the real account afterwards.
fn validation_config(manifest: &manifest::Manifest, config: &Config) -> Result<Config> {
    let mut validation = config.clone();
    validation.resolved_target = match config.target(manifest) {
        Ok(target) => target,
        Err(_) if config.target_name(manifest).is_some() => {
            let name = config
                .target_name(manifest)
                .expect("target_name is Some when the guard matched")
                .to_string();
            Some(TargetUser {
                name: name.clone(),
                uid: 0,
                home: PathBuf::from(format!("/home/{name}")),
            })
        }
        Err(error) => return Err(error),
    };
    Ok(validation)
}

/// `target_user` writes root-owned system paths and calls `runuser`, so
/// `apply` must run as root (ADR-0012). `plan` and `check` only render steps
/// and stay unprivileged.
fn require_root() -> Result<()> {
    let output = Command::new("id")
        .arg("-u")
        .output()
        .context("running `id -u`")?;
    let uid = String::from_utf8_lossy(&output.stdout);
    if uid.trim() != "0" {
        bail!(
            "`target_user` requires running as root (effective uid {})",
            uid.trim()
        );
    }
    Ok(())
}

fn target(command: &str, path: &str, distro: Option<&str>, config: &Config) -> Result<()> {
    let manifest = manifest::load(Path::new(path))?;
    config.check_target(&manifest)?;
    if command == "apply" && config.target_name(&manifest).is_some() {
        require_root()?;
    }
    let distro_id = match distro {
        Some(id) => id.to_string(),
        None => current_distro(config)?,
    };

    let mut steps = Vec::new();
    for module in registry::all_modules() {
        let plan = module.plan(&distro_id, &manifest, config)?;
        steps.extend(plan.steps);
    }
    let plan = Plan { steps };

    if plan.is_empty() {
        println!("nothing to do for {distro_id}");
        return Ok(());
    }

    if command == "plan" {
        println!("plan for {distro_id}:");
        print!("{plan}");
        Ok(())
    } else {
        apply(&plan)
    }
}

/// Validate a manifest without executing anything: parse it, then run every
/// module's plan in strict mode (template verbs error on unbound
/// placeholders, missing @dest or empty bodies) and report per module.
fn check(path: &str, distro: Option<&str>, config: &Config) -> Result<()> {
    let manifest = manifest::load(Path::new(path))?;
    config.check_target(&manifest)?;
    let distro_id = match distro {
        Some(id) => id.to_string(),
        None => current_distro(config)?,
    };
    let validation = validation_config(&manifest, config)?;

    let mut failed = false;
    for module in registry::all_modules() {
        match module.plan(&distro_id, &manifest, &validation) {
            Ok(plan) => println!("{}: OK ({} step(s))", module.name(), plan.steps.len()),
            Err(e) => {
                eprintln!("{}: ERROR: {e:#}", module.name());
                failed = true;
            }
        }
    }

    if failed {
        bail!("check failed for {distro_id}");
    }
    println!("check OK for {distro_id}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_manifest(test: &str, content: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("isetup-check-{}-{test}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("test.isetup");
        std::fs::write(&path, content).unwrap();
        path
    }

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_string()).collect()
    }

    #[test]
    fn extract_config_arg_pulls_flag_out() {
        let (config, rest) = extract_config_arg(&args(&[
            "infinity-setup",
            "--config",
            "/tmp/c.toml",
            "plan",
            "m.isetup",
        ]))
        .unwrap();
        assert_eq!(config, Some(PathBuf::from("/tmp/c.toml")));
        assert_eq!(rest, args(&["infinity-setup", "plan", "m.isetup"]));
    }

    #[test]
    fn extract_config_arg_absent_by_default() {
        let (config, rest) = extract_config_arg(&args(&["infinity-setup", "detect"])).unwrap();
        assert_eq!(config, None);
        assert_eq!(rest, args(&["infinity-setup", "detect"]));
    }

    #[test]
    fn extract_config_arg_requires_value() {
        assert!(extract_config_arg(&args(&["infinity-setup", "--config"])).is_err());
    }

    #[test]
    fn parse_target_args_accepts_several_manifests() {
        let (paths, distro) = parse_target_args(&args(&[
            "--distro",
            "fedora",
            "bootstrap.isetup",
            "apps.isetup",
        ]))
        .unwrap();
        assert_eq!(paths, args(&["bootstrap.isetup", "apps.isetup"]));
        assert_eq!(distro.as_deref(), Some("fedora"));
    }

    #[test]
    fn parse_target_args_requires_at_least_one_manifest() {
        assert!(parse_target_args(&args(&["--distro", "fedora"])).is_err());
        assert!(parse_target_args(&[]).is_err());
    }

    #[test]
    fn check_rejects_manifest_target_in_rootful_mode() {
        let path = temp_manifest("target-rootful", "target_user = \"root\"\n");
        let config = Config {
            user_mode: false,
            ..Config::default()
        };
        assert!(check(path.to_str().unwrap(), Some("fedora"), &config).is_err());
    }

    #[test]
    fn preflight_accepts_a_manifest_without_a_target() {
        let path = temp_manifest("preflight-none", "[packages]\ninstall = [\"git\"]\n");
        let paths = vec![path.to_string_lossy().into_owned()];
        assert!(preflight(&paths, &Config::default(), true).is_ok());
    }

    #[test]
    fn validate_plans_uses_a_synthetic_target_for_an_unknown_account() {
        let path = temp_manifest(
            "preflight-synthetic",
            r#"
target_user = "isetup-preflight-unknown"

[[quadlet]]
name = "app"
template = "app.unit"
image = "docker.io/library/alpine@sha256:0123456789abcdef"
"#,
        );
        let paths = vec![path.to_string_lossy().into_owned()];
        validate_plans(&paths, &Config::default(), Some("fedora")).unwrap();
    }

    #[test]
    fn validate_plans_rejects_a_later_bad_template() {
        let first = temp_manifest("preflight-first", "[packages]\ninstall = [\"git\"]\n");
        let second = temp_manifest(
            "preflight-second",
            r#"
[[quadlet]]
name = "app"
template = "missing-preflight.unit"
image = "docker.io/library/alpine@sha256:0123456789abcdef"
"#,
        );
        let paths = vec![
            first.to_string_lossy().into_owned(),
            second.to_string_lossy().into_owned(),
        ];
        let error = validate_plans(&paths, &Config::default(), Some("fedora")).unwrap_err();
        let message = format!("{error:#}");
        assert!(
            message.contains(second.to_string_lossy().as_ref()),
            "{message}"
        );
        assert!(message.contains("missing-preflight.unit"), "{message}");
    }

    #[test]
    fn preflight_rejects_a_rootful_target() {
        let path = temp_manifest("preflight-rootful", "target_user = \"root\"\n");
        let paths = vec![path.to_string_lossy().into_owned()];
        let config = Config {
            user_mode: false,
            ..Config::default()
        };
        assert!(preflight(&paths, &config, false).is_err());
    }

    #[test]
    fn check_ok_on_empty_manifest() {
        let path = temp_manifest("empty", "");
        assert!(check(path.to_str().unwrap(), Some("fedora"), &Config::default()).is_ok());
    }

    #[test]
    fn check_accepts_a_target_created_by_a_later_manifest() {
        let path = temp_manifest(
            "check-synthetic",
            r#"
target_user = "isetup-preflight-unknown"

[[quadlet]]
name = "app"
template = "app.unit"
image = "docker.io/library/alpine@sha256:0123456789abcdef"
"#,
        );
        assert!(check(path.to_str().unwrap(), Some("fedora"), &Config::default()).is_ok());
    }

    #[test]
    fn check_fails_on_unpinned_quadlet_image() {
        let path = temp_manifest(
            "unpinned",
            "[[quadlet]]\nname = \"x\"\nimage = \"docker.io/x:v1\"\n",
        );
        assert!(check(path.to_str().unwrap(), Some("fedora"), &Config::default()).is_err());
    }

    #[test]
    fn check_fails_on_missing_template_file() {
        let path = temp_manifest(
            "missing-tpl",
            "[[quadlet]]\nname = \"x\"\ntemplate = \"nope.unit\"\nimage = \"docker.io/x@sha256:a\"\n",
        );
        assert!(check(path.to_str().unwrap(), Some("fedora"), &Config::default()).is_err());
    }

    #[test]
    fn check_fails_on_invalid_toml() {
        let path = temp_manifest("bad-toml", "[packages");
        assert!(check(path.to_str().unwrap(), Some("fedora"), &Config::default()).is_err());
    }

    #[test]
    fn check_ok_on_valid_quadlet_entry() {
        let path = temp_manifest(
            "valid",
            "[[quadlet]]\nname = \"app\"\nimage = \"docker.io/app@sha256:abc\"\nsocket = [\"8080\"]\n",
        );
        assert!(check(path.to_str().unwrap(), Some("fedora"), &Config::default()).is_ok());
    }
}
