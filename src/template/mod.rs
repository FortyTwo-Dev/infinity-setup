pub mod argv;
pub mod contract;
pub mod verbs;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, bail};

use crate::plan::{PlanStep, Step};
use crate::template::contract::{Contract, DistroSpec, VerbKind, VerbSpec};
use crate::template::verbs::{Verb, parse};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VerbValue {
    Flag(bool),
    List(Vec<String>),
    /// One item per entry, each item carrying named fields used as
    /// placeholders in the template (e.g. `@{url}`, `@{dest}`, `@@{sha256}`).
    Items(Vec<BTreeMap<String, String>>),
}

#[derive(Debug, Clone)]
pub struct TemplateSet {
    pub contract: Contract,
    /// Verb sets per template file name (e.g. "dnf.sh" -> verbs).
    pub templates: BTreeMap<String, BTreeMap<String, Verb>>,
}

impl TemplateSet {
    /// Load the module contract and the templates in `dir`: the files named by
    /// the distro entries, plus every other regular file of the directory (so
    /// a manifest entry can select its own template, e.g. `traefik.unit`).
    pub fn load(dir: &Path) -> Result<Self> {
        let contract = contract::load(dir)?;

        let mut templates = BTreeMap::new();
        for distro in &contract.distros {
            if !templates.contains_key(&distro.template) {
                templates.insert(distro.template.clone(), load_verbs(dir, &distro.template)?);
            }
        }
        let entries = fs::read_dir(dir).with_context(|| format!("reading {}", dir.display()))?;
        for entry in entries {
            let entry = entry?;
            if !entry.file_type()?.is_file() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if name == "contract.toml" || templates.contains_key(&name) {
                continue;
            }
            templates.insert(name.clone(), load_verbs(dir, &name)?);
        }

        Ok(TemplateSet {
            contract,
            templates,
        })
    }

    /// Find a distribution by id.
    pub fn distro(&self, id: &str) -> Option<&DistroSpec> {
        self.contract.distros.iter().find(|d| d.id == id)
    }

    /// Resolve a detected candidate id to a known distribution.
    pub fn resolve_candidate(&self, candidate: &str) -> Option<&DistroSpec> {
        self.contract
            .distros
            .iter()
            .find(|d| d.detect.iter().any(|c| c == candidate))
    }

    /// Find the distribution for the current machine from its candidates.
    pub fn detect(&self, candidates: &[String]) -> Option<&DistroSpec> {
        candidates.iter().find_map(|c| self.resolve_candidate(c))
    }

    /// Validate manifest values against the contract (ADR-0009): every name
    /// must be a declared verb — the error lists the known verbs, so a typo
    /// like `enabel` fails loudly — and the value variant must match the
    /// declared kind: `flag` <-> `Flag`, `list` <-> `List`/`Items`,
    /// `template` <-> `Items`.
    pub fn validate_values(&self, values: &BTreeMap<String, VerbValue>) -> Result<()> {
        for (name, value) in values {
            let Some(spec) = self.contract.verbs.get(name) else {
                let known = self
                    .contract
                    .verbs
                    .keys()
                    .map(String::as_str)
                    .collect::<Vec<_>>()
                    .join(", ");
                bail!(
                    "unknown verb `{name}` for module `{}` (known verbs: {known})",
                    self.contract.name
                );
            };
            let matches = matches!(
                (spec.kind, value),
                (VerbKind::Flag, VerbValue::Flag(_))
                    | (VerbKind::List, VerbValue::List(_) | VerbValue::Items(_))
                    | (VerbKind::Template, VerbValue::Items(_))
            );
            if !matches {
                bail!(
                    "verb `{name}` of module `{}` is declared `{}` in the contract but the manifest provides {}",
                    self.contract.name,
                    kind_name(spec.kind),
                    value_kind(value),
                );
            }
        }
        Ok(())
    }

    /// Assemble concrete steps for a distribution, following the contract
    /// order. Verbs missing from the template (e.g. `autoremove` on pacman) are
    /// silently skipped, as are inactive flags, empty lists and items whose
    /// fields do not cover every placeholder of the command. Template verbs
    /// are strict: an unknown placeholder, a missing `@dest` or an empty body
    /// is an error.
    pub fn steps_for(
        &self,
        distro: &DistroSpec,
        values: &BTreeMap<String, VerbValue>,
    ) -> Result<Vec<PlanStep>> {
        let template = distro.template.clone();
        self.steps_for_in(&template, values)
    }

    /// Same as [`TemplateSet::steps_for`], but renders the verbs of an explicit
    /// template file (used when a manifest entry selects its own template).
    pub fn steps_for_in(
        &self,
        template: &str,
        values: &BTreeMap<String, VerbValue>,
    ) -> Result<Vec<PlanStep>> {
        let verbs = self
            .templates
            .get(template)
            .ok_or_else(|| anyhow!("unknown template file: {template}"))?;

        let mut steps = Vec::new();
        for name in &self.contract.order {
            let Some(spec) = self.contract.verbs.get(name) else {
                continue;
            };
            let Some(value) = values.get(name) else {
                continue;
            };
            let Some(verb) = verbs.get(name) else {
                continue;
            };
            steps.extend(steps_for_verb(name, template, spec, value, verb)?);
        }
        Ok(steps)
    }
}

/// The contract-side name of a verb kind, for error messages.
fn kind_name(kind: VerbKind) -> &'static str {
    match kind {
        VerbKind::Flag => "flag",
        VerbKind::List => "list",
        VerbKind::Template => "template",
    }
}

/// A human-readable description of a value variant, for error messages.
fn value_kind(value: &VerbValue) -> &'static str {
    match value {
        VerbValue::Flag(_) => "a flag (boolean)",
        VerbValue::List(_) => "a list of strings",
        VerbValue::Items(_) => "items",
    }
}

