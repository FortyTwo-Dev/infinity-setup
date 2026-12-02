use anyhow::Result;

use crate::config::Config;
use crate::manifest::{Manifest, ResticEntry, ResticState};
use crate::plan::{Plan, PlanStep, Step, WriteStep};

use super::Module;

/// Restic repositories (ADR-0027), after the probes and before the cleanup:
/// init, backup, retention, check and an optional systemd timer.
pub struct ResticModule;

impl Module for ResticModule {
    fn name(&self) -> &str {
        "restic"
    }

    fn plan(&self, _distro_id: &str, manifest: &Manifest, _config: &Config) -> Result<Plan> {
        let mut steps = Vec::new();
        for entry in &manifest.restic {
            if entry.state == ResticState::Absent {
                steps.extend(remove_steps(entry));
                continue;
            }
            steps.push(init_step(entry));
            steps.push(command(
                format!("Back up with restic repository {}", entry.name),
                backup_argv(entry),
                false,
            ));
            if let Some(forget) = forget_argv(entry) {
                steps.push(command(
                    format!("Forget and prune the restic repository {}", entry.name),
                    forget,
                    false,
                ));
            }
            if entry.check {
                steps.push(command(
                    format!("Check the restic repository {}", entry.name),
                    restic_argv(entry, &["check"]),
                    false,
                ));
            }
            if let Some(schedule) = &entry.schedule {
                steps.extend(timer_steps(entry, schedule));
            }
        }
        Ok(Plan { steps })
    }
}

fn init_step(entry: &ResticEntry) -> PlanStep {
    let guard = restic_argv(entry, &["cat", "config"]);
    command_unless(
        format!("Initialize the restic repository {}", entry.name),
        restic_argv(entry, &["init"]),
        guard,
    )
}

fn backup_argv(entry: &ResticEntry) -> Vec<String> {
    let mut args = vec!["backup".to_string()];
    args.extend(entry.paths.iter().cloned());
    for pattern in &entry.exclude {
        args.push("--exclude".to_string());
        args.push(pattern.clone());
    }
    restic_argv(entry, &args.iter().map(String::as_str).collect::<Vec<_>>())
}

fn forget_argv(entry: &ResticEntry) -> Option<Vec<String>> {
    if entry.keep_daily.is_none() && entry.keep_weekly.is_none() && entry.keep_monthly.is_none() {
        return None;
    }
    let mut args = vec!["forget".to_string(), "--prune".to_string()];
    for (flag, value) in [
        ("--keep-daily", entry.keep_daily),
        ("--keep-weekly", entry.keep_weekly),
        ("--keep-monthly", entry.keep_monthly),
    ] {
        if let Some(value) = value {
            args.push(flag.to_string());
            args.push(value.to_string());
        }
    }
    Some(restic_argv(
        entry,
        &args.iter().map(String::as_str).collect::<Vec<_>>(),
    ))
}

fn timer_steps(entry: &ResticEntry, schedule: &str) -> Vec<PlanStep> {
    let service = format!("/etc/systemd/system/restic-{}.service", entry.name);
    let timer = format!("/etc/systemd/system/restic-{}.timer", entry.name);
    let mut post = String::new();
    if let Some(forget) = forget_argv(entry) {
        post.push_str(&format!("ExecStartPost={}\n", quote_argv(&forget)));
    }
    if entry.check {
        post.push_str(&format!(
            "ExecStartPost={}\n",
            quote_argv(&restic_argv(entry, &["check"]))
        ));
    }
    let service_content = format!(
        "[Unit]\nDescription=restic backup {name}\n[Service]\nType=oneshot\nEnvironment=HOME=/root\nExecStart={exec}\n{post}",
        name = entry.name,
        exec = quote_argv(&backup_argv(entry))
    );
    let timer_content = format!(
        "[Unit]\nDescription=restic backup {name} timer\n[Timer]\nOnCalendar={schedule}\nPersistent=true\n[Install]\nWantedBy=timers.target\n",
        name = entry.name
    );

    vec![
        PlanStep::Write(WriteStep {
            description: format!("Write the restic service for {}", entry.name),
            dest: service,
            content: service_content,
            block: None,
            mode: Some("644".to_string()),
            owner: None,
            sudo: false,
        }),
        PlanStep::Write(WriteStep {
            description: format!("Write the restic timer for {}", entry.name),
            dest: timer,
            content: timer_content,
            block: None,
            mode: Some("644".to_string()),
            owner: None,
            sudo: false,
        }),
        command(
            "Reload the system manager for the restic timer".to_string(),
            vec!["systemctl".to_string(), "daemon-reload".to_string()],
            false,
        ),
        command(
            format!("Enable the restic timer {}", entry.name),
            vec![
                "systemctl".to_string(),
                "enable".to_string(),
                "--now".to_string(),
                format!("restic-{}.timer", entry.name),
            ],
            false,
        ),
    ]
}

