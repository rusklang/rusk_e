use std::{
    env,
    ffi::OsString,
    path::PathBuf,
    process::{Command, ExitCode},
};

const VERSION: &str = "rusk 0.1.1";
const EXECUTABLE: &str = if cfg!(windows) {
    "rusk-0.1.exe"
} else {
    "rusk-0.1"
};

pub(super) fn run(arguments: impl Iterator<Item = OsString>) -> Result<ExitCode, String> {
    let executable = executable()?;
    let query = Command::new(&executable)
        .arg("--version")
        .output()
        .map_err(|error| {
            format!(
                "could not start Rusk 0.1.1 at {}: {error}; set RUSK_LEGACY",
                executable.display()
            )
        })?;
    let version = String::from_utf8_lossy(&query.stdout);
    if !query.status.success() || version.trim_end() != VERSION {
        return Err(format!(
            "expected {VERSION} at {}, got {:?} ({})",
            executable.display(),
            version.trim_end(),
            query.status,
        ));
    }
    let status = Command::new(&executable)
        .args(arguments)
        .status()
        .map_err(|error| format!("could not run {}: {error}", executable.display()))?;
    #[cfg(unix)]
    let code = {
        use std::os::unix::process::ExitStatusExt;
        status
            .code()
            .or_else(|| status.signal().map(|signal| 128 + signal))
    };
    #[cfg(not(unix))]
    let code = status.code();
    Ok(ExitCode::from(code.unwrap_or(1) as u8))
}

fn executable() -> Result<PathBuf, String> {
    if let Some(path) = env::var_os("RUSK_LEGACY").filter(|path| !path.is_empty()) {
        return Ok(PathBuf::from(path));
    }
    env::current_exe()
        .map(|path| path.with_file_name(EXECUTABLE))
        .map_err(|error| {
            format!("could not find the Rusk 0.1.1 compiler: {error}; set RUSK_LEGACY")
        })
}
