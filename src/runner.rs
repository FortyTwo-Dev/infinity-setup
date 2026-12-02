use std::fs;
use std::io::Write;
use std::net::{TcpStream, ToSocketAddrs};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use anyhow::{Context, Result};

use crate::plan::{
    Plan, PlanStep, ProbeKind, ProbeStep, RetryStep, StdinStep, Step, VerifyStep, WriteStep,
};

/// Run every step of a plan in order, stopping at the first failure.
pub fn apply(plan: &Plan) -> Result<()> {
    let mut changed = false;
    for step in &plan.steps {
        match step {
            PlanStep::Command(command) => {
                run_step(command)?;
            }
            PlanStep::Write(write) => changed |= write_step(write)?,
            PlanStep::Probe(probe) => run_probe(probe)?,
            PlanStep::Stdin(stdin) => run_stdin_step(stdin)?,
            PlanStep::Verify(verify) => run_verify_step(verify)?,
            PlanStep::Retry(retry) => run_retry_step(retry)?,
            PlanStep::IfChanged(step) => {
                if changed {
                    run_step(step)?;
                } else {
                    println!("> {} (skipped: nothing changed)", step.description);
                }
            }
            PlanStep::Changed(step) => changed |= run_step(step)?,
        }
    }
    Ok(())
}

