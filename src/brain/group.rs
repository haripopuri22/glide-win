//! A Windows Job Object that ends every process in it when its last handle
//! closes. The handle belongs to glide, so the brain, and anything the brain
//! starts, ends with glide however glide ends: a normal exit, Ctrl+C, a
//! closed window or a crash.

use std::io;
use std::os::windows::io::AsRawHandle;
use std::process::Child;

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, IsProcessInJob, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject,
};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::core::PCWSTR;

pub struct ProcessGroup {
    job: HANDLE,
}

// The job handle is a kernel handle, usable from any thread.
unsafe impl Send for ProcessGroup {}

impl ProcessGroup {
    pub fn new() -> io::Result<Self> {
        // SAFETY: no security attributes and no name: a new anonymous job.
        let job = unsafe { CreateJobObjectW(None, PCWSTR::null()) }.map_err(io::Error::other)?;
        let group = Self { job };
        group.end_all_on_close()?;
        Ok(group)
    }

    /// Put `child` in the group. Processes it starts from then on join too.
    /// It is added right after it starts, long before a Python interpreter
    /// has loaded far enough to start processes of its own.
    pub fn add(&self, child: &Child) -> io::Result<()> {
        let process = HANDLE(child.as_raw_handle());
        // SAFETY: both handles are open for the duration of the call.
        unsafe { AssignProcessToJobObject(self.job, process) }.map_err(io::Error::other)
    }

    /// True when the process with this id is in the group. A process that
    /// has ended, or cannot be opened, is not.
    pub fn contains(&self, process_id: u32) -> bool {
        // SAFETY: a query-only handle, closed below.
        let Ok(process) =
            (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process_id) })
        else {
            return false;
        };
        let mut in_group = false.into();
        // SAFETY: both handles are open; `in_group` is written by the call.
        let asked = unsafe { IsProcessInJob(process, Some(self.job), &mut in_group) };
        // SAFETY: the handle was opened above and is closed once.
        let _ = unsafe { CloseHandle(process) };
        asked.is_ok() && in_group.as_bool()
    }

    fn end_all_on_close(&self) -> io::Result<()> {
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // SAFETY: `limits` is the structure this information class reads, with its size.
        unsafe {
            SetInformationJobObject(
                self.job,
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                size_of_val(&limits) as u32,
            )
        }
        .map_err(io::Error::other)
    }
}

impl Drop for ProcessGroup {
    fn drop(&mut self) {
        // SAFETY: the handle is ours and closed once. Closing it ends every
        // process still in the group.
        let _ = unsafe { CloseHandle(self.job) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::{Command, Stdio};
    use std::thread;
    use std::time::{Duration, Instant};
    use windows::Win32::System::JobObjects::{
        JOBOBJECT_BASIC_ACCOUNTING_INFORMATION, JobObjectBasicAccountingInformation,
        QueryInformationJobObject,
    };

    /// How many processes in the group are still running.
    fn running(group: &ProcessGroup) -> u32 {
        let mut info = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
        // SAFETY: `info` is the structure this information class fills, with its size.
        unsafe {
            QueryInformationJobObject(
                Some(group.job),
                JobObjectBasicAccountingInformation,
                (&raw mut info).cast(),
                size_of_val(&info) as u32,
                None,
            )
        }
        .unwrap();
        info.ActiveProcesses
    }

    fn wait_for(mut condition: impl FnMut() -> bool) -> bool {
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if condition() {
                return true;
            }
            thread::sleep(Duration::from_millis(20));
        }
        false
    }

    #[test]
    fn processes_started_by_a_member_join_and_all_end_on_close() {
        let group = ProcessGroup::new().unwrap();
        let mut shell = Command::new("cmd.exe")
            .args(["/D", "/C", "ping -n 30 127.0.0.1"])
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        group.add(&shell).unwrap();
        assert!(
            wait_for(|| running(&group) == 2),
            "the shell and the ping it started"
        );
        drop(group);
        assert!(wait_for(|| shell.try_wait().unwrap().is_some()));
    }

    #[test]
    fn only_members_are_in_the_group() {
        let group = ProcessGroup::new().unwrap();
        let mut member = Command::new("ping.exe")
            .args(["-n", "30", "127.0.0.1"])
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        group.add(&member).unwrap();
        assert!(group.contains(member.id()));
        assert!(!group.contains(std::process::id()));
        member.kill().unwrap();
        member.wait().unwrap();
    }
}
