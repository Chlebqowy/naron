#define _GNU_SOURCE
#include "seccomp.h"

#include <errno.h>
#include <linux/audit.h>
#include <linux/filter.h>
#include <linux/seccomp.h>
#include <stddef.h>
#include <sys/prctl.h>
#include <sys/socket.h>
#include <sys/syscall.h>
#include <unistd.h>

#if defined(__aarch64__)
#define NARON_AUDIT_ARCH AUDIT_ARCH_AARCH64
#elif defined(__x86_64__)
#define NARON_AUDIT_ARCH AUDIT_ARCH_X86_64
#else
#error Unsupported architecture for naron-bwrap
#endif

#define LOAD_FIELD(member) BPF_STMT(BPF_LD | BPF_W | BPF_ABS, offsetof(struct seccomp_data, member))
#define RET(action) BPF_STMT(BPF_RET | BPF_K, (action))
#define JEQ(value, jt, jf) BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, (value), (jt), (jf))
#define DENY_EPERM(nr) JEQ((nr), 0, 1), RET(SECCOMP_RET_ERRNO | EPERM)
#define DENY_ENOSYS(nr) JEQ((nr), 0, 1), RET(SECCOMP_RET_ERRNO | ENOSYS)
#define NOTIFY(nr) JEQ((nr), 0, 1), RET(SECCOMP_RET_USER_NOTIF)

int seccomp_install_network_filter(void) {
    struct sock_filter insns[] = {
        LOAD_FIELD(arch),
        JEQ(NARON_AUDIT_ARCH, 1, 0),
        RET(SECCOMP_RET_KILL_PROCESS),
        LOAD_FIELD(nr),
#if defined(__x86_64__)
        BPF_JUMP(BPF_JMP | BPF_JGE | BPF_K, 0x40000000, 0, 1),
        RET(SECCOMP_RET_KILL_PROCESS),
#endif
        DENY_EPERM(SYS_socket),
        DENY_EPERM(SYS_connect),
        DENY_EPERM(SYS_bind),
        DENY_EPERM(SYS_listen),
        DENY_EPERM(SYS_accept),
        DENY_EPERM(SYS_accept4),
        JEQ(SYS_socketpair, 0, 3),
        LOAD_FIELD(args[0]),
        JEQ(AF_UNIX, 1, 0),
        RET(SECCOMP_RET_ERRNO | EPERM),
        RET(SECCOMP_RET_ALLOW),
    };
    struct sock_fprog prog = {
        .len = (unsigned short)(sizeof(insns) / sizeof(insns[0])),
        .filter = insns,
    };
    if (prctl(PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) < 0) return -1;
    return (int)syscall(SYS_seccomp, SECCOMP_SET_MODE_FILTER, 0, &prog);
}

