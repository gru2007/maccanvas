use std::{
    fs::{self, File, OpenOptions, Permissions},
    io::{Read, Seek, SeekFrom},
    os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
    path::Path,
};

use serde_json::{Value, json};

use crate::error::{Error, Result};

pub type Owner = libc::uid_t;

pub fn current_owner() -> Result<Owner> {
    Ok(unsafe { libc::geteuid() })
}

pub fn thread_id() -> u64 {
    #[cfg(target_os = "linux")]
    {
        unsafe { libc::gettid() as u64 }
    }
    #[cfg(target_os = "macos")]
    {
        let mut id = 0;
        unsafe { libc::pthread_threadid_np(libc::pthread_self(), &mut id) };
        id
    }
}

pub fn reject_reparse(path: &Path) -> Result<()> {
    let metadata = fs::symlink_metadata(path)?;
    if metadata.is_file() || metadata.is_dir() {
        return Ok(());
    }
    Err(Error::Audit(format!(
        "Invalid audit path: {}",
        path.display()
    )))
}

fn private(file: &File, owner: &Owner, directory: bool) -> Result<()> {
    let metadata = file.metadata()?;
    if metadata.uid() != *owner
        || if directory {
            !metadata.is_dir()
        } else {
            !metadata.is_file() || metadata.nlink() != 1
        }
    {
        return Err(Error::Audit(
            "Audit files must be owned by this user and have a single link".into(),
        ));
    }
    let mode = if directory { 0o700 } else { 0o600 };
    if metadata.mode() & 0o777 != mode {
        file.set_permissions(Permissions::from_mode(mode))?;
    }
    Ok(())
}

fn open_options() -> OpenOptions {
    let mut options = OpenOptions::new();
    options
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .mode(0o600);
    options
}

pub fn protect(path: &Path, owner: &Owner, directory: bool) -> Result<()> {
    let file = open_options().read(true).open(path)?;
    private(&file, owner, directory)
}

pub fn open_log(path: &Path, owner: &Owner) -> Result<File> {
    let file = open_options().create(true).append(true).open(path)?;
    private(&file, owner, false)?;
    Ok(file)
}

pub struct LockFile(File);

impl LockFile {
    pub fn open(directory: &Path, owner: &Owner) -> Result<Self> {
        let file = open_options()
            .read(true)
            .write(true)
            .create(true)
            .open(directory.join(".audit.lock"))?;
        private(&file, owner, false)?;
        Ok(Self(file))
    }

    pub fn acquire(&self) -> Result<LockGuard<'_>> {
        self.0.lock()?;
        Ok(LockGuard(&self.0))
    }
}

pub struct LockGuard<'a>(&'a File);

impl Drop for LockGuard<'_> {
    fn drop(&mut self) {
        if let Err(error) = self.0.unlock() {
            eprintln!("MacCanvas audit lock cleanup: {error}");
        }
    }
}

pub fn incomplete_tail(path: &Path) -> Result<bool> {
    let mut file = open_options().read(true).open(path)?;
    private(&file, &current_owner()?, false)?;
    if file.metadata()?.len() == 0 {
        return Ok(false);
    }
    file.seek(SeekFrom::End(-1))?;
    let mut last = [0];
    file.read_exact(&mut last)?;
    Ok(last != [b'\n'])
}

pub fn resource(instance: &str) -> Value {
    let mut resource = json!({
        "service.name": "MacCanvas", "service.version": crate::VERSION, "service.instance.id": instance,
        "process.pid": std::process::id(), "process.parent_pid": unsafe { libc::getppid() },
        "process.runtime.name": "Rust", "process.runtime.version": crate::RUSTC,
        "user.id": unsafe { libc::geteuid() }.to_string(),
        "os.type": std::env::consts::OS, "host.arch": std::env::consts::ARCH,
        "build.time": crate::BUILD_UTC, "build.time.source": crate::BUILD_CLOCK, "build.target": crate::TARGET,
        "vcs.ref.head.revision": crate::REVISION,
    });
    match std::env::current_exe() {
        Ok(path) => {
            resource["process.executable.path"] = json!(path.to_string_lossy());
            match super::hash_file(&path) {
                Ok(hash) => resource["process.executable.hash.sha256"] = json!(hash),
                Err(error) => resource["process.executable.hash.error"] = json!(error.to_string()),
            }
        }
        Err(error) => resource["process.executable.error"] = json!(error.to_string()),
    }
    resource
}
