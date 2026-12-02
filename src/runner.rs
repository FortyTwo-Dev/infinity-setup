use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result};

use crate::plan::{Plan, Step, WriteStep};

/// Run every step of a plan in order, stopping at the first failure.
pub fn apply(plan: &Plan) -> Result<()> {
    for step in &plan.steps {
        if let Some(command) = step.as_command() {
            run_step(command)?;
        } else if let Some(write) = step.as_write() {
            write_step(write)?;
        }
    }
    Ok(())
}

/// Write a file step: create the parent directories, write the content when it
/// changed, then apply mode and owner when present.
fn write_step(step: &WriteStep) -> Result<()> {
    let dest = Path::new(&step.dest);
    if let Some(parent) = dest.parent()
        && !parent.as_os_str().is_empty()
    {
        let created_dirs = missing_ancestors(parent);
        fs::create_dir_all(parent).with_context(|| format!("creating {}", parent.display()))?;
        for dir in &created_dirs {
            fs::set_permissions(dir, fs::Permissions::from_mode(0o755))
                .with_context(|| format!("setting mode 0755 on {}", dir.display()))?;
        }
    }

    let unchanged = fs::read_to_string(dest)
        .map(|current| current == step.content)
        .unwrap_or(false);
    if unchanged {
        println!("> {} (unchanged {})", step.description, step.dest);
    } else {
        println!("> {} (write {})", step.description, step.dest);
        fs::write(dest, &step.content).with_context(|| format!("writing {}", dest.display()))?;
    }

    if let Some(mode) = &step.mode {
        run_simple(
            &format!("chmod {mode} {}", step.dest),
            step.sudo,
            &["chmod", "--", mode, &step.dest],
        )?;
    }
    if let Some(owner) = &step.owner {
        run_simple(
            &format!("chown {owner} {}", step.dest),
            step.sudo,
            &["chown", "--", owner, &step.dest],
        )?;
    }
    Ok(())
}

/// The ancestors of `path` that do not exist yet, deepest first: the runner
/// hands exactly the directories it creates the 0755 mode, never a pre-existing
/// one (ADR-0014).
fn missing_ancestors(path: &Path) -> Vec<PathBuf> {
    let mut missing = Vec::new();
    let mut current = Some(path);
    while let Some(dir) = current {
        if dir.as_os_str().is_empty() || dir.exists() {
            break;
        }
        missing.push(dir.to_path_buf());
        current = dir.parent();
    }
    missing
}

/// Run a simple command with an optional `sudo` prefix, stopping on failure.
fn run_simple(description: &str, sudo: bool, args: &[&str]) -> Result<()> {
    let step = Step {
        description: description.to_string(),
        command: args.join(" "),
        argv: args.iter().map(|s| (*s).to_string()).collect(),
        shell: false,
        creates: None,
        unless: None,
        sudo,
        allowed_exit_codes: vec![],
    };
    run_step(&step)
}

fn run_step(step: &Step) -> Result<()> {
    if let Some(path) = &step.creates
        && path.exists()
    {
        println!(
            "> {} (skipped: {} exists)",
            step.description,
            path.display()
        );
        return Ok(());
    }
    if let Some(guard) = &step.unless
        && guard_succeeds(step, guard)?
    {
        println!("> {} (skipped: guard is satisfied)", step.description);
        return Ok(());
    }

    println!("> {}", step.description);

    let mut cmd = build_command(step)?;
    let status = cmd
        .status()
        .with_context(|| format!("failed to execute `{}`", step.argv.join(" ")))?;

    check(step, status.code())
}

/// Run an `# @unless:` guard with the step's privilege and report whether it
/// succeeded (its success means the step is skipped). The guard is argv, never
/// a shell, and its output is suppressed so the apply log stays readable.
fn guard_succeeds(step: &Step, argv: &[String]) -> Result<bool> {
    let program = argv.first().context("guard has no command")?;
    let mut cmd = if step.sudo {
        let mut sudo = Command::new("sudo");
        sudo.arg(program);
        sudo
    } else {
        Command::new(program)
    };
    cmd.args(&argv[1..]);
    cmd.stdout(Stdio::null()).stderr(Stdio::null());

    let status = cmd
        .status()
        .with_context(|| format!("failed to execute guard `{}`", argv.join(" ")))?;
    Ok(status.success())
}