fn restic_argv(entry: &ResticEntry, args: &[&str]) -> Vec<String> {
    let mut argv = vec![
        "restic".to_string(),
        "-r".to_string(),
        entry.repository.clone(),
        "--password-file".to_string(),
        entry.password_file.clone(),
    ];
    argv.extend(args.iter().map(|arg| (*arg).to_string()));
    argv
}

/// Quote one argument for a systemd `ExecStart` line.
fn systemd_quote(arg: &str) -> String {
    let arg = arg.replace('%', "%%");
    if !arg.is_empty()
        && arg.chars().all(|c| {
            c.is_ascii_alphanumeric()
                || matches!(c, '-' | '_' | '.' | '/' | ':' | '=' | '@' | ',' | '+')
        })
    {
        arg
    } else {
        format!("\"{}\"", arg.replace('\\', "\\\\").replace('"', "\\\""))
    }
}

fn quote_argv(argv: &[String]) -> String {
    argv.iter()
        .map(|arg| systemd_quote(arg))
        .collect::<Vec<_>>()
        .join(" ")
}

/// An absent entry stops the timer and removes its units; the repository data
/// is deliberately left untouched.
fn remove_steps(entry: &ResticEntry) -> Vec<PlanStep> {
    let service = format!("/etc/systemd/system/restic-{}.service", entry.name);
    let timer = format!("/etc/systemd/system/restic-{}.timer", entry.name);
    vec![
        command_with_codes(
            format!("Disable the restic timer {}", entry.name),
            vec!["systemctl", "disable", "--now", timer.as_str()],
            vec![1, 5],
        ),
        command(
            format!("Remove the restic timer units for {}", entry.name),
            vec![
                "rm".to_string(),
                "-f".to_string(),
                "--".to_string(),
                service,
                timer,
            ],
            false,
        ),
        command(
            "Reload the system manager after removing the restic timer".to_string(),
            vec!["systemctl".to_string(), "daemon-reload".to_string()],
            false,
        ),
    ]
}

fn command(description: String, argv: Vec<String>, sudo: bool) -> PlanStep {
    command_unless_with(description, argv, sudo, None)
}

fn command_with_codes(
    description: String,
    argv: Vec<&str>,
    allowed_exit_codes: Vec<i32>,
) -> PlanStep {
    let argv = argv.into_iter().map(str::to_string).collect::<Vec<_>>();
    let mut step = match command(description, argv, false) {
        PlanStep::Command(step) => step,
        other => return other,
    };
    step.allowed_exit_codes = allowed_exit_codes;
    PlanStep::Command(step)
}

fn command_unless(description: String, argv: Vec<String>, guard: Vec<String>) -> PlanStep {
    command_unless_with(description, argv, false, Some(guard))
}

