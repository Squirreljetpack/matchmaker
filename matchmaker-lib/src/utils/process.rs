//! Process-tree spawning and termination helpers.
//!
//! Spawns a child process in an isolated process group (Unix) or Win32 Job
//! Object (Windows) so [`ChildGroup::kill`] terminates the child together with
//! all of its descendants rather than leaving grandchildren orphaned.

use std::io;
use std::process::{Child, ChildStdout, Command, ExitStatus};

/// A spawned child process together with the OS handle needed to terminate its
/// entire process tree.
#[derive(Debug)]
pub(crate) struct ChildGroup {
    child: Child,
    #[cfg(windows)]
    job: Option<JobHandle>,
}

impl ChildGroup {
    /// Spawn `cmd` in its own process group (Unix) or Win32 Job Object (Windows).
    pub(crate) fn spawn(cmd: &mut Command) -> io::Result<Self> {
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt as _;
            cmd.process_group(0);
        }

        let child = cmd.spawn()?;

        #[cfg(windows)]
        let job = create_and_assign_job(&child);

        Ok(Self {
            child,
            #[cfg(windows)]
            job,
        })
    }

    /// Take the child's piped stdout handle, if present.
    pub(crate) fn take_stdout(&mut self) -> Option<ChildStdout> {
        self.child.stdout.take()
    }

    /// Non-blocking check for whether the direct child has exited.
    pub(crate) fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        self.child.try_wait()
    }

    /// Forcefully terminate the child and all of its descendants.
    pub(crate) fn kill(&mut self) {
        #[cfg(unix)]
        {
            use nix::sys::signal::{Signal, kill};
            use nix::unistd::Pid;

            let pid = self.child.id();
            let pgid = Pid::from_raw(-(pid as i32));
            let _ = kill(pgid, Signal::SIGKILL);
        }

        #[cfg(windows)]
        if let Some(job) = self.job.take() {
            unsafe {
                windows_sys::Win32::System::JobObjects::TerminateJobObject(job.0, 1);
            }
            drop(job);
        }

        let _ = self.child.kill();
    }

    /// Unwrap the underlying [`Child`], dropping any associated job handle.
    pub(crate) fn into_child(self) -> Child {
        self.child
    }
}

#[cfg(windows)]
#[derive(Debug)]
struct JobHandle(windows_sys::Win32::Foundation::HANDLE);

// SAFETY: Win32 job object handles are thread-safe kernel handles and may be
// sent across threads and closed from any thread.
#[cfg(windows)]
unsafe impl Send for JobHandle {}
#[cfg(windows)]
unsafe impl Sync for JobHandle {}

#[cfg(windows)]
impl Drop for JobHandle {
    fn drop(&mut self) {
        unsafe {
            windows_sys::Win32::Foundation::CloseHandle(self.0);
        }
    }
}

#[cfg(windows)]
fn create_and_assign_job(child: &Child) -> Option<JobHandle> {
    use std::mem::size_of;
    use std::os::windows::io::AsRawHandle;
    use std::ptr::null;
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
        SetInformationJobObject,
    };

    // SAFETY: Standard Win32 Job Object lifecycle with valid pointers and sizes.
    unsafe {
        let raw = CreateJobObjectW(null(), null());
        if raw.is_null() {
            return None;
        }
        let job = JobHandle(raw);

        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;

        if SetInformationJobObject(
            job.0,
            JobObjectExtendedLimitInformation,
            (&raw const info).cast(),
            size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        ) == 0
        {
            return None;
        }

        if AssignProcessToJobObject(job.0, child.as_raw_handle()) == 0 {
            return None;
        }

        Some(job)
    }
}
