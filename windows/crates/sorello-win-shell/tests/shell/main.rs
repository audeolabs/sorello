//! Contract tests for the shell's pure half: every rule of the shell contract that is decided without a system call.
//! They use only the crate's public interface and run on every platform.

mod environment;
mod identity;
mod integrity;
mod launch;
mod login;
mod look;
mod playback;
mod session;
mod volume;
mod zone;
