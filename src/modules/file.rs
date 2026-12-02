use std::collections::BTreeMap;

use anyhow::{Result, anyhow};

use crate::config::Config;
use crate::manifest::Manifest;
use crate::plan::Plan;
use crate::template::{TemplateSet, VerbValue};

use super::Module;

pub struct FileModule;

impl FileModule {
    fn templates(&self, config: &Config) -> Result<TemplateSet> {
        TemplateSet::load(&config.templates_dir_for("file"))
    }
}

impl Module for FileModule {
    fn name(&self) -> &str {
        "file"
    }

    fn plan(&self, distro_id: &str, manifest: &Manifest, config: &Config) -> Result<Plan> {
        let templates = self.templates(config)?;
        let distro = templates
            .distro(distro_id)
            .ok_or_else(|| anyhow!("unsupported distro: {distro_id}"))?;

        let groups = manifest.file_items();
        if groups.values().all(Vec::is_empty) {
            return Ok(Plan::default());
        }

        let mut values: BTreeMap<String, VerbValue> = BTreeMap::new();
        for (verb, items) in groups {
            if !items.is_empty() {
                values.insert(verb, VerbValue::Items(items));
            }
        }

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
    use crate::manifest::{FileEntry, FileOp};

    fn manifest_with(files: Vec<FileEntry>) -> Manifest {
        Manifest {
            files,
            ..Default::default()
        }
    }

    fn entry(
        op: FileOp,
        source: Option<&str>,
        dest: &str,
        mode: Option<&str>,
        owner: Option<&str>,
    ) -> FileEntry {
        FileEntry {
            source: source.map(str::to_string),
            dest: dest.to_string(),
            content: None,
            managed_block: None,
            op,
            mode: mode.map(str::to_string),
            owner: owner.map(str::to_string),
            recursive: false,
        }
    }

    #[test]
    fn empty_manifest_yields_empty_plan() {
        let module = FileModule;
        let plan = module
            .plan("fedora", &manifest_with(vec![]), &Config::default())
            .unwrap();
        assert!(plan.is_empty());
    }

    #[test]
    fn copy_entry_copies_recursively() {
        let module = FileModule;
        let manifest = manifest_with(vec![entry(
            FileOp::Copy,
            Some("/tmp/a"),
            "/tmp/b",
            None,
            None,
        )]);
        let plan = module
            .plan("fedora", &manifest, &Config::default())
            .unwrap();

        assert_eq!(plan.steps.len(), 1);
        assert_eq!(
            cmd(&plan.steps[0]).argv,
            vec!["cp", "-r", "/tmp/a", "/tmp/b"]
        );
        assert!(!cmd(&plan.steps[0]).sudo);
    }

    #[test]
    fn move_entry_moves() {
        let module = FileModule;
        let manifest = manifest_with(vec![entry(
            FileOp::Move,
            Some("/tmp/a"),
            "/tmp/b",
            None,
            None,
        )]);
        let plan = module
            .plan("debian", &manifest, &Config::default())
            .unwrap();

        assert_eq!(plan.steps.len(), 1);
        assert_eq!(cmd(&plan.steps[0]).argv, vec!["mv", "/tmp/a", "/tmp/b"]);
    }

    #[test]
    fn symlink_entry_links_source_to_dest() {
        let module = FileModule;
        let manifest = manifest_with(vec![entry(
            FileOp::Symlink,
            Some("/tmp/target"),
            "/tmp/link",
            None,
            None,
        )]);
        let plan = module.plan("arch", &manifest, &Config::default()).unwrap();

        assert_eq!(plan.steps.len(), 1);
        assert_eq!(
            cmd(&plan.steps[0]).argv,
            vec!["ln", "-sfn", "/tmp/target", "/tmp/link"]
        );
    }

    #[test]
    fn mkdir_entry_has_no_source() {
        let module = FileModule;
        let manifest = manifest_with(vec![entry(FileOp::Mkdir, None, "/tmp/newdir", None, None)]);
        let plan = module
            .plan("ubuntu", &manifest, &Config::default())
            .unwrap();

        assert_eq!(plan.steps.len(), 1);
        assert_eq!(cmd(&plan.steps[0]).argv, vec!["mkdir", "-p", "/tmp/newdir"]);
    }

    #[test]
    fn copy_with_mode_yields_copy_then_chmod() {
        let module = FileModule;
        let manifest = manifest_with(vec![entry(
            FileOp::Copy,
            Some("/tmp/a"),
            "/tmp/b",
            Some("755"),
            None,
        )]);
        let plan = module
            .plan("fedora", &manifest, &Config::default())
            .unwrap();

        assert_eq!(plan.steps.len(), 2);
        assert_eq!(
            cmd(&plan.steps[0]).argv,
            vec!["cp", "-r", "/tmp/a", "/tmp/b"]
        );
        assert_eq!(
            cmd(&plan.steps[1]).argv,
            vec!["chmod", "--", "755", "/tmp/b"]
        );
    }

    #[test]
    fn owner_step_runs_under_sudo() {
        let module = FileModule;
        let manifest = manifest_with(vec![entry(
            FileOp::Copy,
            Some("/tmp/a"),
            "/tmp/b",
            None,
            Some("root:root"),
        )]);
        let plan = module
            .plan("fedora", &manifest, &Config::default())
            .unwrap();

        assert_eq!(plan.steps.len(), 2);
        assert_eq!(
            cmd(&plan.steps[1]).argv,
            vec!["chown", "-h", "--", "root:root", "/tmp/b"]
        );
        assert!(cmd(&plan.steps[1]).sudo);
    }

    #[test]
    fn steps_follow_contract_order_not_manifest_order() {
        let module = FileModule;
        // copy listed before mkdir in the manifest; the contract runs
        // mkdir first, and mode/owner last.
        let manifest = manifest_with(vec![
            entry(
                FileOp::Copy,
                Some("/tmp/a"),
                "/tmp/b",
                Some("644"),
                Some("root"),
            ),
            entry(FileOp::Mkdir, None, "/tmp/dir", None, None),
        ]);
        let plan = module
            .plan("fedora", &manifest, &Config::default())
            .unwrap();

        assert_eq!(plan.steps.len(), 4);
        assert_eq!(cmd(&plan.steps[0]).argv, vec!["mkdir", "-p", "/tmp/dir"]);
        assert_eq!(
            cmd(&plan.steps[1]).argv,
            vec!["cp", "-r", "/tmp/a", "/tmp/b"]
        );
        assert_eq!(
            cmd(&plan.steps[2]).argv,
            vec!["chmod", "--", "644", "/tmp/b"]
        );
        assert_eq!(
            cmd(&plan.steps[3]).argv,
            vec!["chown", "-h", "--", "root", "/tmp/b"]
        );
    }

    #[test]
    fn refs_resolved_at_parse_flow_into_steps() {
        let module = FileModule;
        let manifest = crate::manifest::parse(
            r#"
[variable]
tmp = "/tmp/dl"

[[download]]
name = "app"
url = "https://x/app.bin"
dest = "@{variable.tmp}/app.bin"

[[file]]
source = "@{download.app.dest}"
dest = "@{variable.tmp}/app-copy.bin"
mode = "755"
"#,
        )
        .unwrap();
        let plan = module
            .plan("fedora", &manifest, &Config::default())
            .unwrap();

        assert_eq!(plan.steps.len(), 2);
        assert_eq!(
            cmd(&plan.steps[0]).argv,
            vec!["cp", "-r", "/tmp/dl/app.bin", "/tmp/dl/app-copy.bin"]
        );
        assert_eq!(
            cmd(&plan.steps[1]).argv,
            vec!["chmod", "--", "755", "/tmp/dl/app-copy.bin"]
        );
    }

    #[test]
    fn unsupported_distro_errors() {
        let module = FileModule;
        let manifest = manifest_with(vec![entry(FileOp::Copy, Some("/a"), "/b", None, None)]);
        assert!(
            module
                .plan("opensuse", &manifest, &Config::default())
                .is_err()
        );
    }

    fn write(step: &crate::plan::PlanStep) -> &crate::plan::WriteStep {
        step.as_write().expect("expected a write step")
    }

    #[test]
    fn content_entry_yields_write_step_with_resolved_fields() {
        let module = FileModule;
        let manifest = crate::manifest::parse(
            r#"
[variable]
dir = "/etc/myapp"

[[file]]
dest = "@{variable.dir}/config.json"
content = "{\"name\": \"myapp\", \"dir\": \"@{variable.dir}\"}"
"#,
        )
        .unwrap();
        let plan = module
            .plan("fedora", &manifest, &Config::default())
            .unwrap();

        assert_eq!(plan.steps.len(), 1);
        let w = write(&plan.steps[0]);
        assert_eq!(w.dest, "/etc/myapp/config.json");
        // The literal JSON braces survive; the @{...} ref is resolved.
        assert_eq!(w.content, "{\"name\": \"myapp\", \"dir\": \"/etc/myapp\"}");
    }

    #[test]
    fn content_entry_keeps_literal_braces_verbatim() {
        let module = FileModule;
        let manifest = crate::manifest::parse(
            r#"
[[file]]
dest = "/tmp/cfg.json"
content = """
{
  "nested": {"enabled": true},
  "list": [1, 2]
}
"""
"#,
        )
        .unwrap();
        let plan = module
            .plan("fedora", &manifest, &Config::default())
            .unwrap();

        assert_eq!(plan.steps.len(), 1);
        assert_eq!(
            write(&plan.steps[0]).content,
            "{\n  \"nested\": {\"enabled\": true},\n  \"list\": [1, 2]\n}\n"
        );
    }

    #[test]
    fn content_entry_with_mode_owner_writes_then_chmod_chown() {
        let module = FileModule;
        let manifest = crate::manifest::parse(
            r#"
[[file]]
dest = "/etc/myapp/app.conf"
content = "key=value"
mode = "600"
owner = "root"
"#,
        )
        .unwrap();
        let plan = module
            .plan("fedora", &manifest, &Config::default())
            .unwrap();

        // Contract order: write first, mode/owner last.
        assert_eq!(plan.steps.len(), 3);
        assert_eq!(write(&plan.steps[0]).dest, "/etc/myapp/app.conf");
        assert_eq!(write(&plan.steps[0]).content, "key=value");
        assert_eq!(
            cmd(&plan.steps[1]).argv,
            vec!["chmod", "--", "600", "/etc/myapp/app.conf"]
        );
        assert_eq!(
            cmd(&plan.steps[2]).argv,
            vec!["chown", "-h", "--", "root", "/etc/myapp/app.conf"]
        );
        assert!(cmd(&plan.steps[2]).sudo);
    }

    #[test]
    fn content_and_source_entry_fails_at_parse() {
        let content = "[[file]]\nsource = \"/a\"\ndest = \"/b\"\ncontent = \"x\"\n";
        assert!(crate::manifest::parse(content).is_err());
    }

    #[test]
    fn content_with_non_default_op_fails_at_parse() {
        let content = "[[file]]\nop = \"move\"\ndest = \"/b\"\ncontent = \"x\"\n";
        assert!(crate::manifest::parse(content).is_err());
    }

    #[test]
    fn remove_entry_renders_rm_f() {
        let module = FileModule;
        let manifest =
            crate::manifest::parse("[[file]]\nop = \"remove\"\ndest = \"/tmp/a\"\n").unwrap();
        let plan = module
            .plan("fedora", &manifest, &Config::default())
            .unwrap();

        assert_eq!(plan.steps.len(), 1);
        assert_eq!(cmd(&plan.steps[0]).argv, vec!["rm", "-f", "--", "/tmp/a"]);
        assert!(cmd(&plan.steps[0]).sudo);
    }

    #[test]
    fn remove_dir_entry_renders_rm_rf() {
        let module = FileModule;
        let manifest =
            crate::manifest::parse("[[file]]\nop = \"remove-dir\"\ndest = \"/tmp/dir\"\n").unwrap();
        let plan = module
            .plan("fedora", &manifest, &Config::default())
            .unwrap();

        assert_eq!(plan.steps.len(), 1);
        assert_eq!(
            cmd(&plan.steps[0]).argv,
            vec!["rm", "-rf", "--", "/tmp/dir"]
        );
        assert!(cmd(&plan.steps[0]).sudo);
    }

    #[test]
    fn managed_block_entry_yields_a_block_write() {
        let module = FileModule;
        let manifest = crate::manifest::parse(
            "[[file]]\ndest = \"/etc/hosts\"\nmanaged_block = \"apps\"\ncontent = \"10.0.0.5 traefik\"\n",
        )
        .unwrap();
        let plan = module
            .plan("fedora", &manifest, &Config::default())
            .unwrap();

        assert_eq!(plan.steps.len(), 1);
        let write = write(&plan.steps[0]);
        assert_eq!(write.dest, "/etc/hosts");
        assert_eq!(write.block.as_deref(), Some("apps"));
        assert_eq!(write.content, "10.0.0.5 traefik");
    }

    #[test]
    fn recursive_mode_and_owner_use_the_recursive_verbs() {
        let module = FileModule;
        let manifest = crate::manifest::parse(
            "[[file]]\nsource = \"/a\"\ndest = \"/b\"\nmode = \"600\"\nowner = \"appmgr\"\nrecursive = true\n",
        )
        .unwrap();
        let plan = module
            .plan("fedora", &manifest, &Config::default())
            .unwrap();

        assert_eq!(plan.steps.len(), 3);
        assert_eq!(
            cmd(&plan.steps[1]).argv,
            vec!["chmod", "-R", "--", "600", "/b"]
        );
        assert_eq!(
            cmd(&plan.steps[2]).argv,
            vec!["chown", "-Rh", "--", "appmgr", "/b"]
        );
        assert!(cmd(&plan.steps[2]).sudo);
    }
}
