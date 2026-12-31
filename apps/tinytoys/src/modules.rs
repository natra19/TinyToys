//! The tools the app runs.

use std::rc::Rc;

use advanced_copy::AdvancedCopy;
use always_on_top::AlwaysOnTopModule;
use awake::AwakeModule;
use color_picker::ColorPickerModule;
use compare_format::CompareModule;
use converter::ConverterModule;
use desk_notes::DeskNotes;
use http_client::HttpClientModule;
use performance::PerformanceModule;
use screen_capture::ScreenCaptureModule;
use tt_core::{AppPaths, Module, ModuleId};

use crate::catalog;

/// What the settings pages share with their modules.
pub(crate) struct Shared {
    pub(crate) advanced_copy: advanced_copy::Handle,
    pub(crate) always_on_top: Rc<always_on_top::Shared>,
    pub(crate) awake: Rc<awake::Shared>,
    pub(crate) color_picker: Rc<color_picker::Shared>,
    pub(crate) converter: Rc<converter::Shared>,
    pub(crate) compare_format: Rc<compare_format::Shared>,
    pub(crate) performance: Rc<performance::Shared>,
}

/// One module per tool.
pub(crate) fn create(paths: &AppPaths) -> (Vec<Box<dyn Module>>, Shared) {
    let advanced =
        AdvancedCopy::new(|settings| catalog::bindings(ModuleId::AdvancedCopy, settings));
    let shared = Shared {
        advanced_copy: advanced.handle(),
        always_on_top: Rc::default(),
        awake: Rc::default(),
        color_picker: color_picker::Shared::load(paths.colors_file()),
        converter: Rc::default(),
        compare_format: Rc::default(),
        performance: Rc::default(),
    };
    // so that the page can size and clear it when the tool never started
    shared.performance.set_history_dir(paths.history_dir());
    let pins = AlwaysOnTopModule::new(shared.always_on_top.clone(), |settings| {
        catalog::bindings(ModuleId::AlwaysOnTop, settings)
    });
    let awake = AwakeModule::new(shared.awake.clone(), |settings| {
        catalog::bindings(ModuleId::Awake, settings)
    });
    let notes = DeskNotes::new(|settings| catalog::bindings(ModuleId::DeskNotes, settings));
    let colors = ColorPickerModule::new(shared.color_picker.clone(), |settings| {
        catalog::bindings(ModuleId::ColorPicker, settings)
    });
    let converter = ConverterModule::new(shared.converter.clone(), |settings| {
        catalog::bindings(ModuleId::Converter, settings)
    });
    let compare = CompareModule::new(shared.compare_format.clone(), |settings| {
        catalog::bindings(ModuleId::CompareFormat, settings)
    });
    let monitor = PerformanceModule::new(shared.performance.clone(), |settings| {
        catalog::bindings(ModuleId::Performance, settings)
    })
    .with_overlay(performance::overlay::native_overlay());
    let capture =
        ScreenCaptureModule::new(|settings| catalog::bindings(ModuleId::ScreenCapture, settings));
    let http = HttpClientModule::new(|settings| catalog::bindings(ModuleId::HttpClient, settings));
    // in the order of `catalog::TOOLS`
    let modules: Vec<Box<dyn Module>> = vec![
        Box::new(capture),
        Box::new(colors),
        Box::new(advanced),
        Box::new(notes),
        Box::new(pins),
        Box::new(awake),
        Box::new(monitor),
        Box::new(compare),
        Box::new(converter),
        Box::new(http),
    ];
    (modules, shared)
}

#[cfg(test)]
mod tests;
