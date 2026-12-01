use std::fs;
use std::path::Path;
use std::process::Command;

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

/// Write a file step: create the parent directories, write the content, then
/// apply mode and owner when present.
fn write_step(step: &WriteStep) -> Result<()> {
    println!("> {} (write {})", step.description, step.dest);

    let dest = Path::new(&step.dest);
    if let Some(parent) = dest.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).with_context(|| format!("creating {}", parent.display()))?;
    }
    fs::write(dest, &step.content).with_context(|| format!("writing {}", dest.display()))?;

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

/// Run a simple command with an optional `sudo` prefix, stopping on failure.
fn run_simple(description: &str, sudo: bool, args: &[&str]) -> Result<()> {
    let step = Step {
        description: description.to_string(),
        command: args.join(" "),
        argv: args.iter().map(|s| (*s).to_string()).collect(),
        shell: false,
        sudo,
        allowed_exit_codes: vec![],
    };
    run_step(&step)
}

fn run_step(step: &Step) -> Result<()> {
    println!("> {}", step.description);

    let mut cmd = build_command(step)?;
    let status = cmd
        .status()
        .with_context(|| format!("failed to execute `{}`", step.argv.join(" ")))?;

    check(step, status.code())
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
}
