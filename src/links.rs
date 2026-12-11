#[cfg(windows)]
use windows::{
    Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
    core::{HSTRING, PCWSTR, w},
};

use crate::error::{Error, Result};

pub fn open_about_link(index: i32) -> Result<()> {
    let releases = format!(
        "https://github.com/{}/releases/latest",
        crate::RELEASE_REPOSITORY
    );
    let link = match index {
        0 => crate::AUTHOR_GITHUB,
        1 => crate::REPOSITORY,
        2 => releases.as_str(),
        3 => "https://curl.red",
        4 => "https://github.com/false00/maccanvas/blob/main/LICENSE",
        _ => return Err(Error::Configuration("Unknown About link".into())),
    };
    open(link.as_ref())
}

pub fn open_directory(path: &std::path::Path) -> Result<()> {
    if !path.is_dir() {
        return Err(Error::Configuration(
            "The requested log directory does not exist".into(),
        ));
    }
    open(path.as_os_str())
}

#[cfg(windows)]
fn open(target: &std::ffi::OsStr) -> Result<()> {
    let result = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            &HSTRING::from(target),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    let code = result.0 as isize;
    if code <= 32 {
        return Err(Error::Configuration(format!(
            "Windows could not open the link or folder (Shell error {code})"
        )));
    }
    Ok(())
}

#[cfg(unix)]
fn open(target: &std::ffi::OsStr) -> Result<()> {
    let program = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let status = std::process::Command::new(program).arg(target).status()?;
    if !status.success() {
        return Err(Error::Configuration(format!(
            "{program} could not open the link or folder ({status})"
        )));
    }
    Ok(())
}
