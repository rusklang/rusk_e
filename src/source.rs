use std::{fmt::Display, path::Path};

#[derive(Clone, Copy)]
pub(crate) struct Position {
    pub(crate) line: u32,
    pub(crate) column: u32,
}

impl Position {
    pub(crate) fn diagnostic(self, path: &Path, message: impl Display) -> String {
        format!(
            "{}:{}:{}: {message}",
            path.display(),
            self.line,
            self.column
        )
    }
}