/// Build the steps for one verb. A `List` value yields a single step whose
/// `@{packages}` placeholder expands to the whole list; an `Items` value yields
/// one step per item, each item's fields substituting the `@{placeholders}`.
/// A verb declared `strict` errors on an unbound placeholder instead of
/// skipping the step, and its `defaults` are merged into every item first
/// (ADR-0011).
fn steps_for_verb(
    name: &str,
    template: &str,
    spec: &VerbSpec,
    value: &VerbValue,
    verb: &Verb,
) -> Result<Vec<PlanStep>> {
    if spec.kind == VerbKind::Template {
        return render_template(name, template, spec, value, verb);
    }
    if verb.command.trim().is_empty() {
        return Ok(Vec::new());
    }

    let description = verb.description.clone().unwrap_or_else(|| name.to_string());
    let make = |command: String, subs: &BTreeMap<String, String>| -> Result<PlanStep> {
        let argv = crate::template::argv::tokenize(&command)
            .map_err(|e| anyhow!("verb `{name}` in `{template}`: {e}"))?;
        Ok(PlanStep::Command(Step {
            description: description.clone(),
            command,
            argv,
            shell: crate::template::argv::needs_shell(&verb.command),
            creates: verb_path(verb.creates.as_deref(), subs, name, template)?,
            unless: verb_guard(verb.unless.as_deref(), subs, name, template)?,
            sudo: verb.sudo,
            allowed_exit_codes: verb.exit_codes.clone(),
        }))
    };

    let steps = match (spec.kind, value) {
        (VerbKind::Flag, VerbValue::Flag(true)) => {
            vec![make(verb.command.clone(), &BTreeMap::new())?]
        }
        (VerbKind::Flag, VerbValue::Flag(false)) => Vec::new(),
        (VerbKind::List, VerbValue::List(list)) if !list.is_empty() => {
            let mut subs = BTreeMap::new();
            subs.insert("packages".to_string(), list.join(" "));
            match render_command(name, template, spec, &verb.command, &subs)? {
                Some(command) => vec![make(command, &subs)?],
                None => Vec::new(),
            }
        }
        (VerbKind::List, VerbValue::Items(items)) => {
            let mut steps = Vec::new();
            for item in items {
                let item = with_defaults(item, &spec.defaults);
                if let Some(command) = render_command(name, template, spec, &verb.command, &item)? {
                    steps.push(make(command, &item)?);
                }
            }
            steps
        }
        _ => Vec::new(),
    };
    Ok(steps)
}

/// Render a command verb for one substitution map. In strict mode an unbound
/// placeholder is an error naming the verb and the template; otherwise the
/// step is skipped (`None`), as ADR-0004 specifies.
fn render_command(
    name: &str,
    template: &str,
    spec: &VerbSpec,
    command: &str,
    subs: &BTreeMap<String, String>,
) -> Result<Option<String>> {
    // A command that runs through `sh -c` (the raw template contains an
    // operator) turns every substituted value into shell source. A value is
    // data, so it must not be able to introduce a command, a redirection or a
    // substitution: reject anything the shell would interpret. The shell
    // decision itself comes from the raw template, never from the value
    // (`Step::shell`), so a plain verb cannot be turned into a shell command
    // by a value containing an operator.
    if crate::template::argv::needs_shell(command) {
        for (key, value) in subs {
            if !is_safe_shell_value(value) {
                bail!(
                    "verb `{name}` in `{template}`: item field `{key}` contains characters unsafe in a shell command: `{value}`"
                );
            }
        }
    }
    if spec.strict {
        substitute_text(command, subs)
            .map(Some)
            .map_err(|e| anyhow!("verb `{name}` in `{template}`: {e}"))
    } else {
        Ok(substitute(command, subs))
    }
}

/// Whether a substituted value may appear in a command executed through a
/// shell: ASCII letters, digits, spaces and the punctuation that plain words,
/// paths, ids, comma lists and the space-joined package list use. Everything
/// the shell would interpret (quotes, `$`, backticks, `;`, `&`, `|`, `<`, `>`,
/// `\`, globs, braces, parentheses, newlines) is rejected.
fn is_safe_shell_value(value: &str) -> bool {
    value.chars().all(|c| {
        c.is_ascii_alphanumeric()
            || c == ' '
            || matches!(c, '_' | '-' | '.' | '/' | ':' | ',' | '=' | '@' | '%' | '+')
    })
}

/// Merge the contract defaults into one item: a field provided by the manifest
/// always wins over its default (ADR-0011).
fn with_defaults(
    item: &BTreeMap<String, String>,
    defaults: &BTreeMap<String, String>,
) -> BTreeMap<String, String> {
    if defaults.is_empty() {
        return item.clone();
    }
    let mut effective = defaults.clone();
    effective.extend(item.iter().map(|(key, value)| (key.clone(), value.clone())));
    effective
}

/// Render a `# @creates:` path template for one item.
fn verb_path(
    template_path: Option<&str>,
    subs: &BTreeMap<String, String>,
    name: &str,
    template: &str,
) -> Result<Option<PathBuf>> {
    template_path
        .map(|path| {
            substitute_text(path, subs)
                .map(PathBuf::from)
                .map_err(|e| anyhow!("verb `{name}` in `{template}` @creates: {e}"))
        })
        .transpose()
}

