use std::{
    fmt::Display,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Eq, PartialEq, Hash)]
pub(crate) struct SourceId(usize);

#[derive(Default)]
pub(crate) struct SourceFiles {
    files: Vec<(PathBuf, Option<String>)>,
}

impl SourceFiles {
    pub(crate) fn add(&mut self, path: PathBuf, text: Option<String>) -> SourceId {
        let id = SourceId(self.files.len());
        self.files.push((path, text));
        id
    }

    pub(crate) fn is_library(&self, id: SourceId) -> bool {
        self.files[id.0].1.is_none()
    }

    pub(crate) fn inputs(&self) -> impl Iterator<Item = (&Path, &str)> {
        self.files
            .iter()
            .filter_map(|(p, s)| Some((p.as_path(), s.as_deref()?)))
    }

    pub(crate) fn path(&self, id: SourceId) -> &Path {
        &self.files[id.0].0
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