fn command_unless_with(
    description: String,
    argv: Vec<String>,
    sudo: bool,
    unless: Option<Vec<String>>,
) -> PlanStep {
    PlanStep::Command(Step {
        description,
        command: argv.join(" "),
        argv,
        shell: false,
        creates: None,
        unless,
        sudo,
        allowed_exit_codes: Vec::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manifest_with(content: &str) -> Manifest {
        crate::manifest::parse(content).unwrap()
    }

    fn plan(content: &str) -> Plan {
        ResticModule
            .plan("fedora", &manifest_with(content), &Config::default())
            .unwrap()
    }

    fn cmd(step: &PlanStep) -> &Step {
        step.as_command().expect("expected a command step")
    }

    const ENTRY: &str = r#"
[[restic]]
name = "atna"
repository = "/srv/restic/atna"
password_file = "/root/restic.pass"
paths = ["/etc/atna", "/home/appmgr"]
exclude = ["*.tmp", "cache"]
keep_daily = 7
keep_weekly = 4
check = true
schedule = "daily"
"#;

    #[test]
    fn an_empty_section_yields_no_step() {
        assert!(plan("").is_empty());
    }

    #[test]
    fn init_is_guarded_and_backup_runs_every_time() {
        let plan = plan(ENTRY);
        assert_eq!(
            cmd(&plan.steps[0]).argv,
            vec![
                "restic",
                "-r",
                "/srv/restic/atna",
                "--password-file",
                "/root/restic.pass",
                "init"
            ]
        );
        assert_eq!(
            cmd(&plan.steps[0]).unless.as_deref().unwrap(),
            [
                "restic",
                "-r",
                "/srv/restic/atna",
                "--password-file",
                "/root/restic.pass",
                "cat",
                "config"
            ]
        );
        assert_eq!(
            cmd(&plan.steps[1]).argv,
            vec![
                "restic",
                "-r",
                "/srv/restic/atna",
                "--password-file",
                "/root/restic.pass",
                "backup",
                "/etc/atna",
                "/home/appmgr",
                "--exclude",
                "*.tmp",
                "--exclude",
                "cache"
            ]
        );
    }

    #[test]
    fn retention_and_check_are_rendered() {
        let plan = plan(ENTRY);
        let forget = cmd(&plan.steps[2]);
        assert!(forget.argv.contains(&"--prune".to_string()));
        assert!(
            forget
                .argv
                .windows(2)
                .any(|pair| pair == ["--keep-daily", "7"])
        );
        assert!(
            forget
                .argv
                .windows(2)
                .any(|pair| pair == ["--keep-weekly", "4"])
        );
        let check = cmd(&plan.steps[3]);
        assert_eq!(check.argv.last().unwrap(), "check");
    }

    #[test]
    fn a_schedule_writes_a_service_and_a_timer() {
        let plan = plan(ENTRY);
        let service = plan.steps[4].as_write().expect("service write");
        assert_eq!(service.dest, "/etc/systemd/system/restic-atna.service");
        assert!(
            service
                .content
                .contains("ExecStart=restic -r /srv/restic/atna")
        );
        assert!(service.content.contains("/etc/atna"));
        assert!(
            service
                .content
                .contains("ExecStartPost=restic -r /srv/restic/atna")
        );
        assert!(service.content.contains("forget --prune"));
        assert!(service.content.contains("check"));
        let timer = plan.steps[5].as_write().expect("timer write");
        assert!(timer.content.contains("OnCalendar=daily"));
        assert!(timer.content.contains("WantedBy=timers.target"));
        let enable = cmd(&plan.steps[7]);
        assert_eq!(
            enable.argv,
            vec!["systemctl", "enable", "--now", "restic-atna.timer"]
        );
    }

    #[test]
    fn an_absent_entry_removes_the_units() {
        let plan = plan("[[restic]]\nname = \"atna\"\nstate = \"absent\"\n");
        assert_eq!(plan.steps.len(), 3);
        assert_eq!(
            cmd(&plan.steps[0]).argv,
            vec![
                "systemctl",
                "disable",
                "--now",
                "/etc/systemd/system/restic-atna.timer"
            ]
        );
        assert_eq!(cmd(&plan.steps[0]).allowed_exit_codes, vec![1, 5]);
        assert_eq!(
            cmd(&plan.steps[1]).argv,
            vec![
                "rm",
                "-f",
                "--",
                "/etc/systemd/system/restic-atna.service",
                "/etc/systemd/system/restic-atna.timer"
            ]
        );
        assert_eq!(cmd(&plan.steps[2]).argv, vec!["systemctl", "daemon-reload"]);
    }

    #[test]
    fn no_schedule_means_no_timer() {
        let content = ENTRY.replace("schedule = \"daily\"\n", "");
        let plan = plan(&content);
        assert!(plan.steps.iter().all(|step| step.as_write().is_none()));
    }

    #[test]
    fn no_retention_means_no_forget() {
        let content = ENTRY
            .replace("keep_daily = 7\n", "")
            .replace("keep_weekly = 4\n", "");
        let plan = plan(&content);
        assert!(
            plan.steps
                .iter()
                .filter_map(|step| step.as_command())
                .all(|step| !step.argv.contains(&"forget".to_string()))
        );
    }

    #[test]
    fn a_password_is_never_in_argv_content() {
        let plan = plan(ENTRY);
        assert!(plan.steps.iter().all(|step| {
            let Some(command) = step.as_command() else {
                return true;
            };
            !command.argv.iter().any(|arg| arg.contains("secret"))
        }));
    }
}
