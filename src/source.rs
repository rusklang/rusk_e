use std::{
    fmt::Display,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Eq, PartialEq, Hash)]
pub(crate) struct SourceId(usize);

#[derive(Default)]
pub(crate) struct SourceFiles {
    paths: Vec<PathBuf>,
}

impl SourceFiles {
    pub(crate) fn add(&mut self, path: PathBuf) -> SourceId {
        let id = SourceId(self.paths.len());
        self.paths.push(path);
        id
    }

    pub(crate) fn path(&self, id: SourceId) -> &Path {
        &self.paths[id.0]
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct Position {
    pub(crate) file: SourceId,
    pub(crate) line: u32,
    pub(crate) column: u32,
}

impl Position {
    pub(crate) fn diagnostic(self, sources: &SourceFiles, message: impl Display) -> String {
        format!(
            "{}:{}:{}: {message}",
            sources.path(self.file).display(),
            self.line,
            self.column
        )
    }
}