/// Render and tokenize a `# @unless:` guard command for one item.
fn verb_guard(
    template_command: Option<&str>,
    subs: &BTreeMap<String, String>,
    name: &str,
    template: &str,
) -> Result<Option<Vec<String>>> {
    template_command
        .map(|command| {
            let rendered = substitute_text(command, subs)
                .map_err(|e| anyhow!("verb `{name}` in `{template}` @unless: {e}"))?;
            if rendered.trim().is_empty() {
                bail!("verb `{name}` in `{template}` @unless: empty guard");
            }
            crate::template::argv::tokenize(&rendered)
                .map_err(|e| anyhow!("verb `{name}` in `{template}` @unless: {e}"))
        })
        .transpose()
}

/// Render a `template` verb: one `WriteStep` per item, with the body and the
/// `@dest` path substituted from the item's fields. Strict: an unknown
/// placeholder, a missing `@dest` or an empty body is a hard error.
fn render_template(
    name: &str,
    template: &str,
    spec: &VerbSpec,
    value: &VerbValue,
    verb: &Verb,
) -> Result<Vec<PlanStep>> {
    let VerbValue::Items(items) = value else {
        return Ok(Vec::new());
    };
    let dest_tpl = verb
        .dest
        .as_ref()
        .ok_or_else(|| anyhow!("template verb `{name}` in `{template}` has no @dest"))?;
    if verb.body.trim().is_empty() {
        bail!("template verb `{name}` in `{template}` has an empty body");
    }

    let mut steps = Vec::new();
    for item in items {
        let item = with_defaults(item, &spec.defaults);
        let content = substitute_text(&verb.body, &item)
            .map_err(|e| anyhow!("template verb `{name}` in `{template}`: {e}"))?;
        let dest = substitute_text(dest_tpl, &item)
            .map_err(|e| anyhow!("template verb `{name}` in `{template}` @dest: {e}"))?;
        let description = match &verb.description {
            Some(d) => substitute_text(d, &item)
                .map_err(|e| anyhow!("template verb `{name}` in `{template}` @description: {e}"))?,
            None => name.to_string(),
        };
        steps.push(PlanStep::Write(crate::plan::WriteStep {
            description,
            dest,
            content,
            block: item.get("block").cloned(),
            mode: item.get("mode").cloned(),
            owner: item.get("owner").cloned(),
            sudo: verb.sudo,
        }));
    }
    Ok(steps)
}

