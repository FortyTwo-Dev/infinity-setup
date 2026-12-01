mod directive;
mod distro;
mod manifest;
mod modules;
mod plan;
mod runner;
mod template;

use std::env;
use std::path::Path;

use anyhow::{Result, bail};

use modules::registry;
use plan::Plan;
use runner::apply;
use template::TemplateSet;

const TEMPLATES_DIR: &str = "templates/packages";

fn main() -> Result<()> {
    let args: Vec<String> = env::args().collect();

    match args.get(1).map(String::as_str) {
        Some("detect") => detect(),
        Some("plan") | Some("apply") => {
            let (path, distro) = parse_target_args(&args[2..])?;
            target(&args[1], &path, distro.as_deref())
        }
        Some("check") => {
            let (path, distro) = parse_target_args(&args[2..])?;
            check(&path, distro.as_deref())
        }
        Some("help") | None => {
            print_help();
            Ok(())
        }
        Some(other) => bail!("unknown command: {other}"),
    }
}

/// Parse the trailing arguments of `plan`/`apply`: a manifest path plus an
/// optional `--distro <id>` override.
fn parse_target_args(rest: &[String]) -> Result<(String, Option<String>)> {
    let mut path = None;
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
            other => path = Some(other.to_string()),
        }
    }

    let path = path.ok_or_else(|| anyhow::anyhow!("missing <manifest.isetup> argument"))?;
    Ok((path, distro))
}

fn print_help() {
    println!(
        "\
usage: infinity-setup <command>

commands:
  detect                      print the detected distribution
  plan <manifest.isetup>      print the commands a manifest would run
  apply <manifest.isetup>     run the commands from a manifest
  check <manifest.isetup>     validate the manifest and its templates, run nothing

options:
  --distro <id>               override the detected distro (plan/apply only)"
    );
}

/// Resolve the current distribution id using the module contract.
fn current_distro() -> Result<String> {
    let set = TemplateSet::load(Path::new(TEMPLATES_DIR))?;
    let candidates = distro::detect_candidates();
    set.detect(&candidates)
        .map(|d| d.id.clone())
        .ok_or_else(|| anyhow::anyhow!("could not detect distribution; pass --distro <id>"))
}

fn detect() -> Result<()> {
    let set = TemplateSet::load(Path::new(TEMPLATES_DIR))?;
    let candidates = distro::detect_candidates();

    match set.detect(&candidates) {
        Some(distro) => {
            println!("{} (package manager: {})", distro.id, distro.manager);
            Ok(())
        }
        None => bail!("could not detect distribution"),
    }
}

fn target(command: &str, path: &str, distro: Option<&str>) -> Result<()> {
    let manifest = manifest::load(Path::new(path))?;
    let distro_id = match distro {
        Some(id) => id.to_string(),
        None => current_distro()?,
    };

    let mut steps = Vec::new();
    for module in registry::all_modules() {
        let plan = module.plan(&distro_id, &manifest)?;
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
fn check(path: &str, distro: Option<&str>) -> Result<()> {
    let manifest = manifest::load(Path::new(path))?;
    let distro_id = match distro {
        Some(id) => id.to_string(),
        None => current_distro()?,
    };

    let mut failed = false;
    for module in registry::all_modules() {
        match module.plan(&distro_id, &manifest) {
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

    #[test]
    fn check_ok_on_empty_manifest() {
        let path = temp_manifest("empty", "");
        assert!(check(path.to_str().unwrap(), Some("fedora")).is_ok());
    }

    #[test]
    fn check_fails_on_unpinned_quadlet_image() {
        let path = temp_manifest(
            "unpinned",
            "[[quadlet]]\nname = \"x\"\nimage = \"docker.io/x:v1\"\n",
        );
        assert!(check(path.to_str().unwrap(), Some("fedora")).is_err());
    }

    #[test]
    fn check_fails_on_missing_template_file() {
        let path = temp_manifest(
            "missing-tpl",
            "[[quadlet]]\nname = \"x\"\ntemplate = \"nope.unit\"\nimage = \"docker.io/x@sha256:a\"\n",
        );
        assert!(check(path.to_str().unwrap(), Some("fedora")).is_err());
    }

    #[test]
    fn check_fails_on_invalid_toml() {
        let path = temp_manifest("bad-toml", "[packages");
        assert!(check(path.to_str().unwrap(), Some("fedora")).is_err());
    }

    #[test]
    fn check_ok_on_valid_quadlet_entry() {
        let path = temp_manifest(
            "valid",
            "[[quadlet]]\nname = \"app\"\nimage = \"docker.io/app@sha256:abc\"\nsocket = [\"8080\"]\n",
        );
        assert!(check(path.to_str().unwrap(), Some("fedora")).is_ok());
    }
}
