use std::collections::BTreeMap;

use anyhow::{Result, anyhow};

use crate::config::Config;
use crate::manifest::Manifest;
use crate::plan::Plan;
use crate::template::{TemplateSet, VerbValue};

use super::Module;

pub struct DownloadModule;

impl DownloadModule {
    fn templates(&self, config: &Config) -> Result<TemplateSet> {
        TemplateSet::load(&config.templates_dir_for("download"))
    }
}

impl Module for DownloadModule {
    fn name(&self) -> &str {
        "download"
    }

    fn plan(&self, distro_id: &str, manifest: &Manifest, config: &Config) -> Result<Plan> {
        let templates = self.templates(config)?;
        let distro = templates
            .distro(distro_id)
            .ok_or_else(|| anyhow!("unsupported distro: {distro_id}"))?;

        let groups = manifest.download_items();
        if groups.is_empty() {
            return Ok(Plan::default());
        }

        let mut values: BTreeMap<String, VerbValue> = BTreeMap::new();
        for (verb, items) in groups {
            values.insert(verb, VerbValue::Items(items));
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
    use crate::manifest::DownloadEntry;

    fn manifest_with(downloads: Vec<DownloadEntry>) -> Manifest {
        let mut refs = BTreeMap::new();
        for (i, d) in downloads.iter().enumerate() {
            refs.insert(format!("download[{i}].dest"), d.dest.clone());
            if let Some(name) = &d.name {
                refs.insert(format!("download.{name}.dest"), d.dest.clone());
            }
        }
        Manifest {
            downloads,
            refs,
            ..Default::default()
        }
    }

    fn entry(url: &str, dest: &str, sha256: Option<&str>) -> DownloadEntry {
        DownloadEntry {
            name: None,
            url: url.to_string(),
            dest: dest.to_string(),
            headers: Vec::new(),
            config_file: None,
            retries: 0,
            retry_delay: 2,
            sha256: sha256.map(str::to_string),
            sha512: None,
        }
    }

    #[test]
    fn empty_manifest_yields_empty_plan() {
        let module = DownloadModule;
        let manifest = manifest_with(vec![]);
        let plan = module
            .plan("fedora", &manifest, &Config::default())
            .unwrap();
        assert!(plan.is_empty());
    }

    #[test]
    fn fetch_and_verify_steps_are_built() {
        let module = DownloadModule;
        let manifest = manifest_with(vec![entry(
            "https://example.com/f",
            "/tmp/f",
            Some("abc123"),
        )]);
        let plan = module
            .plan("fedora", &manifest, &Config::default())
            .unwrap();

        assert_eq!(plan.steps.len(), 2);
        assert_eq!(
            cmd(&plan.steps[0]).argv,
            vec!["curl", "-fSL", "-o", "/tmp/f", "https://example.com/f"]
        );
        assert_eq!(
            cmd(&plan.steps[1]).argv,
            vec!["echo", "abc123", "/tmp/f", "|", "sha256sum", "-c", "-"]
        );
    }

    #[test]
    fn verify_is_skipped_without_sha256() {
        let module = DownloadModule;
        let manifest = manifest_with(vec![entry("https://x", "/tmp/x", None)]);
        let plan = module
            .plan("fedora", &manifest, &Config::default())
            .unwrap();

        assert_eq!(plan.steps.len(), 1);
        assert_eq!(cmd(&plan.steps[0]).argv[0], "curl");
    }

    #[test]
    fn multiple_downloads_generate_steps_in_order() {
        let module = DownloadModule;
        let manifest = manifest_with(vec![
            entry("https://a", "/tmp/a", Some("aaa")),
            entry("https://b", "/tmp/b", None),
        ]);
        let plan = module.plan("arch", &manifest, &Config::default()).unwrap();

        // contract order is [fetch, verify]: all fetches first, then verifies
        assert_eq!(plan.steps.len(), 3);
        assert_eq!(cmd(&plan.steps[0]).argv[4], "https://a");
        assert_eq!(cmd(&plan.steps[1]).argv[4], "https://b");
        assert_eq!(cmd(&plan.steps[2]).argv[1], "aaa");
    }

    #[test]
    fn unsupported_distro_errors() {
        let module = DownloadModule;
        let manifest = manifest_with(vec![entry("https://x", "/tmp/x", None)]);
        assert!(
            module
                .plan("opensuse", &manifest, &Config::default())
                .is_err()
        );
    }
}