int seccomp_install_fs_listener(bool codex) {
    struct sock_filter insns[] = {
        LOAD_FIELD(arch),
        JEQ(NARON_AUDIT_ARCH, 1, 0),
        RET(SECCOMP_RET_KILL_PROCESS),
        LOAD_FIELD(nr),
#if defined(__x86_64__)
        BPF_JUMP(BPF_JMP | BPF_JGE | BPF_K, 0x40000000, 0, 1),
        RET(SECCOMP_RET_KILL_PROCESS),
#endif

        /* Fallback to brokered syscalls for newer/legacy variants. */
#ifdef SYS_openat2
        DENY_ENOSYS(SYS_openat2),
#endif
#ifdef SYS_fchmodat2
        DENY_ENOSYS(SYS_fchmodat2),
#endif
#ifdef SYS_utime
        DENY_ENOSYS(SYS_utime),
#endif
#ifdef SYS_utimes
        DENY_ENOSYS(SYS_utimes),
#endif
#ifdef SYS_futimesat
        DENY_ENOSYS(SYS_futimesat),
#endif

        /* Block bypass and confinement-escape primitives. */
#ifdef SYS_io_uring_setup
        DENY_EPERM(SYS_io_uring_setup),
#endif
#ifdef SYS_io_uring_enter
        DENY_EPERM(SYS_io_uring_enter),
#endif
#ifdef SYS_io_uring_register
        DENY_EPERM(SYS_io_uring_register),
#endif
#ifdef SYS_open_by_handle_at
        DENY_EPERM(SYS_open_by_handle_at),
#endif
#ifdef SYS_name_to_handle_at
        DENY_EPERM(SYS_name_to_handle_at),
#endif
        DENY_EPERM(SYS_mount),
        DENY_EPERM(SYS_umount2),
        DENY_EPERM(SYS_pivot_root),
        DENY_EPERM(SYS_chroot),
        DENY_EPERM(SYS_ptrace),
        DENY_EPERM(SYS_process_vm_readv),
        DENY_EPERM(SYS_process_vm_writev),
#ifdef SYS_userfaultfd
        DENY_EPERM(SYS_userfaultfd),
#endif
#ifdef SYS_bpf
        DENY_EPERM(SYS_bpf),
#endif
#ifdef SYS_perf_event_open
        DENY_EPERM(SYS_perf_event_open),
#endif
#ifdef SYS_kexec_load
        DENY_EPERM(SYS_kexec_load),
#endif
        DENY_EPERM(SYS_unshare),
        DENY_EPERM(SYS_setns),
        DENY_EPERM(SYS_mknodat),
#ifdef SYS_mknod
        DENY_EPERM(SYS_mknod),
#endif
        DENY_EPERM(SYS_setxattr),
        DENY_EPERM(SYS_lsetxattr),
        DENY_EPERM(SYS_fsetxattr),
        DENY_EPERM(SYS_removexattr),
        DENY_EPERM(SYS_lremovexattr),
        DENY_EPERM(SYS_fremovexattr),

        /* Native Android Codex needs a network connection, its tools do not. */
#define CODEX_NETWORK(nr) JEQ((nr), 0, 1), RET(codex ? SECCOMP_RET_USER_NOTIF : SECCOMP_RET_ALLOW)
        CODEX_NETWORK(SYS_socket),
        CODEX_NETWORK(SYS_connect),
        CODEX_NETWORK(SYS_bind),
        CODEX_NETWORK(SYS_listen),
        CODEX_NETWORK(SYS_accept),
        CODEX_NETWORK(SYS_accept4),
        CODEX_NETWORK(SYS_socketpair),
#undef CODEX_NETWORK

        /* Broker all opens and filesystem mutations in the supervisor. */
        NOTIFY(SYS_openat),
#ifdef SYS_open
        NOTIFY(SYS_open),
#endif
#ifdef SYS_creat
        NOTIFY(SYS_creat),
#endif
        NOTIFY(SYS_mkdirat),
#ifdef SYS_mkdir
        NOTIFY(SYS_mkdir),
#endif
        NOTIFY(SYS_unlinkat),
#ifdef SYS_unlink
        NOTIFY(SYS_unlink),
#endif
#ifdef SYS_rmdir
        NOTIFY(SYS_rmdir),
#endif
#ifdef SYS_renameat
        NOTIFY(SYS_renameat),
#endif
#ifdef SYS_renameat2
        NOTIFY(SYS_renameat2),
#endif
#ifdef SYS_rename
        NOTIFY(SYS_rename),
#endif
        NOTIFY(SYS_symlinkat),
#ifdef SYS_symlink
        NOTIFY(SYS_symlink),
#endif
        NOTIFY(SYS_linkat),
#ifdef SYS_link
        NOTIFY(SYS_link),
#endif
        NOTIFY(SYS_truncate),
        NOTIFY(SYS_fchmodat),
#ifdef SYS_chmod
        NOTIFY(SYS_chmod),
#endif
        NOTIFY(SYS_fchownat),
#ifdef SYS_chown
        NOTIFY(SYS_chown),
#endif
#ifdef SYS_lchown
        NOTIFY(SYS_lchown),
#endif
        NOTIFY(SYS_utimensat),

        RET(SECCOMP_RET_ALLOW),
    };
    struct sock_fprog prog = {
        .len = (unsigned short)(sizeof(insns) / sizeof(insns[0])),
        .filter = insns,
    };
    if (prctl(PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) < 0) return -1;
    return (int)syscall(SYS_seccomp, SECCOMP_SET_MODE_FILTER,
                        SECCOMP_FILTER_FLAG_NEW_LISTENER, &prog);
}
