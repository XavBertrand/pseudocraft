//! An additional Linux exec seal; does not replace the outer process sandbox.
use crate::Failure;

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn instruction(code: u16, jt: u8, jf: u8, k: u32) -> libc::sock_filter {
    libc::sock_filter { code, jt, jf, k }
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
pub(crate) fn install() -> Result<(), Failure> {
    // classic BPF opcodes from linux/filter.h; seccomp_data nr/arch offsets
    // are 0 and 4 (linux/seccomp.h). Reject non-native ABIs rather than
    // assuming they reuse x86_64 Linux's exec syscall numbers.
    const LD_W_ABS: u16 = 0x20;
    const JMP_JEQ_K: u16 = 0x15;
    const JMP_JSET_K: u16 = 0x45;
    const RET_K: u16 = 0x06;
    const AUDIT_ARCH_X86_64: u32 = 0xc000003e;
    const X32_SYSCALL_BIT: u32 = 0x40000000;
    let mut filter = [
        instruction(LD_W_ABS, 0, 0, 4),
        instruction(JMP_JEQ_K, 1, 0, AUDIT_ARCH_X86_64),
        instruction(RET_K, 0, 0, libc::SECCOMP_RET_KILL_PROCESS),
        instruction(LD_W_ABS, 0, 0, 0),
        instruction(JMP_JSET_K, 0, 1, X32_SYSCALL_BIT),
        instruction(RET_K, 0, 0, libc::SECCOMP_RET_KILL_PROCESS),
        instruction(JMP_JEQ_K, 1, 0, libc::SYS_execve as u32),
        instruction(JMP_JEQ_K, 0, 1, libc::SYS_execveat as u32),
        instruction(RET_K, 0, 0, libc::SECCOMP_RET_ERRNO | libc::EPERM as u32),
        instruction(RET_K, 0, 0, libc::SECCOMP_RET_ALLOW),
    ];
    let program = libc::sock_fprog {
        len: filter.len() as u16,
        filter: filter.as_mut_ptr(),
    };
    // SAFETY: Linux fixed-width prctl arguments; the kernel copies the filter
    // during seccomp(). TSYNC refuses to proceed unless all threads are sealed.
    unsafe {
        if libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1_u64, 0_u64, 0_u64, 0_u64) != 0
            || libc::syscall(
                libc::SYS_seccomp,
                libc::SECCOMP_SET_MODE_FILTER,
                libc::SECCOMP_FILTER_FLAG_TSYNC,
                &program,
            ) != 0
        {
            return Err(Failure::Seal);
        }
    }
    Ok(())
}

#[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
pub(crate) fn install() -> Result<(), Failure> {
    Err(Failure::Platform)
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
pub(crate) fn test_denials() -> Result<(), Failure> {
    // No executable even without the filter: an empty path and no AT_EMPTY_PATH.
    // Without exec denial these calls do not return EPERM.
    let argv: [*const libc::c_char; 1] = [core::ptr::null()];
    let path = c"";
    let args = argv.as_ptr();
    let code = || std::io::Error::last_os_error().raw_os_error();
    // SAFETY: all pointers valid for syscall duration, vectors null-terminated.
    unsafe {
        if libc::syscall(libc::SYS_execve, path.as_ptr(), args, args) != -1
            || code() != Some(libc::EPERM)
            || libc::syscall(
                libc::SYS_execveat,
                libc::AT_FDCWD,
                path.as_ptr(),
                args,
                args,
                0 as libc::c_int,
            ) != -1
            || code() != Some(libc::EPERM)
        {
            return Err(Failure::Seal);
        }
    }
    Ok(())
}

#[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
pub(crate) fn test_denials() -> Result<(), Failure> {
    Err(Failure::Platform)
}