/// Substitute each `@{key}` placeholder in `text` with the matching value of
/// `subs`, wherever it appears (not only as a whole word). Literal `{` and
/// `}` are ordinary characters. Errors on an unclosed `@{` or an unknown
/// placeholder, naming the key.
pub fn substitute_text(text: &str, subs: &BTreeMap<String, String>) -> Result<String> {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("@{") {
        out.push_str(&rest[..start]);
        let Some(close) = rest[start..].find('}') else {
            bail!("unclosed `@{{` in template text: {text}");
        };
        let key = &rest[start + 2..start + close];
        let value = subs
            .get(key)
            .ok_or_else(|| anyhow!("unknown placeholder @{{{key}}}"))?;
        out.push_str(value);
        rest = &rest[start + close + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

/// Read and parse one template file of a module directory.
fn load_verbs(dir: &Path, name: &str) -> Result<BTreeMap<String, Verb>> {
    let path = dir.join(name);
    let content =
        fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    parse(&content)
}

/// Substitute each `@{key}` placeholder in `command` with the matching value
/// of `subs`, wherever it appears inside a word (whole-word `@{packages}` as
/// well as inline `--add-forward-port=port=@{port}:proto=@{proto}`). Literal
/// `{` and `}` are ordinary characters. Returns `None` when a placeholder has
/// no matching key (the step is then skipped); an unclosed `@{` is kept
/// literally, mirroring the strict mode's hard error.
fn substitute(command: &str, subs: &BTreeMap<String, String>) -> Option<String> {
    let mut out = String::with_capacity(command.len());
    let mut rest = command;
    while let Some(start) = rest.find("@{") {
        out.push_str(&rest[..start]);
        let Some(close) = rest[start..].find('}') else {
            // Unclosed `@{`: keep the rest of the command literally.
            out.push_str(&rest[start..]);
            return Some(out);
        };
        let key = &rest[start + 2..start + close];
        out.push_str(subs.get(key)?);
        rest = &rest[start + close + 1..];
    }
    out.push_str(rest);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cmd(step: &PlanStep) -> &Step {
        step.as_command().expect("expected a command step")
    }

    fn set() -> TemplateSet {
        let contract = contract::parse(
            "name = \"packages\"\norder = [\"update\", \"install\", \"autoremove\"]\n\n\
             [[distros]]\nid = \"fedora\"\nmanager = \"dnf\"\ntemplate = \"dnf.sh\"\ndetect = [\"fedora\"]\n\n\
             [verbs.update]\nkind = \"flag\"\n\n\
             [verbs.install]\nkind = \"list\"\n\n\
             [verbs.autoremove]\nkind = \"flag\"\n",
        )
        .unwrap();

        let mut templates = BTreeMap::new();
        let mut verbs = BTreeMap::new();
        verbs.insert(
            "install".to_string(),
            Verb {
                name: "install".into(),
                description: None,
                sudo: true,
                exit_codes: vec![],
                creates: None,
                unless: None,
                command: "dnf install -y @{packages}".into(),
                dest: None,
                body: "dnf install -y @{packages}".into(),
            },
        );
        verbs.insert(
            "update".to_string(),
            Verb {
                name: "update".into(),
                description: None,
                sudo: false,
                exit_codes: vec![100],
                creates: None,
                unless: None,
                command: "dnf check-update".into(),
                dest: None,
                body: "dnf check-update".into(),
            },
        );
        templates.insert("dnf.sh".to_string(), verbs);

        TemplateSet {
            contract,
            templates,
        }
    }

    fn values() -> BTreeMap<String, VerbValue> {
        let mut values = BTreeMap::new();
        values.insert("update".to_string(), VerbValue::Flag(true));
        values.insert(
            "install".to_string(),
            VerbValue::List(vec!["git".to_string(), "curl".to_string()]),
        );
        values
    }

    #[test]
    fn assembles_steps_in_contract_order() {
        let set = set();
        let distro = set.distro("fedora").unwrap();
        let steps = set.steps_for(distro, &values()).unwrap();

        assert_eq!(steps.len(), 2);
        assert_eq!(cmd(&steps[0]).argv, vec!["dnf", "check-update"]);
        assert_eq!(
            cmd(&steps[1]).argv,
            vec!["dnf", "install", "-y", "git", "curl"]
        );
    }

    #[test]
    fn resolves_candidate_via_detect() {
        let set = set();
        assert_eq!(set.resolve_candidate("fedora").unwrap().id, "fedora");
        assert!(set.resolve_candidate("rhel").is_none());
    }

    #[test]
    fn detects_first_matching_candidate() {
        let set = set();
        let candidates = vec!["pop".to_string(), "fedora".to_string()];
        assert_eq!(set.detect(&candidates).unwrap().id, "fedora");
        assert!(set.detect(&["gentoo".to_string()]).is_none());
    }

    #[test]
    fn skips_inactive_flags_and_empty_lists() {
        let set = set();
        let mut values = BTreeMap::new();
        values.insert("update".to_string(), VerbValue::Flag(false));
        values.insert("install".to_string(), VerbValue::List(vec![]));

        let distro = set.distro("fedora").unwrap();
        assert!(set.steps_for(distro, &values).unwrap().is_empty());
    }

    #[test]
    fn skips_verb_missing_from_template() {
        let set = set();
        let mut values = values();
        values.insert("autoremove".to_string(), VerbValue::Flag(true));

        let distro = set.distro("fedora").unwrap();
        let steps = set.steps_for(distro, &values).unwrap();
        // autoremove is declared in the contract but absent from the template.
        assert_eq!(steps.len(), 2);
    }

    #[test]
    fn substitute_expands_packages_list() {
        let mut subs = BTreeMap::new();
        subs.insert("packages".to_string(), "git curl".to_string());
        assert_eq!(
            substitute("dnf install -y @{packages}", &subs),
            Some("dnf install -y git curl".to_string())
        );
        assert_eq!(
            substitute("dnf check-update", &BTreeMap::new()),
            Some("dnf check-update".to_string())
        );
    }

    #[test]
    fn substitute_expands_item_placeholders() {
        let mut item = BTreeMap::new();
        item.insert("url".to_string(), "https://example.com/f".to_string());
        item.insert("dest".to_string(), "/tmp/f".to_string());
        assert_eq!(
            substitute("curl -fSL -o @{dest} @{url}", &item),
            Some("curl -fSL -o /tmp/f https://example.com/f".to_string())
        );
    }

    #[test]
    fn substitute_expands_inline_placeholders_inside_a_word() {
        let mut item = BTreeMap::new();
        item.insert("port".to_string(), "443".to_string());
        item.insert("proto".to_string(), "tcp".to_string());
        item.insert("to_port".to_string(), "8443".to_string());
        assert_eq!(
            substitute(
                "firewall-cmd --permanent --add-forward-port=port=@{port}:proto=@{proto}:toport=@{to_port}",
                &item
            ),
            Some(
                "firewall-cmd --permanent --add-forward-port=port=443:proto=tcp:toport=8443"
                    .to_string()
            )
        );
    }

    #[test]
    fn substitute_keeps_unclosed_brace_literally() {
        let mut subs = BTreeMap::new();
        subs.insert("a".to_string(), "1".to_string());
        assert_eq!(
            substitute("echo @{a} @{oops", &subs),
            Some("echo 1 @{oops".to_string())
        );
    }

    #[test]
    fn substitute_returns_none_on_missing_placeholder() {
        let item = BTreeMap::new();
        assert_eq!(substitute("curl -o @{dest} @{url}", &item), None);
    }

    #[test]
    fn substitute_keeps_literal_braces_in_command() {
        let mut subs = BTreeMap::new();
        subs.insert("a".to_string(), "1".to_string());
        // Literal { and } are ordinary characters in a command word.
        assert_eq!(
            substitute("echo {json} @{a} {x}", &subs),
            Some("echo {json} 1 {x}".to_string())
        );
    }

    #[test]
    fn items_generate_one_step_per_entry() {
        let mut contract = set().contract;
        contract.order = vec!["fetch".to_string()];
        contract.verbs.insert(
            "fetch".to_string(),
            VerbSpec {
                kind: VerbKind::List,
                strict: false,
                defaults: BTreeMap::new(),
            },
        );

        let mut verb = BTreeMap::new();
        verb.insert(
            "fetch".to_string(),
            Verb {
                name: "fetch".into(),
                description: Some("Download".into()),
                sudo: false,
                exit_codes: vec![],
                creates: None,
                unless: None,
                command: "curl -fSL -o @{dest} @{url}".into(),
                dest: None,
                body: "curl -fSL -o @{dest} @{url}".into(),
            },
        );
        let mut templates = BTreeMap::new();
        templates.insert("dnf.sh".to_string(), verb);
        let set = TemplateSet {
            contract,
            templates,
        };

        let mut item1 = BTreeMap::new();
        item1.insert("url".to_string(), "https://a".to_string());
        item1.insert("dest".to_string(), "/tmp/a".to_string());
        let mut item2 = BTreeMap::new();
        item2.insert("url".to_string(), "https://b".to_string());
        item2.insert("dest".to_string(), "/tmp/b".to_string());

        let mut values = BTreeMap::new();
        values.insert("fetch".to_string(), VerbValue::Items(vec![item1, item2]));

        let distro = set.distro("fedora").unwrap();
        let steps = set.steps_for(distro, &values).unwrap();
        assert_eq!(steps.len(), 2);
        assert_eq!(
            cmd(&steps[0]).argv,
            vec!["curl", "-fSL", "-o", "/tmp/a", "https://a"]
        );
        assert_eq!(
            cmd(&steps[1]).argv,
            vec!["curl", "-fSL", "-o", "/tmp/b", "https://b"]
        );
    }

    #[test]
    fn items_skip_entries_with_missing_placeholder() {
        let mut contract = set().contract;
        contract.order = vec!["verify".to_string()];
        contract.verbs.insert(
            "verify".to_string(),
            VerbSpec {
                kind: VerbKind::List,
                strict: false,
                defaults: BTreeMap::new(),
            },
        );

        let mut verb = BTreeMap::new();
        verb.insert(
            "verify".to_string(),
            Verb {
                name: "verify".into(),
                description: None,
                sudo: false,
                exit_codes: vec![],
                creates: None,
                unless: None,
                command: "echo @{sha256} @{dest} | sha256sum -c -".into(),
                dest: None,
                body: "echo @{sha256} @{dest} | sha256sum -c -".into(),
            },
        );
        let mut templates = BTreeMap::new();
        templates.insert("dnf.sh".to_string(), verb);
        let set = TemplateSet {
            contract,
            templates,
        };

        let mut with_sha = BTreeMap::new();
        with_sha.insert("dest".to_string(), "/tmp/a".to_string());
        with_sha.insert("sha256".to_string(), "abc".to_string());
        let mut without_sha = BTreeMap::new();
        without_sha.insert("dest".to_string(), "/tmp/b".to_string());

        let mut values = BTreeMap::new();
        values.insert(
            "verify".to_string(),
            VerbValue::Items(vec![with_sha, without_sha]),
        );

        let distro = set.distro("fedora").unwrap();
        let steps = set.steps_for(distro, &values).unwrap();
        // The entry without sha256 is skipped.
        assert_eq!(steps.len(), 1);
        assert_eq!(
            cmd(&steps[0]).argv,
            vec!["echo", "abc", "/tmp/a", "|", "sha256sum", "-c", "-"]
        );
    }

    fn strict_set() -> TemplateSet {
        let contract = contract::parse(
            "name = \"users\"\norder = [\"user-subuid\"]\n\n\
             [[distros]]\nid = \"fedora\"\nmanager = \"shadow-utils\"\ntemplate = \"users.sh\"\ndetect = [\"fedora\"]\n\n\
             [verbs.user-subuid]\nkind = \"list\"\nstrict = true\n\n\
             [verbs.user-subuid.defaults]\nstart = \"100000\"\nend = \"165535\"\n",
        )
        .unwrap();

        let mut verbs = BTreeMap::new();
        verbs.insert(
            "user-subuid".to_string(),
            Verb {
                name: "user-subuid".into(),
                description: None,
                sudo: true,
                exit_codes: vec![],
                creates: None,
                unless: None,
                command: "usermod --add-subuids @{start}-@{end} @{name}".into(),
                dest: None,
                body: "usermod --add-subuids @{start}-@{end} @{name}".into(),
            },
        );
        let mut templates = BTreeMap::new();
        templates.insert("users.sh".to_string(), verbs);
        TemplateSet {
            contract,
            templates,
        }
    }

    fn strict_item() -> BTreeMap<String, String> {
        BTreeMap::from([("name".to_string(), "appmgr".to_string())])
    }

    fn strict_values() -> BTreeMap<String, VerbValue> {
        BTreeMap::from([(
            "user-subuid".to_string(),
            VerbValue::Items(vec![strict_item()]),
        )])
    }

    #[test]
    fn defaults_fill_missing_item_fields() {
        let set = strict_set();
        let distro = set.distro("fedora").unwrap();
        let steps = set.steps_for(distro, &strict_values()).unwrap();

        assert_eq!(steps.len(), 1);
        assert_eq!(
            cmd(&steps[0]).argv,
            vec!["usermod", "--add-subuids", "100000-165535", "appmgr"]
        );
    }

    #[test]
    fn item_fields_win_over_defaults() {
        let set = strict_set();
        let item = BTreeMap::from([
            ("name".to_string(), "appmgr".to_string()),
            ("start".to_string(), "200000".to_string()),
            ("end".to_string(), "265535".to_string()),
        ]);
        let values = BTreeMap::from([("user-subuid".to_string(), VerbValue::Items(vec![item]))]);
        let distro = set.distro("fedora").unwrap();
        let steps = set.steps_for(distro, &values).unwrap();

        assert_eq!(
            cmd(&steps[0]).argv,
            vec!["usermod", "--add-subuids", "200000-265535", "appmgr"]
        );
    }

    #[test]
    fn strict_verb_errors_on_unbound_placeholder() {
        let mut set = strict_set();
        set.contract
            .verbs
            .get_mut("user-subuid")
            .unwrap()
            .defaults
            .clear();
        let item = BTreeMap::from([
            ("name".to_string(), "appmgr".to_string()),
            ("start".to_string(), "100000".to_string()),
        ]);
        let values = BTreeMap::from([("user-subuid".to_string(), VerbValue::Items(vec![item]))]);
        let distro = set.distro("fedora").unwrap();
        let err = set.steps_for(distro, &values).unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("unknown placeholder @{end}"), "got: {msg}");
        assert!(msg.contains("user-subuid"), "got: {msg}");
        assert!(msg.contains("users.sh"), "got: {msg}");
    }

    #[test]
    fn defaults_fill_only_the_missing_field() {
        let set = strict_set();
        let distro = set.distro("fedora").unwrap();

        for (item, expected) in [
            (
                BTreeMap::from([
                    ("name".to_string(), "appmgr".to_string()),
                    ("start".to_string(), "200000".to_string()),
                ]),
                "200000-165535",
            ),
            (
                BTreeMap::from([
                    ("name".to_string(), "appmgr".to_string()),
                    ("end".to_string(), "265535".to_string()),
                ]),
                "100000-265535",
            ),
        ] {
            let values =
                BTreeMap::from([("user-subuid".to_string(), VerbValue::Items(vec![item]))]);
            let steps = set.steps_for(distro, &values).unwrap();
            assert_eq!(
                cmd(&steps[0]).argv,
                vec!["usermod", "--add-subuids", expected, "appmgr"]
            );
        }
    }

    #[test]
    fn strict_verb_errors_on_unclosed_placeholder() {
        let mut set = strict_set();
        set.templates
            .get_mut("users.sh")
            .unwrap()
            .get_mut("user-subuid")
            .unwrap()
            .command = "echo @{name".into();
        let distro = set.distro("fedora").unwrap();
        let err = set.steps_for(distro, &strict_values()).unwrap_err();
        assert!(err.to_string().contains("unclosed `@{`"), "got: {err}");
    }

    fn plain_set() -> TemplateSet {
        let contract = contract::parse(
            "name = \"users\"\norder = [\"user\"]\n\n\
             [[distros]]\nid = \"fedora\"\nmanager = \"shadow-utils\"\ntemplate = \"users.sh\"\ndetect = [\"fedora\"]\n\n\
             [verbs.user]\nkind = \"list\"\nstrict = true\n",
        )
        .unwrap();
        let mut verbs = BTreeMap::new();
        verbs.insert(
            "user".to_string(),
            Verb {
                name: "user".into(),
                description: None,
                sudo: true,
                exit_codes: vec![],
                creates: None,
                unless: None,
                command: "useradd -m -U @{name}".into(),
                dest: None,
                body: "useradd -m -U @{name}".into(),
            },
        );
        let mut templates = BTreeMap::new();
        templates.insert("users.sh".to_string(), verbs);
        TemplateSet {
            contract,
            templates,
        }
    }

    #[test]
    fn shell_command_rejects_an_unsafe_item_value() {
        let mut set = strict_set();
        set.templates
            .get_mut("users.sh")
            .unwrap()
            .get_mut("user-subuid")
            .unwrap()
            .command =
            "test -e /etc/subuid || usermod --add-subuids @{start}-@{end} @{name}".into();
        let item = BTreeMap::from([
            ("name".to_string(), "appmgr".to_string()),
            ("start".to_string(), "100000".to_string()),
            ("end".to_string(), "165535; touch /tmp/pwned".to_string()),
        ]);
        let values = BTreeMap::from([("user-subuid".to_string(), VerbValue::Items(vec![item]))]);
        let distro = set.distro("fedora").unwrap();
        let err = set.steps_for(distro, &values).unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("unsafe in a shell command"), "got: {msg}");
        assert!(msg.contains("`end`"), "got: {msg}");
    }

    #[test]
    fn plain_command_keeps_an_operator_value_out_of_shell() {
        let set = plain_set();
        let item = BTreeMap::from([("name".to_string(), "appmgr; touch /tmp/pwned".to_string())]);
        let values = BTreeMap::from([("user".to_string(), VerbValue::Items(vec![item]))]);
        let distro = set.distro("fedora").unwrap();
        let steps = set.steps_for(distro, &values).unwrap();

        let step = cmd(&steps[0]);
        assert!(!step.shell, "a plain template must not run through a shell");
        assert!(
            step.argv.contains(&"appmgr;".to_string()),
            "the value must stay one argument: {:?}",
            step.argv
        );
    }

    #[test]
    fn creates_and_unless_directives_render_per_item() {
        let mut set = plain_set();
        {
            let verb = set
                .templates
                .get_mut("users.sh")
                .unwrap()
                .get_mut("user")
                .unwrap();
            verb.creates = Some("@{home}/done".into());
            verb.unless = Some("test -f @{home}/marker".into());
        }
        let item = BTreeMap::from([
            ("name".to_string(), "appmgr".to_string()),
            ("home".to_string(), "/home/appmgr".to_string()),
        ]);
        let values = BTreeMap::from([("user".to_string(), VerbValue::Items(vec![item]))]);
        let distro = set.distro("fedora").unwrap();
        let steps = set.steps_for(distro, &values).unwrap();

        let step = cmd(&steps[0]);
        assert_eq!(
            step.creates,
            Some(std::path::PathBuf::from("/home/appmgr/done"))
        );
        assert_eq!(
            step.unless,
            Some(vec![
                "test".to_string(),
                "-f".to_string(),
                "/home/appmgr/marker".to_string()
            ])
        );
    }

    #[test]
    fn creates_directive_with_an_unbound_placeholder_errors() {
        let mut set = plain_set();
        set.templates
            .get_mut("users.sh")
            .unwrap()
            .get_mut("user")
            .unwrap()
            .creates = Some("@{nope}".into());
        let item = BTreeMap::from([("name".to_string(), "appmgr".to_string())]);
        let values = BTreeMap::from([("user".to_string(), VerbValue::Items(vec![item]))]);
        let distro = set.distro("fedora").unwrap();
        let err = set.steps_for(distro, &values).unwrap_err();
        assert!(err.to_string().contains("@creates"), "got: {err}");
    }

    #[test]
    fn empty_unless_guard_errors() {
        let mut set = plain_set();
        set.templates
            .get_mut("users.sh")
            .unwrap()
            .get_mut("user")
            .unwrap()
            .unless = Some(String::new());
        let item = BTreeMap::from([("name".to_string(), "appmgr".to_string())]);
        let values = BTreeMap::from([("user".to_string(), VerbValue::Items(vec![item]))]);
        let distro = set.distro("fedora").unwrap();
        let err = set.steps_for(distro, &values).unwrap_err();
        assert!(err.to_string().contains("empty guard"), "got: {err}");
    }

    #[test]
    fn template_defaults_fill_body_dest_and_description() {
        let mut set = template_set();
        {
            let spec = set.contract.verbs.get_mut("container").unwrap();
            spec.defaults.insert(
                "image".to_string(),
                "docker.io/default@sha256:def".to_string(),
            );
            spec.defaults
                .insert("home".to_string(), "/home/default".to_string());
        }
        set.templates
            .get_mut("app.unit")
            .unwrap()
            .get_mut("container")
            .unwrap()
            .description = Some("Container @{image}".into());

        let mut item = quadlet_item();
        item.remove("image");
        item.remove("home");
        let values = BTreeMap::from([("container".to_string(), VerbValue::Items(vec![item]))]);
        let steps = set.steps_for_in("app.unit", &values).unwrap();

        let PlanStep::Write(write) = &steps[0] else {
            panic!("expected a write step")
        };
        assert!(
            write.content.contains("Image=docker.io/default@sha256:def"),
            "got: {}",
            write.content
        );
        assert_eq!(
            write.dest,
            "/home/default/.config/containers/systemd/traefik.container"
        );
        assert_eq!(write.description, "Container docker.io/default@sha256:def");
    }

    fn template_set() -> TemplateSet {
        let contract = contract::parse(
            "name = \"quadlet\"\norder = [\"socket\", \"container\"]\n\n\
             [[distros]]\nid = \"fedora\"\nmanager = \"quadlet\"\ntemplate = \"app.unit\"\ndetect = [\"fedora\"]\n\n\
             [verbs.socket]\nkind = \"template\"\n\n\
             [verbs.container]\nkind = \"template\"\n",
        )
        .unwrap();

        let mut verbs = BTreeMap::new();
        verbs.insert(
            "socket".to_string(),
            Verb {
                name: "socket".into(),
                description: Some("Socket unit".into()),
                dest: Some("@{home}/.config/containers/systemd/@{name}.socket".into()),
                sudo: false,
                exit_codes: vec![],
                creates: None,
                unless: None,
                command: "WantedBy=sockets.target".into(),
                body: "[Socket]\n@{listen_lines}\n[Install]\nWantedBy=sockets.target".into(),
            },
        );
        verbs.insert(
            "container".to_string(),
            Verb {
                name: "container".into(),
                description: None,
                dest: Some("@{home}/.config/containers/systemd/@{name}.container".into()),
                sudo: false,
                exit_codes: vec![],
                creates: None,
                unless: None,
                command: "WantedBy=default.target".into(),
                body: "[Container]\nImage=@{image}\nContainerName=@{name}".into(),
            },
        );
        let mut templates = BTreeMap::new();
        templates.insert("app.unit".to_string(), verbs);

        TemplateSet {
            contract,
            templates,
        }
    }

    fn quadlet_item() -> BTreeMap<String, String> {
        let mut item = BTreeMap::new();
        item.insert("name".to_string(), "traefik".to_string());
        item.insert("home".to_string(), "/home/test".to_string());
        item.insert(
            "image".to_string(),
            "docker.io/traefik:v3.4@sha256:abc".to_string(),
        );
        item.insert(
            "listen_lines".to_string(),
            "ListenStream=8080\nListenDatagram=8443".to_string(),
        );
        item
    }

    fn template_values() -> BTreeMap<String, VerbValue> {
        let mut values = BTreeMap::new();
        let item = quadlet_item();
        values.insert("socket".to_string(), VerbValue::Items(vec![item.clone()]));
        values.insert("container".to_string(), VerbValue::Items(vec![item]));
        values
    }

    #[test]
    fn template_verbs_render_write_steps() {
        let set = template_set();
        let distro = set.distro("fedora").unwrap();
        let steps = set.steps_for(distro, &template_values()).unwrap();

        assert_eq!(steps.len(), 2);
        let PlanStep::Write(socket) = &steps[0] else {
            panic!("expected a write step")
        };
        assert_eq!(
            socket.dest,
            "/home/test/.config/containers/systemd/traefik.socket"
        );
        assert_eq!(
            socket.content,
            "[Socket]\nListenStream=8080\nListenDatagram=8443\n[Install]\nWantedBy=sockets.target"
        );
        let PlanStep::Write(container) = &steps[1] else {
            panic!("expected a write step")
        };
        assert!(
            container
                .content
                .contains("Image=docker.io/traefik:v3.4@sha256:abc")
        );
        assert!(container.content.contains("ContainerName=traefik"));
    }

    #[test]
    fn template_verb_unknown_placeholder_errors() {
        let set = template_set();
        let mut values = template_values();
        let mut item = quadlet_item();
        item.remove("image");
        values.insert("container".to_string(), VerbValue::Items(vec![item]));

        let distro = set.distro("fedora").unwrap();
        let err = set.steps_for(distro, &values).unwrap_err();
        assert!(err.to_string().contains("unknown placeholder @{image}"));
    }

    #[test]
    fn template_verb_missing_dest_errors() {
        let mut set = template_set();
        set.templates
            .get_mut("app.unit")
            .unwrap()
            .get_mut("container")
            .unwrap()
            .dest = None;

        let distro = set.distro("fedora").unwrap();
        let err = set.steps_for(distro, &template_values()).unwrap_err();
        assert!(err.to_string().contains("has no @dest"));
    }

    #[test]
    fn template_verb_empty_body_errors() {
        let mut set = template_set();
        let verb = set
            .templates
            .get_mut("app.unit")
            .unwrap()
            .get_mut("socket")
            .unwrap();
        verb.body = String::new();
        verb.command = String::new();

        let distro = set.distro("fedora").unwrap();
        let err = set.steps_for(distro, &template_values()).unwrap_err();
        assert!(err.to_string().contains("empty body"));
    }

    #[test]
    fn steps_for_in_unknown_template_errors() {
        let set = template_set();
        let err = set.steps_for_in("nope.unit", &BTreeMap::new()).unwrap_err();
        assert!(err.to_string().contains("unknown template file: nope.unit"));
    }

    #[test]
    fn validate_values_accepts_matching_kinds() {
        let set = set();
        let mut values = BTreeMap::new();
        values.insert("update".to_string(), VerbValue::Flag(true));
        values.insert(
            "install".to_string(),
            VerbValue::List(vec!["git".to_string()]),
        );
        assert!(set.validate_values(&values).is_ok());

        // A `list` verb also accepts items.
        let mut values = BTreeMap::new();
        values.insert(
            "install".to_string(),
            VerbValue::Items(vec![BTreeMap::new()]),
        );
        assert!(set.validate_values(&values).is_ok());

        // A `template` verb accepts items.
        let set = template_set();
        let mut values = BTreeMap::new();
        values.insert("socket".to_string(), VerbValue::Items(vec![quadlet_item()]));
        assert!(set.validate_values(&values).is_ok());

        // An empty map is valid.
        assert!(set.validate_values(&BTreeMap::new()).is_ok());
    }

    #[test]
    fn validate_values_unknown_verb_lists_known_verbs() {
        let set = set();
        let mut values = BTreeMap::new();
        values.insert("enabel".to_string(), VerbValue::List(vec![]));
        let err = set.validate_values(&values).unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("unknown verb `enabel`"), "got: {msg}");
        for known in ["update", "install", "autoremove"] {
            assert!(msg.contains(known), "known verb {known} missing: {msg}");
        }
    }

    #[test]
    fn validate_values_kind_mismatch_errors() {
        let set = set();
        // Flag value for a list verb.
        let mut values = BTreeMap::new();
        values.insert("install".to_string(), VerbValue::Flag(true));
        let err = set.validate_values(&values).unwrap_err();
        assert!(err.to_string().contains("`install`"), "got: {err}");
        assert!(err.to_string().contains("`list`"), "got: {err}");
        assert!(err.to_string().contains("flag"), "got: {err}");

        // List value for a flag verb.
        let mut values = BTreeMap::new();
        values.insert("update".to_string(), VerbValue::List(vec!["x".to_string()]));
        let err = set.validate_values(&values).unwrap_err();
        assert!(err.to_string().contains("`update`"), "got: {err}");
        assert!(err.to_string().contains("`flag`"), "got: {err}");

        // Items value for a flag verb.
        let mut values = BTreeMap::new();
        values.insert(
            "autoremove".to_string(),
            VerbValue::Items(vec![BTreeMap::new()]),
        );
        assert!(set.validate_values(&values).is_err());

        // List value for a template verb (only items are valid).
        let set = template_set();
        let mut values = BTreeMap::new();
        values.insert("socket".to_string(), VerbValue::List(vec!["x".to_string()]));
        let err = set.validate_values(&values).unwrap_err();
        assert!(err.to_string().contains("`template`"), "got: {err}");
    }

    #[test]
    fn substitute_text_replaces_placeholders_anywhere() {
        let mut subs = BTreeMap::new();
        subs.insert("image".to_string(), "img@sha256:x".to_string());
        subs.insert("name".to_string(), "traefik".to_string());
        assert_eq!(
            substitute_text("Image=@{image}\nContainerName=@{name}", &subs).unwrap(),
            "Image=img@sha256:x\nContainerName=traefik"
        );
    }

    #[test]
    fn substitute_text_errors_on_unknown_placeholder() {
        let err = substitute_text("Image=@{image}", &BTreeMap::new()).unwrap_err();
        assert!(err.to_string().contains("unknown placeholder @{image}"));
    }

    #[test]
    fn substitute_text_errors_on_unclosed_at_brace() {
        let mut subs = BTreeMap::new();
        subs.insert("a".to_string(), "1".to_string());
        let err = substitute_text("@{a", &subs).unwrap_err();
        assert!(err.to_string().contains("unclosed `@{`"), "got: {err}");
    }

    #[test]
    fn substitute_text_keeps_literal_braces() {
        let mut subs = BTreeMap::new();
        subs.insert("b".to_string(), "2".to_string());
        // A JSON/YAML snippet with literal braces plus one @{...} reference.
        assert_eq!(
            substitute_text("{\"a\": @{b}, \"nested\": {\"x\": 1}}", &subs).unwrap(),
            "{\"a\": 2, \"nested\": {\"x\": 1}}"
        );
    }

    #[test]
    fn substitute_text_ignores_at_without_brace() {
        let subs = BTreeMap::new();
        assert_eq!(
            substitute_text("mail user@host, image@sha256:abc", &subs).unwrap(),
            "mail user@host, image@sha256:abc"
        );
    }

    #[test]
    fn substitute_text_leaves_text_without_placeholders_untouched() {
        assert_eq!(
            substitute_text("[Unit]\nDescription=plain", &BTreeMap::new()).unwrap(),
            "[Unit]\nDescription=plain"
        );
    }

    #[test]
    fn every_shipped_contract_supports_rocky() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("templates");
        for module in [
            "packages",
            "download",
            "extract",
            "file",
            "firewalld",
            "quadlet",
            "systemd",
            "users",
        ] {
            let set = TemplateSet::load(&root.join(module)).unwrap();
            assert!(
                set.resolve_candidate("rocky").is_some(),
                "contract {module} does not declare rocky"
            );
        }
    }
}
