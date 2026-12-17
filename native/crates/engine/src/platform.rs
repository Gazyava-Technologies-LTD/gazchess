//! The UCI process owns its own process group/job. Retire that entire group
//! on cancellation so helper processes cannot indefinitely hold a pipe open.
use std::{
    io,
    process::{Child, Command},
};

pub(super) use imp::{Group, prepare, resources};

#[cfg(windows)]
mod imp {
    use super::*;
    use std::{
        os::windows::{
            io::{AsRawHandle, FromRawHandle, OwnedHandle},
            process::CommandExt,
        },
        ptr,
    };
    use windows_sys::Win32::{
        Foundation::FILETIME,
        System::{
            JobObjects::{
                AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
                JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
                SetInformationJobObject,
            },
            ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS},
            Threading::{CREATE_NO_WINDOW, GetProcessTimes},
        },
    };

    pub struct Group(OwnedHandle);

    pub fn prepare(command: &mut Command) {
        command.creation_flags(CREATE_NO_WINDOW);
    }

    impl Group {
        pub fn attach(child: &Child) -> io::Result<Self> {
            // SAFETY: all handles stay alive throughout the calls, and the job
            // object is created unnamed, non-inheritable, and uniquely owned.
            unsafe {
                let handle = CreateJobObjectW(ptr::null(), ptr::null());
                if handle.is_null() {
                    return Err(io::Error::last_os_error());
                }
                let job = Self(OwnedHandle::from_raw_handle(handle));
                let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
                limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                if SetInformationJobObject(
                    job.0.as_raw_handle(),
                    JobObjectExtendedLimitInformation,
                    (&raw const limits).cast(),
                    size_of_val(&limits) as u32,
                ) == 0
                    || AssignProcessToJobObject(job.0.as_raw_handle(), child.as_raw_handle()) == 0
                {
                    return Err(io::Error::last_os_error());
                }
                Ok(job)
            }
        }
    }

    pub fn resources(child: &Child) -> (Option<u64>, Option<u64>) {
        let handle = child.as_raw_handle();
        let mut counters = PROCESS_MEMORY_COUNTERS::default();
        let bytes = size_of_val(&counters) as u32;
        let mut created = FILETIME::default();
        let mut exited = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        let ticks = |v: FILETIME| (u64::from(v.dwHighDateTime) << 32) | u64::from(v.dwLowDateTime);
        // SAFETY: the process handle is borrowed from a live Child and each
        // output points to a distinct buffer of the required Windows type.
        unsafe {
            let peak = (GetProcessMemoryInfo(handle, &mut counters, bytes) != 0)
                .then_some(counters.PeakWorkingSetSize as u64);
            let cpu = (GetProcessTimes(handle, &mut created, &mut exited, &mut kernel, &mut user)
                != 0)
                .then(|| (ticks(kernel) + ticks(user)) / 10_000);
            (peak, cpu)
        }
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use super::*;
    use std::os::unix::process::CommandExt;

    pub struct Group(i32);

    pub fn prepare(command: &mut Command) {
        command.process_group(0);
        let parent = std::process::id();
        // SAFETY: between fork and exec only the Linux prctl/getppid syscalls
        // and a raw error conversion run. Check for exit racing with prctl.
        unsafe {
            command.pre_exec(move || {
                if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) < 0 {
                    return Err(io::Error::last_os_error());
                }
                if libc::getppid() as u32 != parent {
                    return Err(io::Error::from_raw_os_error(libc::ESRCH));
                }
                Ok(())
            });
        }
    }

    impl Group {
        pub fn attach(child: &Child) -> io::Result<Self> {
            Ok(Self(child.id().try_into().map_err(io::Error::other)?))
        }
    }

    impl Drop for Group {
        fn drop(&mut self) {
            // SAFETY: this PID is still reserved by the unreaped child. Its
            // dedicated process group was established before exec.
            unsafe {
                libc::kill(-self.0, libc::SIGKILL);
            }
        }
    }

    pub fn resources(child: &Child) -> (Option<u64>, Option<u64>) {
        let read = |file| std::fs::read_to_string(format!("/proc/{}/{file}", child.id())).ok();
        let peak = read("status").and_then(|status| {
            let kb = status
                .lines()
                .find_map(|s| s.strip_prefix("VmHWM:"))?
                .split_ascii_whitespace()
                .next()?
                .parse::<u64>()
                .ok()?;
            kb.checked_mul(1024)
        });
        let cpu = read("stat").and_then(|stat| {
            // comm (field 2) can contain spaces and closing parentheses.
            let mut fields = stat.rsplit_once(')')?.1.split_ascii_whitespace().skip(11);
            let user = fields.next()?.parse::<u64>().ok()?;
            let system = fields.next()?.parse::<u64>().ok()?;
            // SAFETY: _SC_CLK_TCK is a valid, argument-free sysconf query.
            let hz = u64::try_from(unsafe { libc::sysconf(libc::_SC_CLK_TCK) }).ok()?;
            user.checked_add(system)?.checked_mul(1000)?.checked_div(hz)
        });
        (peak, cpu)
    }
}