/// Write a file step: create the parent directories, write the content when it
/// changed, then apply mode and owner when present.
fn write_step(step: &WriteStep) -> Result<bool> {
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

    let content = match &step.block {
        Some(block) => {
            let existing = fs::read_to_string(dest).unwrap_or_default();
            merge_block(&existing, block, &step.content)
                .with_context(|| format!("merging block `{block}` in {}", dest.display()))?
        }
        None => step.content.clone(),
    };
    let label = match &step.block {
        Some(block) => format!("block {block} in {}", step.dest),
        None => step.dest.clone(),
    };

    let unchanged = fs::read_to_string(dest)
        .map(|current| current == content)
        .unwrap_or(false);
    if unchanged {
        println!("> {} (unchanged {label})", step.description);
    } else {
        println!("> {} (write {label})", step.description);
        fs::write(dest, &content).with_context(|| format!("writing {}", dest.display()))?;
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
    Ok(!unchanged)
}

/// Merge a managed block into an existing file (ADR-0016): replace the lines
/// between the markers, append the block when the file has none, and refuse a
/// half-present or inverted pair instead of guessing.
fn merge_block(existing: &str, name: &str, body: &str) -> Result<String> {
    let begin = format!("# BEGIN infinity-setup:{name}");
    let end = format!("# END infinity-setup:{name}");
    let lines: Vec<&str> = existing.lines().collect();
    let begin_idx = lines.iter().position(|line| line.trim() == begin);
    let end_idx = lines.iter().position(|line| line.trim() == end);

    let mut out = String::new();
    match (begin_idx, end_idx) {
        (Some(begin_idx), Some(end_idx)) if begin_idx < end_idx => {
            for line in &lines[..begin_idx] {
                out.push_str(line);
                out.push('\n');
            }
            out.push_str(&begin);
            out.push('\n');
            out.push_str(body.trim_end_matches('\n'));
            out.push('\n');
            out.push_str(&end);
            out.push('\n');
            for line in &lines[end_idx + 1..] {
                out.push_str(line);
                out.push('\n');
            }
        }
        (Some(_), Some(_)) => anyhow::bail!("infinity-setup:{name} markers are out of order"),
        (None, None) => {
            out.push_str(existing);
            if !out.is_empty() && !out.ends_with('\n') {
                out.push('\n');
            }
            out.push_str(&begin);
            out.push('\n');
            out.push_str(body.trim_end_matches('\n'));
            out.push('\n');
            out.push_str(&end);
            out.push('\n');
        }
        _ => anyhow::bail!("only one infinity-setup:{name} marker is present"),
    }
    Ok(out)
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
    run_step(&step).map(|_| ())
}

fn run_step(step: &Step) -> Result<bool> {
    if let Some(path) = &step.creates
        && path.exists()
    {
        println!(
            "> {} (skipped: {} exists)",
            step.description,
            path.display()
        );
        return Ok(false);
    }
    if let Some(guard) = &step.unless
        && guard_succeeds(step.sudo, guard)?
    {
        println!("> {} (skipped: guard is satisfied)", step.description);
        return Ok(false);
    }

    println!("> {}", step.description);

    let mut cmd = build_command(step)?;
    let status = cmd
        .status()
        .with_context(|| format!("failed to execute `{}`", step.argv.join(" ")))?;

    check(step, status.code())?;
    Ok(true)
}

/// Run a command step, retrying on failure. The step's own guards are evaluated
/// on every attempt; a success ends the loop.
fn run_retry_step(retry: &RetryStep) -> Result<()> {
    let attempts = retry.retries.saturating_add(1);
    for attempt in 1..=attempts {
        match run_step(&retry.step) {
            Ok(_) => return Ok(()),
            Err(error) if attempt < attempts => {
                println!(
                    "> {} (attempt {attempt}/{attempts} failed: {error:#}; retrying in {}s)",
                    retry.step.description, retry.delay
                );
                std::thread::sleep(Duration::from_secs(retry.delay));
            }
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

/// Run a command whose input comes from a file: the secret never enters argv,
/// the plan or the logs. The file is opened by the invoking identity (root for
/// an apply with a target) and its content is piped to the command.
fn run_stdin_step(step: &StdinStep) -> Result<()> {
    if let Some(guard) = &step.unless
        && guard_succeeds(step.sudo, guard)?
    {
        println!("> {} (skipped: guard is satisfied)", step.description);
        return Ok(());
    }
    if let Some(guard) = &step.unless_stdout
        && guard_stdout_matches(step.sudo, &guard.argv, &guard.expected)?
    {
        println!("> {} (skipped: guard is satisfied)", step.description);
        return Ok(());
    }

    println!("> {}", step.description);
    let input = fs::File::open(&step.stdin_file)
        .with_context(|| format!("opening {}", step.stdin_file.display()))?;
    let mut cmd = build(&step.argv, false, "", step.sudo)?;
    cmd.stdin(Stdio::from(input));
    let status = cmd
        .status()
        .with_context(|| format!("failed to execute `{}`", step.argv.join(" ")))?;
    ensure_exit(&step.argv, status.code())
}

/// Run a command and compare its standard output with the expected value (an
/// image digest, for instance). No secret is involved: the value is public.
fn run_verify_step(step: &VerifyStep) -> Result<()> {
    println!("> {}", step.description);
    let output = build(&step.argv, false, "", step.sudo)?
        .output()
        .with_context(|| format!("failed to execute `{}`", step.argv.join(" ")))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let detail = if stderr.trim().is_empty() {
            String::new()
        } else {
            format!(": {}", stderr.trim())
        };
        anyhow::bail!(
            "`{}` failed with exit code {}{detail}",
            step.argv.join(" "),
            output.status.code().unwrap_or(-1)
        );
    }
    if let Some(expected) = &step.expected_stdout {
        let actual = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if actual != *expected {
            anyhow::bail!(
                "`{}` printed `{actual}`, expected `{expected}`",
                step.argv.join(" ")
            );
        }
    }
    Ok(())
}

fn ensure_exit(argv: &[String], code: Option<i32>) -> Result<()> {
    let code = code.unwrap_or(-1);
    if code == 0 {
        return Ok(());
    }
    anyhow::bail!("`{}` failed with exit code {code}", argv.join(" "))
}

/// Run an `# @unless:` guard with the step's privilege and report whether it
/// succeeded (its success means the step is skipped). The guard is argv, never
/// a shell, and its output is suppressed so the apply log stays readable.
fn guard_succeeds(sudo: bool, argv: &[String]) -> Result<bool> {
    let program = argv.first().context("guard has no command")?;
    let mut cmd = if sudo {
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

/// Run a guard and compare its standard output with the expected value. A
/// failed command means "not satisfied" (the step runs).
fn guard_stdout_matches(sudo: bool, argv: &[String], expected: &str) -> Result<bool> {
    let output = build(argv, false, "", sudo)?
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .with_context(|| format!("failed to execute guard `{}`", argv.join(" ")))?;
    Ok(output.status.success() && String::from_utf8_lossy(&output.stdout).trim() == expected)
}

/// Build the `Command` for a step, prefixing with `sudo` when required.
/// Commands containing shell operators (`|`, `&&`, `>`...) run through
/// `sh -c` so the operators are interpreted.
fn build_command(step: &Step) -> Result<Command> {
    build(&step.argv, step.shell, &step.command, step.sudo)
}

fn build(argv: &[String], shell: bool, command: &str, sudo: bool) -> Result<Command> {
    let program = argv.first().context("step has no command to run")?;

    if shell {
        // Run through a shell so operators are interpreted:
        //   sh -c "<command>"          or          sudo sh -c "<command>"
        let mut cmd = if sudo {
            let mut sudo = Command::new("sudo");
            sudo.arg("sh");
            sudo
        } else {
            Command::new("sh")
        };
        cmd.arg("-c").arg(command);
        return Ok(cmd);
    }

    let mut cmd = if sudo {
        let mut sudo = Command::new("sudo");
        sudo.arg(program);
        sudo
    } else {
        Command::new(program)
    };
    cmd.args(&argv[1..]);

    Ok(cmd)
}

fn check(step: &Step, code: Option<i32>) -> Result<()> {
    let code = code.unwrap_or(-1);
    if step.is_success(code) {
        return Ok(());
    }
    anyhow::bail!("`{}` failed with exit code {}", step.argv.join(" "), code)
}

/// Execute a strict verification (ADR-0017): a failed TCP connection or name
/// resolution stops the plan.
fn run_probe(probe: &ProbeStep) -> Result<()> {
    let attempts = probe.retries.saturating_add(1);
    for attempt in 1..=attempts {
        match run_probe_once(probe) {
            Ok(()) => return Ok(()),
            Err(error) if attempt < attempts => {
                println!(
                    "> {} (attempt {attempt}/{attempts} failed: {error:#}; retrying in {}s)",
                    probe.description, probe.delay
                );
                std::thread::sleep(Duration::from_secs(probe.delay));
            }
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

fn run_probe_once(probe: &ProbeStep) -> Result<()> {
    println!("> {}", probe.description);
    match &probe.kind {
        ProbeKind::Tcp {
            host,
            port,
            timeout,
        } => {
            let addr = (host.as_str(), *port)
                .to_socket_addrs()
                .with_context(|| format!("resolving {host}:{port}"))?
                .next()
                .ok_or_else(|| anyhow::anyhow!("{host}:{port} resolved no address"))?;
            TcpStream::connect_timeout(&addr, Duration::from_secs(*timeout))
                .with_context(|| format!("TCP probe {host}:{port} failed"))?;
        }
        ProbeKind::Resolve { name } => {
            let resolved = (name.as_str(), 0)
                .to_socket_addrs()
                .with_context(|| format!("resolving {name}"))?
                .next();
            if resolved.is_none() {
                anyhow::bail!("DNS probe {name} resolved no address");
            }
        }
        ProbeKind::Tls {
            host,
            port,
            servername,
            cacert,
            timeout,
            min_days,
        } => {
            tls_probe(
                host,
                *port,
                servername,
                cacert.as_deref(),
                *timeout,
                *min_days,
            )?;
        }
    }
    Ok(())
}

/// Check a TLS endpoint with openssl: the handshake, the chain and hostname,
/// then that the leaf certificate does not expire within `min_days`.
fn tls_probe(
    host: &str,
    port: u16,
    servername: &str,
    cacert: Option<&str>,
    timeout: u64,
    min_days: u64,
) -> Result<()> {
    let connect = format!("{host}:{port}");
    let mut client = Command::new("timeout");
    client.args([&timeout.to_string(), "openssl", "s_client"]);
    client.args([
        "-connect",
        &connect,
        "-servername",
        servername,
        "-verify_hostname",
        servername,
        "-verify_return_error",
        "-showcerts",
    ]);
    if let Some(cacert) = cacert {
        client.args(["-CAfile", cacert]);
    }
    client
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let output = client
        .output()
        .context("running `openssl s_client` (is openssl installed?)")?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        anyhow::bail!("TLS probe {servername}:{port} failed: {}", stderr.trim());
    }
    let pem = first_pem(&stdout)
        .ok_or_else(|| anyhow::anyhow!("TLS probe {servername}:{port} returned no certificate"))?;

    let seconds = min_days.saturating_mul(86_400).to_string();
    let mut check = Command::new("openssl");
    check
        .args(["x509", "-noout", "-checkend", &seconds])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = check
        .spawn()
        .context("running `openssl x509` (is openssl installed?)")?;
    child
        .stdin
        .as_mut()
        .context("openssl x509 did not open its stdin")?
        .write_all(pem.as_bytes())
        .context("writing the certificate to openssl x509")?;
    let checked = child
        .wait_with_output()
        .context("waiting for openssl x509")?;
    if !checked.status.success() {
        anyhow::bail!("certificate for {servername}:{port} expires within {min_days} days");
    }
    Ok(())
}

/// The first PEM certificate block in an `openssl s_client` output.
fn first_pem(text: &str) -> Option<String> {
    const BEGIN: &str = "-----BEGIN CERTIFICATE-----";
    const END: &str = "-----END CERTIFICATE-----";
    let start = text.find(BEGIN)?;
    let end = text[start..].find(END)? + start + END.len();
    Some(text[start..end].to_string())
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
    fn stdin_step_feeds_the_file() {
        let base = temp_dir("stdin");
        let secret = base.join("secret");
        let out = base.join("out");
        std::fs::write(&secret, "hunter2").unwrap();
        let step = StdinStep {
            description: "feed".into(),
            argv: vec![
                "cp".into(),
                "/dev/stdin".into(),
                out.to_string_lossy().into_owned(),
            ],
            stdin_file: secret,
            unless: None,
            unless_stdout: None,
            sudo: false,
        };
        run_stdin_step(&step).unwrap();
        assert_eq!(std::fs::read_to_string(&out).unwrap(), "hunter2");
    }

    #[test]
    fn stdin_step_skips_when_the_guard_succeeds() {
        let base = temp_dir("stdin-guard");
        let secret = base.join("secret");
        let out = base.join("out");
        std::fs::write(&secret, "hunter2").unwrap();
        let step = StdinStep {
            description: "feed".into(),
            argv: vec![
                "cp".into(),
                "/dev/stdin".into(),
                out.to_string_lossy().into_owned(),
            ],
            stdin_file: secret,
            unless: Some(vec!["true".into()]),
            unless_stdout: None,
            sudo: false,
        };
        run_stdin_step(&step).unwrap();
        assert!(!out.exists());
    }

    #[test]
    fn stdin_step_runs_when_the_stdout_guard_differs() {
        let base = temp_dir("stdin-stdout-run");
        let secret = base.join("secret");
        let out = base.join("out");
        std::fs::write(&secret, "hunter2").unwrap();
        let step = StdinStep {
            description: "feed".into(),
            argv: vec![
                "cp".into(),
                "/dev/stdin".into(),
                out.to_string_lossy().into_owned(),
            ],
            stdin_file: secret,
            unless: None,
            unless_stdout: Some(crate::plan::StdoutGuard {
                argv: vec!["printf".into(), "other".into()],
                expected: "e2e".into(),
            }),
            sudo: false,
        };
        run_stdin_step(&step).unwrap();
        assert!(out.exists());
    }

    #[test]
    fn stdin_step_skips_when_the_stdout_guard_matches() {
        let base = temp_dir("stdin-stdout-skip");
        let secret = base.join("secret");
        let out = base.join("out");
        std::fs::write(&secret, "hunter2").unwrap();
        let step = StdinStep {
            description: "feed".into(),
            argv: vec![
                "cp".into(),
                "/dev/stdin".into(),
                out.to_string_lossy().into_owned(),
            ],
            stdin_file: secret,
            unless: None,
            unless_stdout: Some(crate::plan::StdoutGuard {
                argv: vec!["printf".into(), "other".into()],
                expected: "other".into(),
            }),
            sudo: false,
        };
        run_stdin_step(&step).unwrap();
        assert!(!out.exists());
    }

    #[test]
    fn stdin_step_fails_when_the_file_is_missing() {
        let step = StdinStep {
            description: "feed".into(),
            argv: vec!["true".into()],
            stdin_file: PathBuf::from("/nonexistent/isetup-secret"),
            unless: None,
            unless_stdout: None,
            sudo: false,
        };
        assert!(run_stdin_step(&step).is_err());
    }

    #[test]
    fn verify_step_accepts_the_expected_output() {
        let step = VerifyStep {
            description: "verify".into(),
            argv: vec!["printf".into(), "abc".into()],
            expected_stdout: Some("abc".into()),
            sudo: false,
        };
        run_verify_step(&step).unwrap();
    }

    #[test]
    fn verify_step_rejects_a_mismatch() {
        let step = VerifyStep {
            description: "verify".into(),
            argv: vec!["printf".into(), "abc".into()],
            expected_stdout: Some("def".into()),
            sudo: false,
        };
        assert!(run_verify_step(&step).is_err());
    }

    #[test]
    fn verify_step_without_an_expectation_checks_only_the_exit() {
        let step = VerifyStep {
            description: "verify".into(),
            argv: vec!["true".into()],
            expected_stdout: None,
            sudo: false,
        };
        run_verify_step(&step).unwrap();
    }

    #[test]
    fn write_step_creates_nested_directories_and_writes_content() {
        let base = temp_dir("write-step");
        let dest = base.join("nested").join("dir").join("file.txt");
        let step = WriteStep {
            description: "write".into(),
            dest: dest.to_string_lossy().into_owned(),
            content: "hello".into(),
            block: None,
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
            block: None,
            mode: None,
            owner: None,
            sudo: false,
        };
        assert!(write_step(&first).unwrap());
        std::fs::set_permissions(&dest, std::fs::Permissions::from_mode(0o444)).unwrap();

        // The file is read-only: an unchanged write must not try to write it.
        let same = WriteStep {
            content: "hello".into(),
            block: None,
            ..first.clone()
        };
        assert!(!write_step(&same).unwrap());

        let different = WriteStep {
            content: "bye".into(),
            block: None,
            ..first
        };
        assert!(write_step(&different).is_err());
    }

    #[test]
    fn if_changed_runs_only_after_a_write_changed() {
        let base = temp_dir("if-changed");
        let dest = base.join("file.txt");
        let marker = base.join("marker");
        let write = WriteStep {
            description: "write".into(),
            dest: dest.to_string_lossy().into_owned(),
            content: "hello".into(),
            block: None,
            mode: None,
            owner: None,
            sudo: false,
        };
        let conditional =
            PlanStep::IfChanged(step(&format!("touch {}", marker.display()), None, None));
        let plan = Plan {
            steps: vec![PlanStep::Write(write.clone()), conditional.clone()],
        };

        apply(&plan).unwrap();
        assert!(marker.exists());

        std::fs::remove_file(&marker).unwrap();
        apply(&plan).unwrap();
        assert!(!marker.exists());
    }

    #[test]
    fn changed_step_marks_the_apply() {
        let base = temp_dir("changed");
        let marker = base.join("changed");
        let after = base.join("after");
        let plan = Plan {
            steps: vec![
                PlanStep::Changed(step(&format!("touch {}", marker.display()), None, None)),
                PlanStep::IfChanged(step(&format!("touch {}", after.display()), None, None)),
            ],
        };
        apply(&plan).unwrap();
        assert!(marker.exists());
        assert!(after.exists());
    }

    #[test]
    fn a_skipped_changed_step_does_not_mark_the_apply() {
        let base = temp_dir("changed-skip");
        let marker = base.join("changed");
        let after = base.join("after");
        let plan = Plan {
            steps: vec![
                PlanStep::Changed(step(
                    &format!("touch {}", marker.display()),
                    None,
                    Some(&["true"]),
                )),
                PlanStep::IfChanged(step(&format!("touch {}", after.display()), None, None)),
            ],
        };
        apply(&plan).unwrap();
        assert!(!marker.exists());
        assert!(!after.exists());
    }

    #[test]
    fn write_step_creates_directories_with_mode_0755() {
        let base = temp_dir("dir-mode");
        let dest = base.join("a").join("b").join("c").join("file.txt");
        let step = WriteStep {
            description: "write".into(),
            dest: dest.to_string_lossy().into_owned(),
            content: "hello".into(),
            block: None,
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

    #[test]
    fn merge_block_appends_when_absent() {
        let out = merge_block("# hosts\n", "apps", "10.0.0.5 traefik\n").unwrap();
        assert_eq!(
            out,
            "# hosts\n# BEGIN infinity-setup:apps\n10.0.0.5 traefik\n# END infinity-setup:apps\n"
        );
    }

    #[test]
    fn merge_block_replaces_an_existing_block() {
        let existing =
            "# hosts\n# BEGIN infinity-setup:apps\nold\n# END infinity-setup:apps\ntail\n";
        let out = merge_block(existing, "apps", "new\n").unwrap();
        assert_eq!(
            out,
            "# hosts\n# BEGIN infinity-setup:apps\nnew\n# END infinity-setup:apps\ntail\n"
        );
    }

    #[test]
    fn merge_block_rejects_one_marker() {
        assert!(merge_block("# BEGIN infinity-setup:apps\nx\n", "apps", "y").is_err());
    }

    #[test]
    fn merge_block_rejects_out_of_order_markers() {
        assert!(
            merge_block(
                "# END infinity-setup:apps\n# BEGIN infinity-setup:apps\n",
                "apps",
                "y"
            )
            .is_err()
        );
    }

    #[test]
    fn write_step_merges_a_block_and_preserves_the_rest() {
        let base = temp_dir("write-block");
        let dest = base.join("hosts");
        std::fs::write(&dest, "127.0.0.1 localhost\n").unwrap();
        let step = WriteStep {
            description: "block".into(),
            dest: dest.to_string_lossy().into_owned(),
            content: "10.0.0.5 traefik".into(),
            block: Some("apps".into()),
            mode: None,
            owner: None,
            sudo: false,
        };
        write_step(&step).unwrap();

        let content = std::fs::read_to_string(&dest).unwrap();
        assert!(content.starts_with("127.0.0.1 localhost\n"));
        assert!(content.contains(
            "# BEGIN infinity-setup:apps\n10.0.0.5 traefik\n# END infinity-setup:apps\n"
        ));

        let replaced = WriteStep {
            content: "10.0.0.6 traefik".into(),
            ..step
        };
        write_step(&replaced).unwrap();
        let content = std::fs::read_to_string(&dest).unwrap();
        assert!(content.contains("10.0.0.6 traefik"));
        assert!(!content.contains("10.0.0.5"));
    }

    #[test]
    fn tcp_probe_connects_to_a_local_listener() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let probe = ProbeStep {
            description: "Probe TCP".into(),
            kind: ProbeKind::Tcp {
                host: "127.0.0.1".into(),
                port,
                timeout: 2,
            },
            retries: 0,
            delay: 0,
        };
        run_probe(&probe).unwrap();
    }

    #[test]
    fn tcp_probe_fails_on_an_empty_host() {
        let probe = ProbeStep {
            description: "Probe TCP".into(),
            kind: ProbeKind::Tcp {
                host: String::new(),
                port: 443,
                timeout: 1,
            },
            retries: 0,
            delay: 0,
        };
        assert!(run_probe(&probe).is_err());
    }

    #[test]
    fn dns_probe_resolves_localhost() {
        let probe = ProbeStep {
            description: "Probe DNS".into(),
            kind: ProbeKind::Resolve {
                name: "localhost".into(),
            },
            retries: 0,
            delay: 0,
        };
        run_probe(&probe).unwrap();
    }

    #[test]
    fn dns_probe_fails_on_an_empty_name() {
        let probe = ProbeStep {
            description: "Probe DNS".into(),
            kind: ProbeKind::Resolve {
                name: String::new(),
            },
            retries: 0,
            delay: 0,
        };
        assert!(run_probe(&probe).is_err());
    }

    #[test]
    fn retry_step_runs_until_the_command_succeeds() {
        let base = temp_dir("retry");
        let marker = base.join("marker");
        let script = base.join("retry.sh");
        std::fs::write(
            &script,
            format!(
                "#!/bin/sh\nif [ -f '{marker}' ]; then exit 0; fi\ntouch '{marker}'\nexit 1\n",
                marker = marker.display()
            ),
        )
        .unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        let step = RetryStep {
            step: Step {
                description: "retry".into(),
                command: script.display().to_string(),
                argv: vec![script.display().to_string()],
                shell: false,
                creates: None,
                unless: None,
                sudo: false,
                allowed_exit_codes: Vec::new(),
            },
            retries: 2,
            delay: 0,
        };
        run_retry_step(&step).unwrap();
        assert!(marker.exists());
    }

    #[test]
    fn first_pem_extracts_the_leaf_certificate() {
        let text = "noise\n-----BEGIN CERTIFICATE-----\nAAAA\n-----END CERTIFICATE-----\ntail";
        assert_eq!(
            first_pem(text).as_deref(),
            Some("-----BEGIN CERTIFICATE-----\nAAAA\n-----END CERTIFICATE-----")
        );
        assert!(first_pem("no certificate").is_none());
    }
}
