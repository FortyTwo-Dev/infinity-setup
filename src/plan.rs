use std::fmt;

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
    pub sudo: bool,
    pub allowed_exit_codes: Vec<i32>,
}

impl Step {
    /// Whether a process exit code counts as success for this step.
    pub fn is_success(&self, code: i32) -> bool {
        code == 0 || self.allowed_exit_codes.contains(&code)
    }
}

/// Whether a raw template command contains a shell operator and must run via
/// `sh -c`.
pub fn needs_shell(command: &str) -> bool {
    const OPS: [&str; 7] = ["|", "&&", "||", ">", "<", ";", ">>"];
    command.split_whitespace().any(|w| OPS.contains(&w))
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
    pub mode: Option<String>,
    pub owner: Option<String>,
    pub sudo: bool,
}

/// One action of a plan: run a command, or write a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlanStep {
    Command(Step),
    Write(WriteStep),
}

impl PlanStep {
    /// The inner command step, when this is one.
    pub fn as_command(&self) -> Option<&Step> {
        match self {
            PlanStep::Command(step) => Some(step),
            PlanStep::Write(_) => None,
        }
    }

    /// The inner write step, when this is one.
    pub fn as_write(&self) -> Option<&WriteStep> {
        match self {
            PlanStep::Write(write) => Some(write),
            PlanStep::Command(_) => None,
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
                writeln!(f, "      write {}", write.dest)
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
            sudo: false,
            allowed_exit_codes: vec![],
        });
        assert_eq!(step.as_command().unwrap().argv, vec!["true"]);

        let write = PlanStep::Write(WriteStep {
            description: "Write unit".into(),
            dest: "/tmp/x.unit".into(),
            content: "[Unit]".into(),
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
    fn write_step_displays_dest() {
        let step = PlanStep::Write(WriteStep {
            description: "Traefik socket unit".into(),
            dest: "/home/u/.config/containers/systemd/traefik.socket".into(),
            content: String::new(),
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
            sudo: false,
            allowed_exit_codes: vec![100],
        };
        assert!(step.is_success(0));
        assert!(step.is_success(100));
        assert!(!step.is_success(1));
    }

    #[test]
    fn detects_shell_operators_in_a_raw_command() {
        assert!(needs_shell("echo a | sha256sum -c -"));
        assert!(needs_shell(
            "mkdir -p /tmp/a && tar -xf /tmp/a.tar -C /tmp/a"
        ));
        assert!(needs_shell(
            "grep -q x /etc/subuid || usermod --add-subuids 1-2 x"
        ));
        assert!(!needs_shell("dnf install -y git"));
    }
}
