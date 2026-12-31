//! cURL commands: reading a pasted one and writing one from a request.
//!
//! Both are pure: nothing is run, no file is read and no environment variable is expanded.

pub mod parse;
pub mod write;

/// The shell a command is written for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shell {
    /// bash, also Git Bash and WSL.
    Bash,
    /// The Command Prompt (`cmd.exe`); not PowerShell and not a batch file.
    Cmd,
    /// Windows PowerShell 5.1 and PowerShell 7.
    PowerShell,
}
