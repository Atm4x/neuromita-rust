use std::{path::PathBuf, sync::Arc};

use neuromita::launcher::{LocationOpener, SystemLocationOpener};

use super::state::State;

#[derive(Default)]
pub(super) struct TranslationsFolder {
    pub directory: Option<PathBuf>,
    pub error: Option<String>,
    pub startup_error: Option<String>,
    pending: bool,
    opener: Option<Arc<dyn LocationOpener>>,
}

impl TranslationsFolder {
    pub fn can_open(&self) -> bool {
        self.directory.is_some() && !self.pending
    }

    fn result(&mut self, result: Result<(), String>) {
        self.pending = false;
        self.error = result.err();
    }

    #[cfg(test)]
    pub(crate) fn set_test_opener(&mut self, opener: Arc<dyn LocationOpener>) {
        self.opener = Some(opener);
    }
}

impl State {
    pub(super) fn open_translations_folder(&mut self) {
        if !self.translations.can_open() {
            return;
        }
        let directory = self.translations.directory.clone().expect("checked above");
        let opener = self.translations.opener.clone();
        let process = move || {
            std::fs::create_dir_all(&directory)
                .map_err(|error| format!("{}: {error}", directory.display()))?;
            opener
                .as_deref()
                .unwrap_or(&SystemLocationOpener)
                .open(&directory)
                .map_err(|error| error.to_string())
        };
        self.translations.error = None;
        if let Some(handle) = self.resource_handle() {
            self.translations.pending = true;
            if let Err(error) = std::thread::Builder::new()
                .name("translations-folder".into())
                .spawn(move || {
                    let result = process();
                    handle.update(move |state, _| state.translations.result(result));
                })
            {
                self.translations.result(Err(error.to_string()));
            }
        } else {
            // In-memory Rune fixtures have no host. Only explicit test openers are invoked there.
            #[cfg(test)]
            if self.translations.opener.is_some() {
                self.translations.result(process());
            }
        }
    }
}
