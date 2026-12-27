//! Static Linux x86-64 workers only. See tests/plugin-media in the isolation probe.
//! The post-fork hook must never allocate or acquire library locks.
use std::{io, os::fd::RawFd};

pub(super) fn restrict(exe: RawFd) -> io::Result<()> {
    #[repr(C, packed)]
    struct PathRule {
        access: u64,
        fd: RawFd,
    }
    fn checked(value: libc::c_long) -> io::Result<libc::c_long> {
        if value < 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(value)
        }
    }
    // SAFETY: all pointers refer to live stack data for the duration of each
    // syscall. Keep Rust's spawn error pipe usable until exec (CLOEXEC).
    unsafe {
        checked(libc::syscall(libc::SYS_close_range, 3u32, u32::MAX, 4u32))?;
        checked(libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) as _)?;
        let abi = checked(libc::syscall(libc::SYS_landlock_create_ruleset, 0, 0, 1))?;
        if abi < 3 {
            return Err(io::Error::from_raw_os_error(libc::ENOSYS));
        }
        let rights = (1u64 << 15) - 1;
        let set = checked(libc::syscall(
            libc::SYS_landlock_create_ruleset,
            &rights,
            8,
            0,
        ))?;
        let rule = PathRule { access: 5, fd: exe };
        checked(libc::syscall(libc::SYS_landlock_add_rule, set, 1, &rule, 0))?;
        checked(libc::syscall(libc::SYS_landlock_restrict_self, set, 0))?;
        libc::close(set as i32);
    }
    const fn op(code: u32, k: u32, jt: u8) -> libc::sock_filter {
        libc::sock_filter {
            code: code as u16,
            k,
            jt,
            jf: 0,
        }
    }
    const LOAD: u32 = libc::BPF_LD | libc::BPF_W | libc::BPF_ABS;
    const EQ: u32 = libc::BPF_JMP | libc::BPF_JEQ | libc::BPF_K;
    const RET: u32 = libc::BPF_RET | libc::BPF_K;
    const DENY: libc::sock_filter = op(RET, libc::SECCOMP_RET_ERRNO | libc::EPERM as u32, 0);
    const CALLS: &[i64] = &[
        libc::SYS_read,
        libc::SYS_write,
        libc::SYS_close,
        libc::SYS_execve,
        libc::SYS_exit,
        libc::SYS_exit_group,
        libc::SYS_brk,
        libc::SYS_arch_prctl,
        libc::SYS_set_tid_address,
        libc::SYS_set_robust_list,
        libc::SYS_rseq,
        libc::SYS_prlimit64,
        libc::SYS_getrandom,
        libc::SYS_mprotect,
        libc::SYS_fstat,
        libc::SYS_newfstatat,
        libc::SYS_mmap,
        libc::SYS_munmap,
        libc::SYS_clock_gettime,
    ];
    let mut code = [DENY; CALLS.len() + 6];
    code[0] = op(LOAD, 4, 0);
    code[1] = op(EQ, 0xc000_003e, 1);
    code[3] = op(LOAD, 0, 0);
    for (i, &nr) in CALLS.iter().enumerate() {
        code[4 + i] = op(EQ, nr as u32, (CALLS.len() - i) as u8);
    }
    code[CALLS.len() + 5] = op(RET, libc::SECCOMP_RET_ALLOW, 0);
    let filter = libc::sock_fprog {
        len: code.len() as u16,
        filter: code.as_mut_ptr(),
    };
    // SAFETY: the kernel copies the entire filter before this function returns.
    checked(unsafe {
        libc::prctl(
            libc::PR_SET_SECCOMP,
            libc::SECCOMP_MODE_FILTER,
            &filter,
            0,
            0,
        )
    } as _)?;
    Ok(())
}
