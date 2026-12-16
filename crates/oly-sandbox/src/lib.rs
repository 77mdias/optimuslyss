//! Process spawning: Landlock, Job Object, clean environment

#[cfg(target_os = "linux")]
pub mod landlock;