/// Build the `Command` for a step, prefixing with `sudo` when required.
/// Commands containing shell operators (`|`, `&&`, `>`...) run through
/// `sh -c` so the operators are interpreted.
fn build_command(step: &Step) -> Result<Command> {
    let program = step.argv.first().context("step has no command to run")?;

    if step.shell {
        // Run through a shell so operators are interpreted:
        //   sh -c "<command>"          or          sudo sh -c "<command>"
        let mut cmd = if step.sudo {
            let mut sudo = Command::new("sudo");
            sudo.arg("sh");
            sudo
        } else {
            Command::new("sh")
        };
        cmd.arg("-c").arg(&step.command);
        return Ok(cmd);
    }

    let mut cmd = if step.sudo {
        let mut sudo = Command::new("sudo");
        sudo.arg(program);
        sudo
    } else {
        Command::new(program)
    };
    cmd.args(&step.argv[1..]);

    Ok(cmd)
}

fn check(step: &Step, code: Option<i32>) -> Result<()> {
    let code = code.unwrap_or(-1);
    if step.is_success(code) {
        return Ok(());
    }
    anyhow::bail!("`{}` failed with exit code {}", step.argv.join(" "), code)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn temp_dir(test: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("isetup-runner-{}-{test}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn write_step_creates_nested_directories_and_writes_content() {
        let base = temp_dir("write-step");
        let dest = base.join("nested").join("dir").join("file.txt");
        let step = WriteStep {
            description: "write".into(),
            dest: dest.to_string_lossy().into_owned(),
            content: "hello".into(),
            mode: None,
            owner: None,
            sudo: false,
        };

        write_step(&step).unwrap();
        assert_eq!(std::fs::read_to_string(&dest).unwrap(), "hello");
    }

    fn step(command: &str, creates: Option<PathBuf>, unless: Option<&[&str]>) -> Step {
        Step {
            description: "test".into(),
            command: command.into(),
            argv: command.split_whitespace().map(str::to_string).collect(),
            shell: false,
            creates,
            unless: unless.map(|words| words.iter().map(|word| (*word).to_string()).collect()),
            sudo: false,
            allowed_exit_codes: vec![],
        }
    }

    #[test]
    fn creates_skips_when_the_path_exists() {
        let base = temp_dir("creates-exists");
        let marker = base.join("done");
        std::fs::write(&marker, "done").unwrap();

        // The command would fail, but the guard skips it.
        run_step(&step("false", Some(marker), None)).unwrap();
    }

    #[test]
    fn creates_runs_when_the_path_is_missing() {
        let base = temp_dir("creates-missing");
        assert!(run_step(&step("false", Some(base.join("missing")), None)).is_err());
    }

    #[test]
    fn unless_skips_when_the_guard_succeeds() {
        run_step(&step("false", None, Some(&["true"]))).unwrap();
    }

    #[test]
    fn unless_runs_when_the_guard_fails() {
        assert!(run_step(&step("false", None, Some(&["false"]))).is_err());
    }

    #[test]
    fn a_missing_guard_is_an_error() {
        let err = run_step(&step("true", None, Some(&["/nonexistent-guard-xyz"]))).unwrap_err();
        assert!(
            err.to_string().contains("failed to execute guard"),
            "got: {err}"
        );
    }

    #[test]
    fn write_step_skips_unchanged_content() {
        let base = temp_dir("write-unchanged");
        let dest = base.join("file.txt");
        let first = WriteStep {
            description: "write".into(),
            dest: dest.to_string_lossy().into_owned(),
            content: "hello".into(),
            mode: None,
            owner: None,
            sudo: false,
        };
        write_step(&first).unwrap();
        std::fs::set_permissions(&dest, std::fs::Permissions::from_mode(0o444)).unwrap();

        // The file is read-only: an unchanged write must not try to write it.
        let same = WriteStep {
            content: "hello".into(),
            ..first.clone()
        };
        write_step(&same).unwrap();

        let different = WriteStep {
            content: "bye".into(),
            ..first
        };
        assert!(write_step(&different).is_err());
    }

    #[test]
    fn write_step_creates_directories_with_mode_0755() {
        let base = temp_dir("dir-mode");
        let dest = base.join("a").join("b").join("c").join("file.txt");
        let step = WriteStep {
            description: "write".into(),
            dest: dest.to_string_lossy().into_owned(),
            content: "hello".into(),
            mode: None,
            owner: None,
            sudo: false,
        };

        write_step(&step).unwrap();
        let mode = std::fs::metadata(base.join("a").join("b").join("c"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o755);
    }
}
