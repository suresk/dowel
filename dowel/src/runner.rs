//! Running the executables dowel writes. They are x86-64 Linux programs, so
//! they run natively only on x86-64 Linux. Elsewhere, such as on macOS, they
//! run in a linux/amd64 Docker container when `DOWEL_RUN=docker` is set.

use std::io;
use std::path::Path;
use std::process::Command;

// @listing docker-image
/// The image the Docker runner uses: Debian 12, pinned by digest so that
/// every run uses the same one. A static executable needs nothing from it
/// but a kernel interface, which Docker provides.
pub const DOCKER_IMAGE: &str = concat!(
    "debian:bookworm@sha256:",
    "1d04200c2ece1d4d75a2a6f8e11ebce7d86a2ae28b34bb2c9cbb3ee9f4953e75"
);
// @end

/// The image `fixtures/build.sh` builds, with GNU ld, and musl and glibc
/// to run dynamically linked executables with (Chapter 23).
pub const TOOLS_IMAGE: &str = "dowel-tools:1";

// @listing runner
/// A way to run an x86-64 Linux executable on this machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Runner {
    /// This machine is x86-64 Linux: run the program directly.
    Native,
    /// Run it in a linux/amd64 container (emulated on an ARM machine).
    Docker,
}

/// What a program did: its exit status and what it wrote to stdout.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    /// The exit status, or 128 plus the signal number if a signal killed it,
    /// as a shell reports it (139 is SIGSEGV).
    pub status: i32,
    pub stdout: Vec<u8>,
}
// @end

impl Runner {
    // @listing find
    /// The runner `DOWEL_RUN` asks for (`native`, `docker` or `off`), or
    /// without it, `Native` on x86-64 Linux and none anywhere else.
    pub fn find() -> Option<Runner> {
        match std::env::var("DOWEL_RUN").as_deref() {
            Ok("native") => Some(Runner::Native),
            Ok("docker") => Some(Runner::Docker),
            Ok(_) => None,
            Err(_) => {
                let here = cfg!(all(target_os = "linux", target_arch = "x86_64"));
                here.then_some(Runner::Native)
            }
        }
    }
    // @end

    // @listing run
    /// Runs the executable at `exe` with no arguments.
    pub fn run(&self, exe: &Path) -> io::Result<Run> {
        // @hide
        self.run_in(exe, DOCKER_IMAGE)
    }

    /// Runs `exe` as `run` does, in Docker image `image`: one with the
    /// shared libraries a dynamically linked `exe` needs (Chapter 23).
    pub fn run_in(&self, exe: &Path, image: &str) -> io::Result<Run> {
        // @show
        let output = match self {
            Runner::Native => Command::new(exe).output()?,
            Runner::Docker => {
                let dir =
                    exe.parent().expect("a file in a directory").canonicalize()?;
                let name = exe.file_name().expect("a file name").to_string_lossy();
                Command::new("docker")
                    .args(["run", "--rm", "--platform", "linux/amd64"])
                    .args(["--network", "none", "-v"])
                    .arg(format!("{}:/dowel:ro", dir.display()))
                    .arg(image)
                    // Under emulation, a jump to a bad address can spin
                    // rather than fault; ten seconds bounds every run.
                    .args(["timeout", "-s", "KILL", "10", &format!("/dowel/{name}")])
                    .output()?
            }
        };
        Ok(Run { status: status_of(&output.status), stdout: output.stdout })
    }
    // @end
}

// @listing status
#[cfg(unix)]
fn status_of(status: &std::process::ExitStatus) -> i32 {
    use std::os::unix::process::ExitStatusExt;
    status.code().unwrap_or_else(|| 128 + status.signal().unwrap_or(0))
}

#[cfg(not(unix))]
fn status_of(status: &std::process::ExitStatus) -> i32 {
    status.code().unwrap_or(-1)
}
// @end

// @listing write-executable
/// Writes `bytes` to `path` and makes the file executable.
pub fn write_executable(path: &Path, bytes: &[u8]) -> io::Result<()> {
    std::fs::write(path, bytes)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))?;
    }
    Ok(())
}
// @end
