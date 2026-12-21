use std::io;
pub fn resources() -> io::Result<()> {
    // Bound allocation, CPU time and core dumps independently of format parsing.
    for (kind, limit) in [
        #[cfg(target_os = "linux")]
        (libc::RLIMIT_AS, 1024 * 1024 * 1024u64),
        (libc::RLIMIT_CPU, 60u64),
        (libc::RLIMIT_CORE, 0),
        (libc::RLIMIT_FSIZE, 0),
    ] {
        let limits = libc::rlimit {
            rlim_cur: limit as _,
            rlim_max: limit as _,
        };
        // SAFETY: setrlimit reads this initialized structure for the current process.
        if unsafe { libc::setrlimit(kind, &limits) } != 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}
#[cfg(target_os = "linux")]
pub fn enter() -> io::Result<()> {
    use seccompiler::{BpfProgram, SeccompAction, SeccompFilter};
    // Empty rule vectors accept the named syscall unconditionally. All other
    // calls, including opens, networking, exec and spawning children, return EPERM.
    let mut allowed = vec![
        libc::SYS_read,
        libc::SYS_write,
        libc::SYS_close,
        libc::SYS_fstat,
        libc::SYS_lseek,
        libc::SYS_brk,
        libc::SYS_mmap,
        libc::SYS_munmap,
        libc::SYS_mremap,
        libc::SYS_madvise,
        libc::SYS_mprotect,
        libc::SYS_rt_sigaction,
        libc::SYS_rt_sigprocmask,
        libc::SYS_rt_sigreturn,
        libc::SYS_sigaltstack,
        libc::SYS_getpid,
        libc::SYS_gettid,
        libc::SYS_clock_gettime,
        libc::SYS_gettimeofday,
        libc::SYS_futex,
        libc::SYS_sched_yield,
        libc::SYS_getrandom,
        libc::SYS_sched_getaffinity,
        libc::SYS_exit,
        libc::SYS_exit_group,
    ];
    #[cfg(target_arch = "x86_64")]
    allowed.push(libc::SYS_arch_prctl);
    let filter = SeccompFilter::new(
        allowed.into_iter().map(|id| (id, vec![])).collect(),
        SeccompAction::Errno(libc::EPERM as u32),
        SeccompAction::Allow,
        std::env::consts::ARCH
            .try_into()
            .map_err(io::Error::other)?,
    )
    .map_err(io::Error::other)?;
    let bpf: BpfProgram = filter.try_into().map_err(io::Error::other)?;
    seccompiler::apply_filter_all_threads(&bpf).map_err(io::Error::other)
}
#[cfg(target_os = "macos")]
pub fn enter() -> io::Result<()> {
    use std::ffi::{CStr, c_char};
    amplefile_core::watch_helper_memory(1024 << 20)?;
    #[link(name = "sandbox")]
    unsafe extern "C" {
        fn sandbox_init(profile: *const c_char, flags: u64, error: *mut *mut c_char) -> i32;
        fn sandbox_free_error(error: *mut c_char);
    }
    let mut error = std::ptr::null_mut();
    let profile =
        c"(version 1)(deny default)(allow process-info* (target self))(allow sysctl-read)";
    // SAFETY: the profile is static and the one returned diagnostic is released with the matching API.
    if unsafe { sandbox_init(profile.as_ptr(), 0, &mut error) } != 0 {
        let text = if error.is_null() {
            "Cannot enter the document reader sandbox.".into()
        } else {
            // SAFETY: sandbox_init returned a non-null, NUL-terminated diagnostic.
            let s = unsafe { CStr::from_ptr(error) }
                .to_string_lossy()
                .into_owned();
            // SAFETY: this is the diagnostic allocated by sandbox_init.
            unsafe { sandbox_free_error(error) };
            s
        };
        return Err(io::Error::other(text));
    }
    Ok(())
}
