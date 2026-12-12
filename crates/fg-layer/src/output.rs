//! The per-process log directory and the files written into it through the logger thread.

use fg_core::paths::{create_private_directory, log_base};

/// Where recording and log code writes its lines; a fake stands in for it in tests.
pub(crate) trait Sink {
    fn directory(&mut self) -> Option<String>;
    fn append(&mut self, file: &str, text: &str);
}

/// The output directory is created on first use, and old sessions are pruned then.
#[derive(Default)]
pub(crate) struct Output {
    directory: Option<String>,
}

impl Output {
    pub(crate) fn append_built(&mut self, file: &str, build: impl FnOnce() -> String + Send + 'static) {
        let Some(directory) = self.directory() else { return };
        crate::logger::append_built(format!("{directory}/{file}"), build);
    }

    pub(crate) fn append_bytes_built(&mut self, file: &str, build: impl FnOnce() -> Vec<u8> + Send + 'static) {
        let Some(directory) = self.directory() else { return };
        crate::logger::append_bytes_built(format!("{directory}/{file}"), build);
    }
}

impl Sink for Output {
    fn directory(&mut self) -> Option<String> {
        if let Some(directory) = &self.directory {
            return Some(directory.clone());
        }
        let directory = format!("{}/{}", log_base()?, std::process::id());
        create_private_directory(&directory);
        let log_file = format!("{directory}/layer.log");
        crate::retention::start(log_base()?, directory.clone(), move |line| {
            crate::logger::append(log_file, &line);
        });
        self.directory = Some(directory.clone());
        Some(directory)
    }

    fn append(&mut self, file: &str, text: &str) {
        let Some(directory) = self.directory() else { return };
        crate::logger::append(format!("{directory}/{file}"), text);
    }
}
