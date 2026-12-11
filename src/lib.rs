pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const BUILD_UTC: &str = env!("MACCANVAS_BUILD_UTC");
pub const BUILD_CLOCK: &str = env!("MACCANVAS_BUILD_CLOCK");
pub const REVISION: &str = env!("MACCANVAS_REVISION");
pub const TARGET: &str = env!("MACCANVAS_TARGET");
pub const RUSTC: &str = env!("MACCANVAS_RUSTC");
pub const AUTHOR: &str = "@false00";
pub const AUTHOR_GITHUB: &str = "https://github.com/false00";
pub const REPOSITORY: &str = "https://github.com/false00/maccanvas";
/// The GitHub repository ("owner/name") this build updates from and downloads
/// its audio component from. Release builds of a fork set
/// `MACCANVAS_RELEASE_REPOSITORY` so the in-app updater stays on that fork.
pub const RELEASE_REPOSITORY: &str = match option_env!("MACCANVAS_RELEASE_REPOSITORY") {
    Some(repository) => repository,
    None => "false00/maccanvas",
};

pub mod apple_hps;
pub mod audio;
pub mod audit;
pub mod auth;
pub mod clipboard;
pub mod credentials;
pub mod drag_out;
pub mod error;
pub mod files;
pub mod framebuffer;
pub mod geometry;
pub mod input;
pub mod links;
pub mod profiles;
pub mod protocol;
pub mod render;
pub mod session;
pub mod streaming;
pub mod telemetry;
#[cfg_attr(unix, path = "theme_unix.rs")]
pub mod theme;
#[cfg(windows)]
pub mod updates;
