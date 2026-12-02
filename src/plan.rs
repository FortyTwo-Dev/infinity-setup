use std::fmt;
use std::path::PathBuf;

/// A single executable step: a command line plus the metadata needed to run it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub description: String,
    /// The raw command line, with placeholders substituted. May contain shell
    /// operators (`|`, `&&`, `>`...), in which case it runs through `sh -c`.
    pub command: String,
    /// The command split into words, for display and direct execution when no
    /// shell operator is present.
    pub argv: Vec<String>,
    /// Whether the command must run through `sh -c`. Decided from the raw
    /// template command at plan time, never from the substituted text: a value
    /// that happens to contain an operator must not switch a plain command to
    /// shell execution.
    pub shell: bool,
    /// Skip the step when this path exists (`# @creates:`).
    pub creates: Option<PathBuf>,
    /// Skip the step when this guard command exits 0 (`# @unless:`).
    pub unless: Option<Vec<String>>,
    pub sudo: bool,
    pub allowed_exit_codes: Vec<i32>,
}

impl Step {
    /// Whether a process exit code counts as success for this step.
    pub fn is_success(&self, code: i32) -> bool {
        code == 0 || self.allowed_exit_codes.contains(&code)
    }
}

impl fmt::Display for Step {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let sudo = if self.sudo { " [sudo]" } else { "" };
        writeln!(f, "  - {}{}", self.description, sudo)?;
        writeln!(f, "      $ {}", self.command)
    }
}

/// A file to write, plus the metadata applied after writing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WriteStep {
    pub description: String,
    pub dest: String,
    pub content: String,
    /// Managed block name when this write replaces a marked block; `content` is
    /// then the block body, not the whole file.
    pub block: Option<String>,
    pub mode: Option<String>,
    pub owner: Option<String>,
    pub sudo: bool,
}

/// One strict verification executed by the runner (ADR-0017).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProbeKind {
    Tcp {
        host: String,
        port: u16,
        timeout: u64,
    },
    Resolve {
        name: String,
    },
    Tls {
        host: String,
        port: u16,
        servername: String,
        cacert: Option<String>,
        timeout: u64,
        min_days: u64,
    },
}

/// A verification step: the runner executes it and stops the plan on failure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbeStep {
    pub description: String,
    pub kind: ProbeKind,
    /// Retries after the first attempt (0 means one attempt).
    pub retries: u32,
    /// Seconds between attempts.
    pub delay: u64,
}

/// A command fed from a file instead of argv (ADR-0021): a secret never enters
/// the plan, the argv or the logs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StdinStep {
    pub description: String,
    pub argv: Vec<String>,
    pub stdin_file: PathBuf,
    /// Skip the step when this guard argv exits 0 (ADR-0014).
    pub unless: Option<Vec<String>>,
    /// Skip the step when this guard argv prints exactly `expected`.
    pub unless_stdout: Option<StdoutGuard>,
    pub sudo: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StdoutGuard {
    pub argv: Vec<String>,
    pub expected: String,
}

/// A command whose standard output must match an expected value, e.g. an image
/// digest (ADR-0021).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifyStep {
    pub description: String,
    pub argv: Vec<String>,
    pub expected_stdout: Option<String>,
    pub sudo: bool,
}

/// A command step retried on failure (ADR-0023).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RetryStep {
    pub step: Step,
    pub retries: u32,
    pub delay: u64,
}

/// One action of a plan: run a command, write a file, or verify.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlanStep {
    Command(Step),
    Write(WriteStep),
    Probe(ProbeStep),
    Stdin(StdinStep),
    Verify(VerifyStep),
    Retry(RetryStep),
    /// Run the step only when an earlier write in this apply changed a file.
    IfChanged(Step),
    /// Run the step and mark the apply as changed when it actually runs.
    Changed(Step),
}

/// Test accessors: the runner dispatches on the variant, the tests read one.
#[cfg(test)]
impl PlanStep {
    /// The inner command step, when this is one.
    pub fn as_command(&self) -> Option<&Step> {
        match self {
            PlanStep::Command(step) | PlanStep::IfChanged(step) | PlanStep::Changed(step) => {
                Some(step)
            }
            PlanStep::Retry(retry) => Some(&retry.step),
            PlanStep::Write(_) | PlanStep::Probe(_) | PlanStep::Stdin(_) | PlanStep::Verify(_) => {
                None
            }
        }
    }

