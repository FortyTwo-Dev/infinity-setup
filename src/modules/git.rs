use anyhow::Result;

use crate::config::Config;
use crate::manifest::{GitEntry, Manifest};
use crate::plan::{Plan, PlanStep, Step};

use super::Module;

/// Repositories cloned or converged at `dest` (ADR-0019): the git commands are
/// the same on every distribution, so the module builds its steps directly.
pub struct GitModule;

impl Module for GitModule {
    fn name(&self) -> &str {
        "git"
    }

    fn plan(&self, _distro_id: &str, manifest: &Manifest, _config: &Config) -> Result<Plan> {
        let mut steps = Vec::new();
        for entry in &manifest.git {
            steps.push(clone_step(entry));
            match &entry.reference {
                Some(reference) => {
                    steps.push(fetch_step(entry));
                    steps.push(checkout_step(entry, reference));
                }
                None => steps.push(pull_step(entry)),
            }
        }
        Ok(Plan { steps })
    }
}

/// Clone the repository unless `dest` is already a git repository. The guard
/// (not a plan-time filesystem check) keeps the plan pure and honours `sudo`.
fn clone_step(entry: &GitEntry) -> PlanStep {
    let argv = vec![
        "git".to_string(),
        "clone".to_string(),
        "--".to_string(),
        entry.repo.clone(),
        entry.dest.clone(),
    ];
    let guard = vec![
        "git".to_string(),
        "-C".to_string(),
        entry.dest.clone(),
        "rev-parse".to_string(),
        "--git-dir".to_string(),
    ];
    command_step(
        format!("Clone {} into {}", entry.repo, entry.dest),
        argv,
        entry.sudo,
        Some(guard),
    )
}

fn fetch_step(entry: &GitEntry) -> PlanStep {
    let argv = vec![
        "git".to_string(),
        "-C".to_string(),
        entry.dest.clone(),
        "fetch".to_string(),
        "--prune".to_string(),
        "--tags".to_string(),
        "origin".to_string(),
    ];
    command_step(
        format!("Fetch the remote refs for {}", entry.dest),
        argv,
        entry.sudo,
        None,
    )
}

fn checkout_step(entry: &GitEntry, reference: &str) -> PlanStep {
    let argv = vec![
        "git".to_string(),
        "-C".to_string(),
        entry.dest.clone(),
        "checkout".to_string(),
        "--detach".to_string(),
        reference.to_string(),
    ];
    command_step(
        format!("Check out {reference} in {}", entry.dest),
        argv,
        entry.sudo,
        None,
    )
}

fn pull_step(entry: &GitEntry) -> PlanStep {
    let argv = vec![
        "git".to_string(),
        "-C".to_string(),
        entry.dest.clone(),
        "pull".to_string(),
        "--ff-only".to_string(),
    ];
    command_step(
        format!("Update {} (fast-forward)", entry.dest),
        argv,
        entry.sudo,
        None,
    )
}

fn command_step(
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

    fn manifest_with(git: Vec<GitEntry>) -> Manifest {
        Manifest {
            git,
            ..Default::default()
        }
    }

    fn entry(repo: &str, dest: &str, reference: Option<&str>) -> GitEntry {
        GitEntry {
            repo: repo.to_string(),
            dest: dest.to_string(),
            reference: reference.map(str::to_string),
            sudo: false,
        }
    }

    fn plan(entries: Vec<GitEntry>) -> Plan {
        GitModule
            .plan("fedora", &manifest_with(entries), &Config::default())
            .unwrap()
    }

    #[test]
    fn no_entry_yields_no_step() {
        assert!(plan(Vec::new()).is_empty());
    }

    #[test]
    fn clones_unless_the_destination_is_a_repository() {
        let plan = plan(vec![entry("https://example.com/app.git", "/opt/app", None)]);
        let step = plan.steps[0].as_command().unwrap();
        assert_eq!(
            step.argv,
            vec![
                "git",
                "clone",
                "--",
                "https://example.com/app.git",
                "/opt/app"
            ]
        );
        assert_eq!(
            step.unless.as_deref().unwrap(),
            ["git", "-C", "/opt/app", "rev-parse", "--git-dir"]
        );
        assert!(!step.sudo);
        assert!(!step.shell);
    }

    #[test]
    fn without_a_ref_a_repository_is_fast_forwarded() {
        let plan = plan(vec![entry("https://example.com/app.git", "/opt/app", None)]);
        assert_eq!(plan.steps.len(), 2);
        assert_eq!(
            plan.steps[1].as_command().unwrap().argv,
            vec!["git", "-C", "/opt/app", "pull", "--ff-only"]
        );
    }

    #[test]
    fn with_a_ref_the_repository_is_fetched_and_checked_out_detached() {
        let plan = plan(vec![entry(
            "https://example.com/app.git",
            "/opt/app",
            Some("v2.1.0"),
        )]);
        assert_eq!(plan.steps.len(), 3);
        assert_eq!(
            plan.steps[1].as_command().unwrap().argv,
            vec![
                "git", "-C", "/opt/app", "fetch", "--prune", "--tags", "origin"
            ]
        );
        assert_eq!(
            plan.steps[2].as_command().unwrap().argv,
            vec!["git", "-C", "/opt/app", "checkout", "--detach", "v2.1.0"]
        );
    }

    #[test]
    fn sudo_reaches_the_clone_the_fetch_and_the_checkout() {
        let mut entry = entry("https://example.com/app.git", "/opt/app", Some("main"));
        entry.sudo = true;
        let plan = plan(vec![entry]);
        assert!(
            plan.steps
                .iter()
                .all(|step| step.as_command().is_some_and(|command| command.sudo))
        );
    }

    #[test]
    fn the_plan_shows_the_clone_and_the_ref() {
        let plan = plan(vec![entry(
            "https://example.com/app.git",
            "/opt/app",
            Some("v2.1.0"),
        )]);
        let display = plan
            .steps
            .iter()
            .map(|step| step.to_string())
            .collect::<String>();
        assert!(display.contains("Clone https://example.com/app.git into /opt/app"));
        assert!(display.contains("Check out v2.1.0 in /opt/app"));
        assert!(display.contains("$ git -C /opt/app checkout --detach v2.1.0"));
    }
}
