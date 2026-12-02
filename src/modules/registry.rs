use crate::modules::Module;
use crate::modules::cleanup::CleanupModule;
use crate::modules::command::CommandModule;
use crate::modules::download::DownloadModule;
use crate::modules::extract::ExtractModule;
use crate::modules::file::FileModule;
use crate::modules::firewalld::FirewalldModule;
use crate::modules::git::GitModule;
use crate::modules::packages::PackagesModule;
use crate::modules::podman::PodmanModule;
use crate::modules::probe::ProbeModule;
use crate::modules::quadlet::QuadletModule;
use crate::modules::restic::ResticModule;
use crate::modules::systemd::SystemdModule;
use crate::modules::tls::TlsModule;
use crate::modules::users::UsersModule;

/// Return every registered module, in execution order.
pub fn all_modules() -> Vec<Box<dyn Module>> {
    vec![
        Box::new(PackagesModule),
        Box::new(UsersModule),
        Box::new(DownloadModule),
        Box::new(ExtractModule),
        Box::new(GitModule),
        Box::new(FileModule),
        Box::new(TlsModule),
        Box::new(PodmanModule),
        Box::new(QuadletModule),
        Box::new(SystemdModule),
        Box::new(FirewalldModule),
        Box::new(CommandModule),
        Box::new(ProbeModule),
        Box::new(ResticModule),
        Box::new(CleanupModule),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modules_run_in_execution_order() {
        let names = all_modules()
            .iter()
            .map(|module| module.name().to_string())
            .collect::<Vec<_>>();
        assert_eq!(
            names,
            [
                "packages",
                "users",
                "download",
                "extract",
                "git",
                "file",
                "tls",
                "podman",
                "quadlet",
                "systemd",
                "firewalld",
                "command",
                "probe",
                "restic",
                "cleanup",
            ]
        );
    }
}
