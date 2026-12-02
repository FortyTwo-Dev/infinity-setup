use anyhow::{Result, anyhow};

use crate::config::Config;
use crate::manifest::Manifest;
use crate::plan::Plan;
use crate::template::TemplateSet;

use super::Module;

pub struct FirewalldModule;

impl FirewalldModule {
    fn templates(&self, config: &Config) -> Result<TemplateSet> {
        TemplateSet::load(&config.templates_dir_for("firewalld"))
    }
}

impl Module for FirewalldModule {
    fn name(&self) -> &str {
        "firewalld"
    }

    fn plan(&self, distro_id: &str, manifest: &Manifest, config: &Config) -> Result<Plan> {
        let templates = self.templates(config)?;
        let distro = templates
            .distro(distro_id)
            .ok_or_else(|| anyhow!("unsupported distro: {distro_id}"))?;

        // ADR-0010: [firewalld] is a generic verb map. Validate it against the
        // contract (unknown verb, kind mismatch), then render it: the module
        // holds no verb name, the contract owns both the names and the order.
        // A firewalld verb takes one argument per command, so each list entry
        // becomes one item carrying the conventional `value` field
        // (`@{value}` in the template).
        let values = super::list_values_to_items(&manifest.firewalld, "value");
        templates.validate_values(&values)?;
        let steps = templates.steps_for(distro, &values)?;
        Ok(Plan { steps })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    use crate::template::VerbValue;

    fn cmd(step: &crate::plan::PlanStep) -> &crate::plan::Step {
        step.as_command().expect("expected a command step")
    }

    fn manifest_with(content: &str) -> Manifest {
        crate::manifest::parse(content).unwrap()
    }

    const TRAEFIK_FORWARDS: &str = r#"
[firewalld]
reload = true

[[firewalld.forward]]
port = 443
proto = "tcp"
to_port = 8443

[[firewalld.forward]]
port = 443
proto = "udp"
to_port = 8443

[[firewalld.forward]]
port = 80
proto = "tcp"
to_port = 8080
"#;

    #[test]
    fn empty_manifest_yields_empty_plan() {
        let module = FirewalldModule;
        let plan = module
            .plan("fedora", &manifest_with(""), &Config::default())
            .unwrap();
        assert!(plan.is_empty());
    }

    #[test]
    fn forward_entries_render_one_sudo_step_each_then_reload() {
        let module = FirewalldModule;
        let plan = module
            .plan(
                "fedora",
                &manifest_with(TRAEFIK_FORWARDS),
                &Config::default(),
            )
            .unwrap();

        // contract order: forward (one step per entry), then reload
        assert_eq!(plan.steps.len(), 4);
        assert_eq!(
            cmd(&plan.steps[0]).argv,
            vec![
                "firewall-cmd",
                "--permanent",
                "--add-forward-port=port=443:proto=tcp:toport=8443"
            ]
        );
        assert!(cmd(&plan.steps[0]).sudo);
        assert_eq!(
            cmd(&plan.steps[1]).argv,
            vec![
                "firewall-cmd",
                "--permanent",
                "--add-forward-port=port=443:proto=udp:toport=8443"
            ]
        );
        assert_eq!(
            cmd(&plan.steps[2]).argv,
            vec![
                "firewall-cmd",
                "--permanent",
                "--add-forward-port=port=80:proto=tcp:toport=8080"
            ]
        );
        assert_eq!(cmd(&plan.steps[3]).argv, vec!["firewall-cmd", "--reload"]);
        assert!(cmd(&plan.steps[3]).sudo);
    }

    #[test]
    fn reload_false_skips_the_reload_step() {
        let module = FirewalldModule;
        let manifest =
            manifest_with("[[firewalld.forward]]\nport = 80\nproto = \"tcp\"\nto_port = 8080\n");
        let plan = module
            .plan("debian", &manifest, &Config::default())
            .unwrap();
        assert_eq!(plan.steps.len(), 1);
        assert!(cmd(&plan.steps[0]).argv[1] == "--permanent");
    }

    #[test]
    fn item_missing_a_placeholder_is_skipped() {
        // ADR-0010: an item whose fields do not cover every placeholder of the
        // command yields no step (ADR-0004), instead of failing at parse time.
        let module = FirewalldModule;
        let manifest = manifest_with("[[firewalld.forward]]\nport = 80\nproto = \"tcp\"\n");
        let plan = module
            .plan("fedora", &manifest, &Config::default())
            .unwrap();
        assert!(plan.is_empty());
    }

    #[test]
    fn unknown_verb_errors_and_lists_known_verbs() {
        let module = FirewalldModule;
        let manifest = manifest_with("[firewalld]\nadd-por = [\"9090/tcp\"]\n");
        let err = module
            .plan("fedora", &manifest, &Config::default())
            .unwrap_err();
        let message = err.to_string();
        assert!(message.contains("add-por"), "got: {message}");
        assert!(message.contains("known verbs"), "got: {message}");
        assert!(message.contains("forward"), "got: {message}");
    }

    #[test]
    fn kind_mismatch_errors() {
        let module = FirewalldModule;
        let manifest = manifest_with("[firewalld]\nreload = [\"true\"]\n");
        let err = module
            .plan("fedora", &manifest, &Config::default())
            .unwrap_err();
        let message = err.to_string();
        assert!(message.contains("declared `flag`"), "got: {message}");
    }

    #[test]
    fn invalid_forward_entry_fails_at_parse() {
        // parse-level validation is covered in manifest tests; here we only
        // check the module never sees an invalid entry as a valid manifest.
        for content in [
            "[[firewalld.forward]]\nport = 443\nproto = \"sctp\"\nto_port = 8443\n",
            "[[firewalld.forward]]\nport = 443\nproto = \"tcp\"\nto_port = 0\n",
        ] {
            assert!(
                crate::manifest::parse(content).is_err(),
                "content: {content}"
            );
        }
    }

    #[test]
    fn list_values_become_value_items() {
        let values = super::super::list_values_to_items(
            &BTreeMap::from([
                (
                    "add-port".to_string(),
                    VerbValue::List(vec!["9090/tcp".to_string(), "9091/tcp".to_string()]),
                ),
                ("reload".to_string(), VerbValue::Flag(true)),
            ]),
            "value",
        );

        let VerbValue::Items(items) = &values["add-port"] else {
            panic!("expected items")
        };
        assert_eq!(items.len(), 2);
        assert_eq!(items[0]["value"], "9090/tcp");
        assert_eq!(items[1]["value"], "9091/tcp");
        assert_eq!(values["reload"], VerbValue::Flag(true));
    }

    #[test]
    fn item_values_pass_through() {
        let map = crate::manifest::parse(TRAEFIK_FORWARDS).unwrap().firewalld;
        let values = super::super::list_values_to_items(&map, "value");
        let VerbValue::Items(items) = &values["forward"] else {
            panic!("expected items")
        };
        assert_eq!(items.len(), 3);
        assert_eq!(items[0]["to_port"], "8443");
        assert!(!items[0].contains_key("value"));
    }

    #[test]
    fn add_port_renders_one_step_per_entry() {
        let module = FirewalldModule;
        let manifest = manifest_with("[firewalld]\nadd-port = [\"9090/tcp\", \"9091/udp\"]\n");
        let plan = module
            .plan("fedora", &manifest, &Config::default())
            .unwrap();

        assert_eq!(plan.steps.len(), 2);
        assert_eq!(
            cmd(&plan.steps[0]).argv,
            vec!["firewall-cmd", "--permanent", "--add-port=9090/tcp"]
        );
        assert!(cmd(&plan.steps[0]).sudo);
        assert_eq!(
            cmd(&plan.steps[1]).argv,
            vec!["firewall-cmd", "--permanent", "--add-port=9091/udp"]
        );
    }

    #[test]
    fn query_port_renders_and_accepts_an_absent_code() {
        let module = FirewalldModule;
        let manifest = manifest_with("[firewalld]\nquery-port = [\"9090/tcp\"]\n");
        let plan = module
            .plan("fedora", &manifest, &Config::default())
            .unwrap();

        assert_eq!(plan.steps.len(), 1);
        assert_eq!(
            cmd(&plan.steps[0]).argv,
            vec!["firewall-cmd", "--query-port=9090/tcp"]
        );
        assert_eq!(cmd(&plan.steps[0]).allowed_exit_codes, vec![1]);
        assert!(cmd(&plan.steps[0]).sudo);
    }

    #[test]
    fn removals_and_services_render_their_value() {
        let module = FirewalldModule;
        let manifest = manifest_with(
            "[firewalld]\nremove-port = [\"9090/tcp\"]\nremove-service = [\"http\"]\nadd-service = [\"https\"]\n",
        );
        let plan = module
            .plan("debian", &manifest, &Config::default())
            .unwrap();

        // contract order: remove-port, remove-service, forward, add-port,
        // add-service, add-rich-rule, reload.
        assert_eq!(plan.steps.len(), 3);
        assert_eq!(
            cmd(&plan.steps[0]).argv,
            vec!["firewall-cmd", "--permanent", "--remove-port=9090/tcp"]
        );
        assert_eq!(
            cmd(&plan.steps[1]).argv,
            vec!["firewall-cmd", "--permanent", "--remove-service=http"]
        );
        assert_eq!(
            cmd(&plan.steps[2]).argv,
            vec!["firewall-cmd", "--permanent", "--add-service=https"]
        );
        assert!(plan.steps.iter().all(|s| cmd(s).sudo));
    }

    #[test]
    fn contract_order_runs_removals_first_and_reload_last() {
        let module = FirewalldModule;
        let manifest = manifest_with(
            "[firewalld]\nreload = true\nforward = []\nadd-port = [\"9090/tcp\"]\nremove-port = [\"9090/tcp\"]\n",
        );
        let plan = module.plan("arch", &manifest, &Config::default()).unwrap();

        // An empty list renders no step; the declared order, not the manifest
        // order, decides the sequence: remove-port, add-port, reload.
        assert_eq!(plan.steps.len(), 3);
        assert_eq!(
            cmd(&plan.steps[0]).argv,
            vec!["firewall-cmd", "--permanent", "--remove-port=9090/tcp"]
        );
        assert_eq!(
            cmd(&plan.steps[1]).argv,
            vec!["firewall-cmd", "--permanent", "--add-port=9090/tcp"]
        );
        assert_eq!(cmd(&plan.steps[2]).argv, vec!["firewall-cmd", "--reload"]);
    }

    #[test]
    fn add_rich_rule_renders_the_rule_as_one_argument() {
        let module = FirewalldModule;
        let manifest = manifest_with(
            "[firewalld]\nadd-rich-rule = [\"rule family=ipv4 source address=10.0.0.0/8 accept\"]\n",
        );
        let plan = module
            .plan("ubuntu", &manifest, &Config::default())
            .unwrap();

        assert_eq!(plan.steps.len(), 1);
        assert_eq!(
            cmd(&plan.steps[0]).argv,
            vec![
                "firewall-cmd",
                "--permanent",
                "--add-rich-rule=rule family=ipv4 source address=10.0.0.0/8 accept"
            ]
        );
    }

    #[test]
    fn zone_scoped_rules_render_their_zone() {
        let module = FirewalldModule;
        let manifest = manifest_with(
            r#"
[firewalld]
reload = true

[[firewalld.add-port-zone]]
zone = "internal"
value = "9090/tcp"

[[firewalld.forward-zone]]
zone = "public"
port = 443
proto = "tcp"
to_port = 8443

[[firewalld.masquerade]]
zone = "external"

[[firewalld.query-port-zone]]
zone = "internal"
value = "9090/tcp"
"#,
        );
        let plan = module
            .plan("fedora", &manifest, &Config::default())
            .unwrap();
        let argv: Vec<Vec<&str>> = plan
            .steps
            .iter()
            .map(|step| {
                cmd(step)
                    .argv
                    .iter()
                    .map(String::as_str)
                    .collect::<Vec<_>>()
            })
            .collect();
        assert_eq!(
            argv,
            vec![
                vec![
                    "firewall-cmd",
                    "--permanent",
                    "--zone=public",
                    "--add-forward-port=port=443:proto=tcp:toport=8443"
                ],
                vec![
                    "firewall-cmd",
                    "--permanent",
                    "--zone=internal",
                    "--add-port=9090/tcp"
                ],
                vec![
                    "firewall-cmd",
                    "--permanent",
                    "--zone=external",
                    "--add-masquerade"
                ],
                vec!["firewall-cmd", "--reload"],
                vec!["firewall-cmd", "--zone=internal", "--query-port=9090/tcp"],
            ]
        );
        assert_eq!(cmd(&plan.steps[4]).allowed_exit_codes, vec![1]);
        assert!(plan.steps.iter().all(|step| cmd(step).sudo));
    }

    #[test]
    fn an_empty_zone_item_fails_at_parse() {
        assert!(
            crate::manifest::parse(
                "[[firewalld.add-port-zone]]\nzone = \"\"\nvalue = \"9090/tcp\"\n"
            )
            .is_err()
        );
    }

    #[test]
    fn unsupported_distro_errors() {
        let module = FirewalldModule;
        let manifest = manifest_with("[firewalld]\nreload = true\n");
        assert!(
            module
                .plan("opensuse", &manifest, &Config::default())
                .is_err()
        );
    }
}
