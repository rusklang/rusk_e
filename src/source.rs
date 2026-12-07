use std::{
    fmt::Display,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Eq, PartialEq, Hash)]
pub(crate) struct SourceId(usize);

#[derive(Default)]
pub(crate) struct SourceFiles {
    paths: Vec<(PathBuf, bool)>,
}

impl SourceFiles {
    pub(crate) fn add(&mut self, path: PathBuf) -> SourceId {
        let id = SourceId(self.paths.len());
        self.paths.push((path, false));
        id
    }

    pub(crate) fn add_library(&mut self, path: PathBuf) -> SourceId {
        let id = self.add(path);
        self.paths[id.0].1 = true;
        id
    }

    pub(crate) fn is_library(&self, id: SourceId) -> bool {
        self.paths[id.0].1
    }

    pub(crate) fn path(&self, id: SourceId) -> &Path {
        &self.paths[id.0].0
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
