//! Owned Unix process group with nonblocking stdout. Spawn and Drop belong on
//! a worker. The caller supplies the executable and its environment policy.
use std::io;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, ExitStatus, Stdio};

pub(crate) struct Process {
    child: Child,
    stdout: Option<UnixStream>,
    group_signaled: bool,
    status: Option<ExitStatus>,
}

impl Process {
    pub fn spawn(mut command: Command) -> io::Result<Self> {
        let (stdout, peer) = UnixStream::pair()?;
        stdout.set_nonblocking(true)?;
        let child = command
            .stdin(Stdio::null())
            .stdout(Stdio::from(OwnedFd::from(peer)))
            .stderr(Stdio::null())
            .process_group(0)
            .spawn()?;
        Ok(Self {
            child,
            stdout: Some(stdout),
            group_signaled: false,
            status: None,
        })
    }

    pub fn id(&self) -> u32 {
        self.child.id()
    }

    pub fn stdout(&mut self) -> Option<&mut UnixStream> {
        self.stdout.as_mut()
    }

    pub fn terminated(&self) -> bool {
        self.stdout.is_none()
    }

    pub fn reaped(&self) -> bool {
        self.status.is_some()
    }

    // Keep the leader's PID reserved until signaling its group. Reaping first
    // could allow reuse of the ID by an unrelated process. Retain stdout so
    // the caller can drain already written bytes after a natural exit.
    pub fn try_reap(&mut self) -> io::Result<Option<ExitStatus>> {
        if self.reaped() {
            return Ok(self.status);
        }
        // SAFETY: waitid receives initialized, writable siginfo_t storage for
        // this owned child. WNOWAIT leaves reaping to Child::try_wait.
        let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
        // SAFETY: the pid belongs to our unreaped child and info lives through the call.
        let result = unsafe {
            libc::waitid(
                libc::P_PID,
                self.id(),
                &mut info,
                libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
            )
        };
        if result < 0 {
            return Err(io::Error::last_os_error());
        }
        if info.si_signo != 0 {
            self.signal_group();
            self.status = self.child.try_wait()?;
        }
        Ok(self.status)
    }

    pub fn terminate(&mut self) {
        self.stdout = None;
        self.signal_group();
    }

    fn signal_group(&mut self) {
        if !self.group_signaled {
            // SAFETY: process_group(0) created a group led by this child.
            // Signal only that group, exactly once, before releasing the PID.
            unsafe {
                libc::kill(-(self.id() as i32), libc::SIGKILL);
            }
            self.group_signaled = true;
        }
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        self.terminate();
        let _ = self.child.wait();
    }
}
