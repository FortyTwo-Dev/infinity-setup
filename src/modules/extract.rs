use std::collections::BTreeMap;

use anyhow::{Result, anyhow};

use crate::config::Config;
use crate::manifest::Manifest;
use crate::plan::Plan;
use crate::template::{TemplateSet, VerbValue};

use super::Module;

pub struct ExtractModule;

impl ExtractModule {
    fn templates(&self, config: &Config) -> Result<TemplateSet> {
        TemplateSet::load(&config.templates_dir_for("extract"))
    }
}

impl Module for ExtractModule {
    fn name(&self) -> &str {
        "extract"
    }

    fn plan(&self, distro_id: &str, manifest: &Manifest, config: &Config) -> Result<Plan> {
        let templates = self.templates(config)?;
        let distro = templates
            .distro(distro_id)
            .ok_or_else(|| anyhow!("unsupported distro: {distro_id}"))?;

        let groups = manifest.extract_items()?;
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
    use crate::manifest::ExtractEntry;

    fn manifest_with(extracts: Vec<ExtractEntry>) -> Manifest {
        Manifest {
            extracts,
            ..Default::default()
        }
    }

    fn entry(source: &str, dest: &str, format: Option<&str>) -> ExtractEntry {
        ExtractEntry {
            source: source.to_string(),
            dest: dest.to_string(),
            format: format.map(str::to_string),
        }
    }

    #[test]
    fn empty_manifest_yields_empty_plan() {
        let module = ExtractModule;
        let plan = module
            .plan("fedora", &manifest_with(vec![]), &Config::default())
            .unwrap();
        assert!(plan.is_empty());
    }

    #[test]
    fn tar_entry_autodetected_from_extension() {
        let module = ExtractModule;
        let manifest = manifest_with(vec![entry("/tmp/a.tar.gz", "/tmp/out", None)]);
        let plan = module
            .plan("fedora", &manifest, &Config::default())
            .unwrap();

        assert_eq!(plan.steps.len(), 1);
        assert_eq!(
            cmd(&plan.steps[0]).argv,
            vec![
                "mkdir",
                "-p",
                "/tmp/out",
                "&&",
                "tar",
                "-xf",
                "/tmp/a.tar.gz",
                "-C",
                "/tmp/out"
            ]
        );
    }

    #[test]
    fn zip_entry_uses_unzip() {
        let module = ExtractModule;
        let manifest = manifest_with(vec![entry("/tmp/a.zip", "/tmp/out", None)]);
        let plan = module.plan("arch", &manifest, &Config::default()).unwrap();

        assert_eq!(plan.steps.len(), 1);
        assert_eq!(
            cmd(&plan.steps[0]).argv,
            vec![
                "mkdir",
                "-p",
                "/tmp/out",
                "&&",
                "unzip",
                "-o",
                "/tmp/a.zip",
                "-d",
                "/tmp/out"
            ]
        );
    }

    #[test]
    fn sevenz_entry_uses_7z() {
        let module = ExtractModule;
        let manifest = manifest_with(vec![entry("/tmp/a.7z", "/tmp/out", None)]);
        let plan = module.plan("rocky", &manifest, &Config::default()).unwrap();
        assert_eq!(plan.steps.len(), 1);
        assert_eq!(
            cmd(&plan.steps[0]).argv,
            vec![
                "mkdir",
                "-p",
                "/tmp/out",
                "&&",
                "7z",
                "x",
                "-y",
                "-o/tmp/out",
                "/tmp/a.7z"
            ]
        );
    }

    #[test]
    fn explicit_format_overrides_extension() {
        let module = ExtractModule;
        let manifest = manifest_with(vec![entry("/tmp/a.bin", "/tmp/out", Some("zip"))]);
        let plan = module
            .plan("fedora", &manifest, &Config::default())
            .unwrap();
        assert!(cmd(&plan.steps[0]).argv.contains(&"unzip".to_string()));
    }

    #[test]
    fn unknown_extension_errors() {
        let module = ExtractModule;
        let manifest = manifest_with(vec![entry("/tmp/a.rar", "/tmp/out", None)]);
        assert!(
            module
                .plan("fedora", &manifest, &Config::default())
                .is_err()
        );
    }

    #[test]
    fn mixed_formats_generate_steps_per_entry() {
        let module = ExtractModule;
        let manifest = manifest_with(vec![
            entry("/tmp/a.tar.gz", "/tmp/a-out", None),
            entry("/tmp/b.zip", "/tmp/b-out", None),
        ]);
        let plan = module
            .plan("fedora", &manifest, &Config::default())
            .unwrap();
        assert_eq!(plan.steps.len(), 2);
    }

    #[test]
    fn unsupported_distro_errors() {
        let module = ExtractModule;
        let manifest = manifest_with(vec![entry("/tmp/a.tar", "/tmp/out", None)]);
        assert!(
            module
                .plan("opensuse", &manifest, &Config::default())
                .is_err()
        );
    }
}
