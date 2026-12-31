use tt_core::Environment;

use super::*;

#[test]
fn every_tool_is_registered_in_the_order_of_the_catalog() {
    let folder = tempfile::TempDir::new().expect("temp folder");
    let environment = Environment {
        data_dir: Some(folder.path().into()),
        ..Environment::default()
    };
    let paths = AppPaths::resolve(&environment).expect("paths");
    let (modules, _) = create(&paths);
    let ids: Vec<ModuleId> = modules.iter().map(|module| module.id()).collect();
    assert_eq!(ids, catalog::TOOLS);
}
