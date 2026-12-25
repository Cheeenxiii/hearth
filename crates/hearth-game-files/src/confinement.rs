//! What keeps `hearth-disc` within bounds, on each system it runs on.

pub(crate) use system::{confine, standard_input};

#[cfg(unix)]
mod system {
    use std::fs::File;
    use std::io;
    use std::os::fd::AsFd as _;

    use rustix::process::{DumpableBehavior, Resource, Rlimit, set_dumpable_behavior, setrlimit};

    /// Bounds what a file can make the process take, in bytes of memory and seconds of
    /// processor time. Its end is expected, so no core is dumped.
    pub(crate) fn confine(memory: u64, work: u64) -> io::Result<()> {
        for (resource, limit) in [(Resource::As, memory), (Resource::Cpu, work)] {
            let limit = Rlimit {
                current: Some(limit),
                maximum: Some(limit),
            };
            setrlimit(resource, limit)?;
        }
        set_dumpable_behavior(DumpableBehavior::NotDumpable)?;
        Ok(())
    }

    pub(crate) fn standard_input() -> io::Result<File> {
        Ok(io::stdin().as_fd().try_clone_to_owned()?.into())
    }
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod system {
    use std::fs::File;
    use std::io;
    use std::os::windows::io::{AsHandle as _, AsRawHandle as _, FromRawHandle as _, OwnedHandle};
    use std::ptr;

    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_PROCESS_MEMORY,
        JOB_OBJECT_LIMIT_PROCESS_TIME, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JobObjectExtendedLimitInformation, SetInformationJobObject,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    /// The unit of the times of Windows, 100 nanoseconds, in a second.
    const TICKS: i64 = 10_000_000;

    /// Bounds what a file can make the process take, in bytes of memory and seconds of
    /// processor time.
    pub(crate) fn confine(memory: u64, work: u64) -> io::Result<()> {
        // SAFETY: both arguments may be null, for a job without a name or special rights.
        let job = unsafe { CreateJobObjectW(ptr::null(), ptr::null()) };
        if job.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: the handle was just made, and nothing else owns it.
        let job = unsafe { OwnedHandle::from_raw_handle(job) };
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags =
            JOB_OBJECT_LIMIT_PROCESS_MEMORY | JOB_OBJECT_LIMIT_PROCESS_TIME;
        limits.BasicLimitInformation.PerProcessUserTimeLimit =
            i64::try_from(work).map_or(i64::MAX, |work| work.saturating_mul(TICKS));
        limits.ProcessMemoryLimit = usize::try_from(memory).unwrap_or(usize::MAX);
        // SAFETY: the handle is that of a job, and the pointer and the size are those of the
        // structure that this class of information takes.
        let set = unsafe {
            SetInformationJobObject(
                job.as_raw_handle(),
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                size_of_val(&limits) as u32,
            )
        };
        // SAFETY: the first handle is that of a job, and the second always stands for this
        // process. The job lasts as long as its process, whatever becomes of the handle.
        if set == 0
            || unsafe { AssignProcessToJobObject(job.as_raw_handle(), GetCurrentProcess()) } == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    pub(crate) fn standard_input() -> io::Result<File> {
        Ok(io::stdin().as_handle().try_clone_to_owned()?.into())
    }
}
