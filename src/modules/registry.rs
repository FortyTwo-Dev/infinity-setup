use crate::modules::Module;
use crate::modules::download::DownloadModule;
use crate::modules::extract::ExtractModule;
use crate::modules::file::FileModule;
use crate::modules::packages::PackagesModule;

/// Return every registered module, in execution order.
pub fn all_modules() -> Vec<Box<dyn Module>> {
    vec![
        Box::new(PackagesModule),
        Box::new(DownloadModule),
        Box::new(ExtractModule),
        Box::new(FileModule),
    ]
}
