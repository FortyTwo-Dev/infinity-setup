use anyhow::{Result, anyhow};

use crate::config::Config;
use crate::manifest::Manifest;
use crate::plan::Plan;
use crate::template::TemplateSet;

use super::Module;

pub struct UsersModule;

impl UsersModule {
    fn templates(&self, config: &Config) -> Result<TemplateSet> {
        TemplateSet::load(&config.templates_dir_for("users"))
    }
}

impl Module for UsersModule {
    fn name(&self) -> &str {
        "users"
    }

    fn plan(&self, distro_id: &str, manifest: &Manifest, config: &Config) -> Result<Plan> {
        let templates = self.templates(config)?;
        let distro = templates
            .distro(distro_id)
            .ok_or_else(|| anyhow!("unsupported distro: {distro_id}"))?;

        // ADR-0011: [users] is a generic verb map. The module holds no verb
        // name: it converts each list entry into one item keyed `name` (one
        // account or group per invocation), validates the names against the
        // contract and renders. Strictness and the subuid/subgid defaults are
        // contract data, not code.
        let values = super::list_values_to_items(&manifest.users, "name");
        templates.validate_values(&values)?;
        let steps = templates.steps_for(distro, &values)?;
        Ok(Plan { steps })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cmd(step: &crate::plan::PlanStep) -> &crate::plan::Step {
        step.as_command().expect("expected a command step")
    }

    fn manifest_with(content: &str) -> Manifest {
        crate::manifest::parse(content).unwrap()
    }

    fn plan_for(distro: &str, content: &str) -> Plan {
        UsersModule
            .plan(distro, &manifest_with(content), &Config::default())
            .unwrap()
    }

    #[test]
    fn empty_manifest_yields_empty_plan() {
        let plan = plan_for("fedora", "");
        assert!(plan.is_empty());
    }

    #[test]
    fn empty_list_renders_no_step() {
        let plan = plan_for("fedora", "[users]\ngroup = []\n");
        assert!(plan.is_empty());
    }

    #[test]
    fn group_list_entry_renders_groupadd_with_exit_code_9() {
        let plan = plan_for("fedora", "[users]\ngroup = [\"docker\"]\n");

        assert_eq!(plan.steps.len(), 1);
        let step = cmd(&plan.steps[0]);
        assert_eq!(step.argv, vec!["groupadd", "docker"]);
        assert!(step.sudo);
        assert_eq!(step.allowed_exit_codes, vec![9]);
    }

    #[test]
    fn group_table_entry_renders_the_same_step_as_the_list_form() {
        let list = plan_for("fedora", "[users]\ngroup = [\"docker\"]\n");
        let table = plan_for("fedora", "[[users.group]]\nname = \"docker\"\n");

        assert_eq!(list.steps.len(), 1);
        assert_eq!(table.steps.len(), 1);
        assert_eq!(cmd(&list.steps[0]).argv, cmd(&table.steps[0]).argv);
        assert_eq!(cmd(&list.steps[0]).command, cmd(&table.steps[0]).command);
        assert_eq!(cmd(&list.steps[0]).sudo, cmd(&table.steps[0]).sudo);
        assert_eq!(
            cmd(&list.steps[0]).allowed_exit_codes,
            cmd(&table.steps[0]).allowed_exit_codes
        );
    }

    #[test]
    fn multiple_entries_on_one_verb_render_one_step_each() {
        let plan = plan_for("fedora", "[users]\ngroup = [\"docker\", \"wheel\"]\n");

        assert_eq!(plan.steps.len(), 2);
        assert_eq!(cmd(&plan.steps[0]).argv, vec!["groupadd", "docker"]);
        assert_eq!(cmd(&plan.steps[1]).argv, vec!["groupadd", "wheel"]);
    }

    #[test]
    fn user_entry_renders_useradd_with_home_and_user_group() {
        let plan = plan_for("fedora", "[[users.user]]\nname = \"appmgr\"\n");

        assert_eq!(plan.steps.len(), 1);
        let step = cmd(&plan.steps[0]);
        assert_eq!(step.argv, vec!["useradd", "-m", "-U", "appmgr"]);
        assert!(step.sudo);
        assert_eq!(step.allowed_exit_codes, vec![9]);
    }

    #[test]
    fn user_system_entry_renders_useradd_system_flags() {
        let plan = plan_for("fedora", "[[users.user-system]]\nname = \"appmgr\"\n");

        assert_eq!(plan.steps.len(), 1);
        let step = cmd(&plan.steps[0]);
        assert_eq!(step.argv, vec!["useradd", "-r", "-m", "-U", "appmgr"]);
        assert!(step.sudo);
        assert_eq!(step.allowed_exit_codes, vec![9]);
    }

    #[test]
    fn user_uid_entry_renders_usermod_uid() {
        let plan = plan_for(
            "fedora",
            "[[users.user-uid]]\nname = \"appmgr\"\nuid = 1500\n",
        );

        assert_eq!(plan.steps.len(), 1);
        let step = cmd(&plan.steps[0]);
        assert_eq!(step.argv, vec!["usermod", "-u", "1500", "appmgr"]);
        assert!(step.sudo);
        assert!(step.allowed_exit_codes.is_empty());
    }

    #[test]
    fn user_gid_entry_renders_usermod_primary_group() {
        let plan = plan_for(
            "fedora",
            "[[users.user-gid]]\nname = \"appmgr\"\ngid = 999\n",
        );

        assert_eq!(plan.steps.len(), 1);
        let step = cmd(&plan.steps[0]);
        assert_eq!(step.argv, vec!["usermod", "-g", "999", "appmgr"]);
        assert!(step.sudo);
    }

    #[test]
    fn user_home_entry_renders_usermod_home() {
        let plan = plan_for(
            "fedora",
            "[[users.user-home]]\nname = \"appmgr\"\nhome = \"/home/appmgr\"\n",
        );

        assert_eq!(plan.steps.len(), 1);
        let step = cmd(&plan.steps[0]);
        assert_eq!(
            step.argv,
            vec!["usermod", "-d", "/home/appmgr", "-m", "appmgr"]
        );
        assert!(step.sudo);
    }

    #[test]
    fn user_shell_entry_renders_usermod_shell() {
        let plan = plan_for(
            "fedora",
            "[[users.user-shell]]\nname = \"appmgr\"\nshell = \"/bin/bash\"\n",
        );

        assert_eq!(plan.steps.len(), 1);
        let step = cmd(&plan.steps[0]);
        assert_eq!(step.argv, vec!["usermod", "-s", "/bin/bash", "appmgr"]);
        assert!(step.sudo);
    }

    #[test]
    fn user_groups_entry_renders_usermod_append_groups() {
        let plan = plan_for(
            "fedora",
            "[[users.user-groups]]\nname = \"appmgr\"\ngroups = \"docker,wheel\"\n",
        );

        assert_eq!(plan.steps.len(), 1);
        let step = cmd(&plan.steps[0]);
        assert_eq!(step.argv, vec!["usermod", "-aG", "docker,wheel", "appmgr"]);
        assert!(step.sudo);
    }

    #[test]
    fn group_gid_entry_renders_groupmod_gid() {
        let plan = plan_for(
            "fedora",
            "[[users.group-gid]]\nname = \"docker\"\ngid = 999\n",
        );

        assert_eq!(plan.steps.len(), 1);
        let step = cmd(&plan.steps[0]);
        assert_eq!(step.argv, vec!["groupmod", "-g", "999", "docker"]);
        assert!(step.sudo);
        assert!(step.allowed_exit_codes.is_empty());
    }

    #[test]
    fn user_subuid_entry_defaults_the_range() {
        let plan = plan_for("fedora", "[[users.user-subuid]]\nname = \"appmgr\"\n");

        assert_eq!(plan.steps.len(), 1);
        let step = cmd(&plan.steps[0]);
        assert_eq!(
            step.command,
            "{ test -e /etc/subuid || touch /etc/subuid; } && { cut -d: -f1 /etc/subuid | grep -qxF -- 'appmgr' || usermod --add-subuids 100000-165535 appmgr; }"
        );
        assert!(step.sudo);
    }

    #[test]
    fn user_subuid_entry_uses_explicit_range() {
        let plan = plan_for(
            "fedora",
            "[[users.user-subuid]]\nname = \"appmgr\"\nstart = 200000\nend = 265535\n",
        );

        assert_eq!(plan.steps.len(), 1);
        let step = cmd(&plan.steps[0]);
        assert_eq!(
            step.command,
            "{ test -e /etc/subuid || touch /etc/subuid; } && { cut -d: -f1 /etc/subuid | grep -qxF -- 'appmgr' || usermod --add-subuids 200000-265535 appmgr; }"
        );
        assert!(step.sudo);
    }

    #[test]
    fn user_subgid_entry_defaults_the_range() {
        let plan = plan_for("fedora", "[[users.user-subgid]]\nname = \"appmgr\"\n");

        assert_eq!(plan.steps.len(), 1);
        let step = cmd(&plan.steps[0]);
        assert_eq!(
            step.command,
            "{ test -e /etc/subgid || touch /etc/subgid; } && { cut -d: -f1 /etc/subgid | grep -qxF -- 'appmgr' || usermod --add-subgids 100000-165535 appmgr; }"
        );
        assert!(step.sudo);
    }

    #[test]
    fn user_linger_entry_enables_linger() {
        let plan = plan_for("fedora", "[[users.user-linger]]\nname = \"appmgr\"\n");

        assert_eq!(plan.steps.len(), 1);
        let step = cmd(&plan.steps[0]);
        assert_eq!(step.argv, vec!["loginctl", "enable-linger", "appmgr"]);
        assert!(step.sudo);
    }

    #[test]
    fn user_linger_disable_entry_disables_linger() {
        let plan = plan_for(
            "fedora",
            "[[users.user-linger-disable]]\nname = \"appmgr\"\n",
        );

        assert_eq!(plan.steps.len(), 1);
        let step = cmd(&plan.steps[0]);
        assert_eq!(step.argv, vec!["loginctl", "disable-linger", "appmgr"]);
        assert!(step.sudo);
        assert_eq!(step.allowed_exit_codes, vec![1]);
    }

    #[test]
    fn user_remove_entry_renders_userdel_with_exit_code_6() {
        let plan = plan_for("fedora", "[[users.user-remove]]\nname = \"appmgr\"\n");

        assert_eq!(plan.steps.len(), 1);
        let step = cmd(&plan.steps[0]);
        assert_eq!(step.argv, vec!["userdel", "-r", "appmgr"]);
        assert!(step.sudo);
        assert_eq!(step.allowed_exit_codes, vec![6]);
    }

    #[test]
    fn group_remove_entry_renders_groupdel_with_exit_code_6() {
        let plan = plan_for("fedora", "[[users.group-remove]]\nname = \"docker\"\n");

        assert_eq!(plan.steps.len(), 1);
        let step = cmd(&plan.steps[0]);
        assert_eq!(step.argv, vec!["groupdel", "docker"]);
        assert!(step.sudo);
        assert_eq!(step.allowed_exit_codes, vec![6]);
    }

    #[test]
    fn steps_follow_contract_order_not_manifest_order() {
        let plan = plan_for(
            "fedora",
            "[users]\nuser-remove = [\"old\"]\nuser = [\"appmgr\"]\ngroup = [\"docker\"]\n\n\
             [[users.group-gid]]\nname = \"docker\"\ngid = 999\n\n\
             [[users.user-uid]]\nname = \"appmgr\"\nuid = 1500\n",
        );

        let commands: Vec<Vec<String>> = plan.steps.iter().map(|s| cmd(s).argv.clone()).collect();
        assert_eq!(
            commands,
            vec![
                vec!["groupadd", "docker"],
                vec!["useradd", "-m", "-U", "appmgr"],
                vec!["groupmod", "-g", "999", "docker"],
                vec!["usermod", "-u", "1500", "appmgr"],
                vec!["userdel", "-r", "old"],
            ]
        );
    }

    #[test]
    fn user_shell_missing_field_is_an_error_not_a_skipped_step() {
        let manifest = manifest_with("[[users.user-shell]]\nname = \"appmgr\"\n");
        let result = UsersModule.plan("fedora", &manifest, &Config::default());

        assert!(
            result.is_err(),
            "a missing shell must fail, not silently skip the step"
        );
        let message = format!("{:#}", result.unwrap_err());
        assert!(
            message.contains("unknown placeholder @{shell}"),
            "got: {message}"
        );
        assert!(message.contains("user-shell"), "got: {message}");
        assert!(message.contains("users.sh"), "got: {message}");
    }

    #[test]
    fn user_uid_missing_field_is_an_error() {
        let manifest = manifest_with("[[users.user-uid]]\nname = \"appmgr\"\n");
        let result = UsersModule.plan("fedora", &manifest, &Config::default());

        assert!(
            result.is_err(),
            "a missing uid must fail, not silently skip the step"
        );
        let message = format!("{:#}", result.unwrap_err());
        assert!(
            message.contains("unknown placeholder @{uid}"),
            "got: {message}"
        );
        assert!(message.contains("user-uid"), "got: {message}");
        assert!(message.contains("users.sh"), "got: {message}");
    }

    #[test]
    fn unknown_verb_errors_and_lists_known_verbs() {
        let manifest = manifest_with("[users]\nenabel = [\"x.service\"]\n");
        let result = UsersModule.plan("fedora", &manifest, &Config::default());

        assert!(result.is_err(), "an unknown verb must fail");
        let message = format!("{:#}", result.unwrap_err());
        assert!(message.contains("enabel"), "got: {message}");
        assert!(message.contains("known verbs"), "got: {message}");
        assert!(message.contains("user-remove"), "got: {message}");
        assert!(message.contains("group-remove"), "got: {message}");
    }

    #[test]
    fn flag_given_to_list_verb_errors_naming_the_verb_and_kind() {
        let manifest = manifest_with("[users]\nuser = true\n");
        let result = UsersModule.plan("fedora", &manifest, &Config::default());

        assert!(result.is_err(), "a flag for a list verb must fail");
        let message = format!("{:#}", result.unwrap_err());
        assert!(message.contains("user"), "got: {message}");
        assert!(
            message.contains("list") || message.contains("items"),
            "the declared kind is missing: {message}"
        );
    }

    #[test]
    fn unsupported_distro_errors() {
        let manifest = manifest_with("[users]\ngroup = [\"docker\"]\n");
        let result = UsersModule.plan("opensuse", &manifest, &Config::default());

        assert!(result.is_err(), "opensuse is not a supported distro");
    }

    #[test]
    fn supported_distros_are_accepted() {
        for distro in ["fedora", "debian", "ubuntu", "arch"] {
            let plan = plan_for(distro, "[users]\ngroup = [\"docker\"]\n");
            assert_eq!(plan.steps.len(), 1, "distro: {distro}");
            assert_eq!(cmd(&plan.steps[0]).argv, vec!["groupadd", "docker"]);
        }
    }

    #[test]
    fn variable_reference_in_user_name_is_resolved() {
        let plan = plan_for(
            "fedora",
            "[variable]\nsvc = \"appmgr\"\n\n[[users.user]]\nname = \"@{variable.svc}\"\n",
        );

        assert_eq!(plan.steps.len(), 1);
        let step = cmd(&plan.steps[0]);
        assert_eq!(step.argv, vec!["useradd", "-m", "-U", "appmgr"]);
        assert!(step.sudo);
    }

    #[test]
    fn user_chown_entry_renders_chown_with_the_login_group() {
        let plan = plan_for(
            "fedora",
            "[[users.user-chown]]\nname = \"appmgr\"\nhome = \"/home/appmgr\"\n",
        );

        assert_eq!(plan.steps.len(), 1);
        let step = cmd(&plan.steps[0]);
        assert_eq!(
            step.argv,
            vec!["chown", "-Rh", "--", "appmgr:", "/home/appmgr"]
        );
        assert!(step.sudo);
        assert!(step.allowed_exit_codes.is_empty());
    }

    #[test]
    fn user_chown_missing_home_is_an_error_not_a_skipped_step() {
        let manifest = manifest_with("[[users.user-chown]]\nname = \"appmgr\"\n");
        let result = UsersModule.plan("fedora", &manifest, &Config::default());

        assert!(
            result.is_err(),
            "a missing home must fail, not silently skip the step"
        );
        let message = format!("{:#}", result.unwrap_err());
        assert!(
            message.contains("unknown placeholder @{home}"),
            "got: {message}"
        );
        assert!(message.contains("user-chown"), "got: {message}");
        assert!(message.contains("users.sh"), "got: {message}");
    }

    #[test]
    fn user_subuid_start_only_defaults_the_end() {
        let plan = plan_for(
            "fedora",
            "[[users.user-subuid]]\nname = \"appmgr\"\nstart = 200000\n",
        );

        assert_eq!(plan.steps.len(), 1);
        let step = cmd(&plan.steps[0]);
        assert!(
            step.command.contains("200000-165535"),
            "got: {}",
            step.command
        );
        assert!(step.sudo);
    }

    #[test]
    fn user_subuid_end_only_defaults_the_start() {
        let plan = plan_for(
            "fedora",
            "[[users.user-subuid]]\nname = \"appmgr\"\nend = 265535\n",
        );

        assert_eq!(plan.steps.len(), 1);
        let step = cmd(&plan.steps[0]);
        assert!(
            step.command.contains("100000-265535"),
            "got: {}",
            step.command
        );
        assert!(step.sudo);
    }

    #[test]
    fn user_subuid_rejects_shell_injection_in_end() {
        let manifest = manifest_with(
            "[[users.user-subuid]]\nname = \"appmgr\"\nend = \"165535; touch /tmp/pwned\"\n",
        );
        let result = UsersModule.plan("fedora", &manifest, &Config::default());

        assert!(result.is_err(), "a shell-injecting end must fail");
        let message = format!("{:#}", result.unwrap_err());
        assert!(
            message.contains("unsafe in a shell command"),
            "got: {message}"
        );
        assert!(message.contains("end"), "got: {message}");
    }

    #[test]
    fn user_name_with_shell_metacharacters_stays_one_literal_argument() {
        let plan = plan_for(
            "fedora",
            "[[users.user]]\nname = \"appmgr; touch /tmp/pwned\"\n",
        );

        assert_eq!(plan.steps.len(), 1);
        let step = cmd(&plan.steps[0]);
        assert!(
            step.argv.iter().any(|arg| arg == "appmgr;"),
            "the literal token must stay in argv, not be interpreted, got: {:?}",
            step.argv
        );
        assert!(!step.shell);
    }

    #[test]
    fn user_lock_entry_renders_usermod_lock() {
        let plan = plan_for("fedora", "[[users.user-lock]]\nname = \"appmgr\"\n");

        assert_eq!(plan.steps.len(), 1);
        let step = cmd(&plan.steps[0]);
        assert_eq!(step.argv, vec!["usermod", "-L", "appmgr"]);
        assert!(step.sudo);
        assert!(step.allowed_exit_codes.is_empty());
    }

    #[test]
    fn user_terminate_entry_terminates_sessions_and_processes() {
        let plan = plan_for("debian", "[[users.user-terminate]]\nname = \"appmgr\"\n");

        assert_eq!(plan.steps.len(), 1);
        let step = cmd(&plan.steps[0]);
        assert_eq!(
            step.command,
            "loginctl terminate-user appmgr; pkill -u appmgr || true; sleep 1"
        );
        assert!(step.shell, "the terminate command needs a shell");
        assert!(step.sudo);
        assert!(step.allowed_exit_codes.is_empty());
    }

    #[test]
    fn user_remove_keep_home_entry_renders_userdel_without_recursive() {
        let plan = plan_for(
            "fedora",
            "[[users.user-remove-keep-home]]\nname = \"appmgr\"\n",
        );

        assert_eq!(plan.steps.len(), 1);
        let step = cmd(&plan.steps[0]);
        assert_eq!(step.argv, vec!["userdel", "appmgr"]);
        assert!(step.sudo);
        assert_eq!(step.allowed_exit_codes, vec![6]);
    }

    #[test]
    fn lock_terminate_and_removals_follow_contract_order() {
        let plan = plan_for(
            "fedora",
            "[users]\ngroup-remove = [\"legacy\"]\nuser-remove = [\"olduser\"]\n\
             user-remove-keep-home = [\"keptuser\"]\nuser-terminate = [\"sessionuser\"]\n\
             user-lock = [\"lockeduser\"]\n",
        );

        let commands: Vec<Vec<String>> = plan.steps.iter().map(|s| cmd(s).argv.clone()).collect();
        assert_eq!(
            commands,
            vec![
                vec!["usermod", "-L", "lockeduser"],
                vec![
                    "loginctl",
                    "terminate-user",
                    "sessionuser;",
                    "pkill",
                    "-u",
                    "sessionuser",
                    "||",
                    "true;",
                    "sleep",
                    "1",
                ],
                vec!["userdel", "-r", "olduser"],
                vec!["userdel", "keptuser"],
                vec!["groupdel", "legacy"],
            ]
        );
    }
}