    /// The inner write step, when this is one.
    pub fn as_write(&self) -> Option<&WriteStep> {
        match self {
            PlanStep::Write(write) => Some(write),
            PlanStep::Command(_)
            | PlanStep::Probe(_)
            | PlanStep::Stdin(_)
            | PlanStep::Verify(_)
            | PlanStep::Retry(_)
            | PlanStep::IfChanged(_)
            | PlanStep::Changed(_) => None,
        }
    }

    /// The inner probe step, when this is one.
    pub fn as_probe(&self) -> Option<&ProbeStep> {
        match self {
            PlanStep::Probe(probe) => Some(probe),
            PlanStep::Command(_)
            | PlanStep::Write(_)
            | PlanStep::Stdin(_)
            | PlanStep::Verify(_)
            | PlanStep::Retry(_)
            | PlanStep::IfChanged(_)
            | PlanStep::Changed(_) => None,
        }
    }

    /// The inner stdin step, when this is one.
    pub fn as_stdin(&self) -> Option<&StdinStep> {
        match self {
            PlanStep::Stdin(step) => Some(step),
            PlanStep::Command(_)
            | PlanStep::Write(_)
            | PlanStep::Probe(_)
            | PlanStep::Verify(_)
            | PlanStep::Retry(_)
            | PlanStep::IfChanged(_)
            | PlanStep::Changed(_) => None,
        }
    }

    /// The inner verify step, when this is one.
    pub fn as_verify(&self) -> Option<&VerifyStep> {
        match self {
            PlanStep::Verify(step) => Some(step),
            PlanStep::Command(_)
            | PlanStep::Write(_)
            | PlanStep::Probe(_)
            | PlanStep::Stdin(_)
            | PlanStep::Retry(_)
            | PlanStep::IfChanged(_)
            | PlanStep::Changed(_) => None,
        }
    }

    /// The inner retry step, when this is one.
    pub fn as_retry(&self) -> Option<&RetryStep> {
        match self {
            PlanStep::Retry(step) => Some(step),
            PlanStep::Command(_)
            | PlanStep::Write(_)
            | PlanStep::Probe(_)
            | PlanStep::Stdin(_)
            | PlanStep::Verify(_)
            | PlanStep::IfChanged(_)
            | PlanStep::Changed(_) => None,
        }
    }

    /// The inner step of an `IfChanged`, when this is one.
    pub fn as_if_changed(&self) -> Option<&Step> {
        match self {
            PlanStep::IfChanged(step) => Some(step),
            PlanStep::Command(_)
            | PlanStep::Write(_)
            | PlanStep::Probe(_)
            | PlanStep::Stdin(_)
            | PlanStep::Verify(_)
            | PlanStep::Retry(_)
            | PlanStep::Changed(_) => None,
        }
    }

    /// The inner step of a `Changed`, when this is one.
    pub fn as_changed(&self) -> Option<&Step> {
        match self {
            PlanStep::Changed(step) => Some(step),
            PlanStep::Command(_)
            | PlanStep::Write(_)
            | PlanStep::Probe(_)
            | PlanStep::Stdin(_)
            | PlanStep::Verify(_)
            | PlanStep::Retry(_)
            | PlanStep::IfChanged(_) => None,
        }
    }
}

impl fmt::Display for PlanStep {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PlanStep::Command(step) => write!(f, "{step}"),
            PlanStep::Write(write) => {
                let sudo = if write.sudo { " [sudo]" } else { "" };
                writeln!(f, "  - {}{}", write.description, sudo)?;
                match &write.block {
                    Some(block) => writeln!(f, "      block {block} in {}", write.dest),
                    None => writeln!(f, "      write {}", write.dest),
                }
            }
            PlanStep::Probe(probe) => {
                writeln!(f, "  - {}", probe.description)?;
                match &probe.kind {
                    ProbeKind::Tcp { host, port, .. } => {
                        writeln!(f, "      probe tcp {host}:{port}")?;
                    }
                    ProbeKind::Resolve { name } => {
                        writeln!(f, "      probe resolve {name}")?;
                    }
                    ProbeKind::Tls {
                        servername,
                        port,
                        min_days,
                        ..
                    } => {
                        writeln!(
                            f,
                            "      probe tls {servername}:{port} (min {min_days} days)"
                        )?;
                    }
                }
                if probe.retries > 0 {
                    writeln!(f, "      retries {} delay {}s", probe.retries, probe.delay)?;
                }
                Ok(())
            }
            PlanStep::Stdin(step) => {
                let sudo = if step.sudo { " [sudo]" } else { "" };
                writeln!(f, "  - {}{}", step.description, sudo)?;
                writeln!(f, "      $ {}", step.argv.join(" "))?;
                writeln!(f, "      stdin {}", step.stdin_file.display())?;
                match &step.unless_stdout {
                    Some(guard) => writeln!(
                        f,
                        "      unless `{}` prints `{}`",
                        guard.argv.join(" "),
                        guard.expected
                    ),
                    None => Ok(()),
                }
            }
            PlanStep::Verify(step) => {
                let sudo = if step.sudo { " [sudo]" } else { "" };
                writeln!(f, "  - {}{}", step.description, sudo)?;
                writeln!(f, "      $ {}", step.argv.join(" "))?;
                match &step.expected_stdout {
                    Some(expected) => writeln!(f, "      expect {expected}"),
                    None => Ok(()),
                }
            }
            PlanStep::Retry(retry) => {
                write!(f, "{}", retry.step)?;
                if retry.retries > 0 {
                    writeln!(f, "      retries {} delay {}s", retry.retries, retry.delay)?;
                }
                Ok(())
            }
            PlanStep::IfChanged(step) => {
                write!(f, "{step}")?;
                writeln!(f, "      only if a previous write changed")
            }
            PlanStep::Changed(step) => {
                write!(f, "{step}")?;
                writeln!(f, "      marks the apply as changed")
            }
        }
    }
}

