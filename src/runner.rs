use std::process::Command;

use anyhow::{Context, Result};

use crate::plan::{Plan, Step};

/// Run every step of a plan in order, stopping at the first failure.
pub fn apply(plan: &Plan) -> Result<()> {
    for step in &plan.steps {
        run_step(step)?;
    }
    Ok(())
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

    if step.needs_shell() {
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
