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
    pub sudo: bool,
    pub allowed_exit_codes: Vec<i32>,
}

impl Step {
    /// Whether a process exit code counts as success for this step.
    pub fn is_success(&self, code: i32) -> bool {
        code == 0 || self.allowed_exit_codes.contains(&code)
    }

    /// Whether the command contains a shell operator and must run via `sh -c`.
    pub fn needs_shell(&self) -> bool {
        const OPS: [&str; 7] = ["|", "&&", "||", ">", "<", ";", ">>"];
        self.command.split_whitespace().any(|w| OPS.contains(&w))
    }
}

impl fmt::Display for Step {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let sudo = if self.sudo { " [sudo]" } else { "" };
        writeln!(f, "  - {}{}", self.description, sudo)?;
        writeln!(f, "      $ {}", self.command)
    }
}

/// An ordered list of steps ready to be applied.
#[derive(Debug, Default)]
pub struct Plan {
    pub steps: Vec<Step>,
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
            steps: vec![Step {
                description: "Install packages".into(),
                command: "dnf install".into(),
                argv: vec!["dnf".into(), "install".into()],
                sudo: true,
                allowed_exit_codes: vec![],
            }],
        };
        assert!(!plan.is_empty());
    }

    #[test]
    fn step_accepts_zero_and_allowed_codes() {
        let step = Step {
            description: String::new(),
            command: String::new(),
            argv: vec![],
            sudo: false,
            allowed_exit_codes: vec![100],
        };
        assert!(step.is_success(0));
        assert!(step.is_success(100));
        assert!(!step.is_success(1));
    }

    #[test]
    fn step_detects_shell_operators() {
        let mut step = Step {
            description: String::new(),
            command: "echo a | sha256sum -c -".into(),
            argv: vec![],
            sudo: false,
            allowed_exit_codes: vec![],
        };
        assert!(step.needs_shell());
        step.command = "dnf install -y git".into();
        assert!(!step.needs_shell());
    }
}