/// An ordered list of steps ready to be applied.
#[derive(Debug, Default)]
pub struct Plan {
    pub steps: Vec<PlanStep>,
}

impl Plan {
    pub fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }
}

impl fmt::Display for Plan {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for step in &self.steps {
            write!(f, "{step}")?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plan_is_empty_when_no_steps() {
        assert!(Plan::default().is_empty());
    }

    #[test]
    fn plan_reports_steps() {
        let plan = Plan {
            steps: vec![PlanStep::Command(Step {
                description: "Install packages".into(),
                command: "dnf install".into(),
                argv: vec!["dnf".into(), "install".into()],
                shell: false,
                creates: None,
                unless: None,
                sudo: true,
                allowed_exit_codes: vec![],
            })],
        };
        assert!(!plan.is_empty());
    }

    #[test]
    fn plan_step_exposes_command_variant() {
        let step = PlanStep::Command(Step {
            description: String::new(),
            command: "true".into(),
            argv: vec!["true".into()],
            shell: false,
            creates: None,
            unless: None,
            sudo: false,
            allowed_exit_codes: vec![],
        });
        assert_eq!(step.as_command().unwrap().argv, vec!["true"]);

        let write = PlanStep::Write(WriteStep {
            description: "Write unit".into(),
            dest: "/tmp/x.unit".into(),
            content: "[Unit]".into(),
            block: None,
            mode: Some("644".into()),
            owner: None,
            sudo: false,
        });
        assert!(write.as_command().is_none());
        let PlanStep::Write(w) = &write else {
            panic!("expected a write step")
        };
        assert_eq!(w.dest, "/tmp/x.unit");
        assert_eq!(w.mode.as_deref(), Some("644"));
    }

    #[test]
    fn plan_step_exposes_probe_variant() {
        let step = PlanStep::Probe(ProbeStep {
            description: "Probe TCP".into(),
            kind: ProbeKind::Tcp {
                host: "127.0.0.1".into(),
                port: 443,
                timeout: 5,
            },
            retries: 0,
            delay: 0,
        });

        assert!(step.as_command().is_none());
        assert!(step.as_write().is_none());
        assert_eq!(
            step.as_probe().unwrap().kind,
            ProbeKind::Tcp {
                host: "127.0.0.1".into(),
                port: 443,
                timeout: 5
            }
        );
        assert!(step.to_string().contains("probe tcp 127.0.0.1:443"));
    }

    #[test]
    fn write_step_displays_dest() {
        let step = PlanStep::Write(WriteStep {
            description: "Traefik socket unit".into(),
            dest: "/home/u/.config/containers/systemd/traefik.socket".into(),
            content: String::new(),
            block: None,
            mode: None,
            owner: None,
            sudo: false,
        });
        let shown = step.to_string();
        assert!(shown.contains("Traefik socket unit"));
        assert!(shown.contains("write /home/u/.config/containers/systemd/traefik.socket"));
    }

    #[test]
    fn step_accepts_zero_and_allowed_codes() {
        let step = Step {
            description: String::new(),
            command: String::new(),
            argv: vec![],
            shell: false,
            creates: None,
            unless: None,
            sudo: false,
            allowed_exit_codes: vec![100],
        };
        assert!(step.is_success(0));
        assert!(step.is_success(100));
        assert!(!step.is_success(1));
    }
}
